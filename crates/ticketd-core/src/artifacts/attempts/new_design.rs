//! New Design: a Chat is asked for a Design that does not exist yet. The Agent draws it in
//! an unfinished version that has no Artifact, and the first save makes the Artifact, its
//! first version and the links to what the Chat is about. Nothing of it shows before a
//! screen was handed over.

use std::path::Path;

use super::design_commands::{
    DesignCommandTarget, DesignOpened, DesignOutcome, DesignSaved, DesignScreenFile, MaySave,
    Refused, judge, version_of,
};
use super::*;
use crate::app_channel::AppCaller;
use crate::design_messages;
use crate::{ArtifactOwner, ArtifactPin, ChatLink, ChatLinkKind};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Where the New Design of a Chat stands, for its tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignNew {
    /// The person's message asking for it was sent.
    pub asked: bool,
    /// The name the Agent gave it; none before it did.
    pub title: Option<String>,
    /// The unfinished version, once a screen was handed over.
    pub attempt_id: Option<String>,
    /// The Design, once it was saved.
    pub artifact_id: Option<String>,
    /// How many screens were handed over.
    pub screens: u32,
    /// The Agent is not writing it any more: it was stopped or interrupted.
    pub stopped: bool,
}

/// What the ID of a Design command names.
pub(super) enum Named {
    Design(String),
    /// A New Design's unfinished version: there is no Artifact yet.
    Unmade(String),
}

impl Workspace {
    /// New Design was started in this Chat: the next words of the person ask for it.
    pub fn start_new_design(&mut self, chat_id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            design_messages::start_new(tx, chat_id)
        })
    }

    /// The latest New Design of a Chat.
    pub fn design_new(&self, chat_id: &str) -> Result<Option<DesignNew>, Error> {
        let Some(id) = design_messages::latest_new(&self.connection, chat_id)? else {
            return Ok(None);
        };
        let mut found = DesignNew {
            asked: design_messages::new_was_said(&self.connection, chat_id)?,
            title: None,
            attempt_id: None,
            artifact_id: None,
            screens: 0,
            stopped: false,
        };
        if id.is_empty() {
            return Ok(Some(found));
        }
        let exists = |table: &str| -> Result<bool, Error> {
            Ok(self.connection.query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"),
                [&id],
                |row| row.get(0),
            )?)
        };
        if exists("artifact_attempts")? {
            let attempt = read_record(&self.connection, &id)?.attempt;
            found.screens = attempt.done;
            found.stopped = attempt.state != ArtifactAttemptState::Writing;
            if attempt.done > 0 {
                found.title = Some(attempt.title);
                found.attempt_id = Some(id);
            }
        } else if exists("artifacts")? {
            found.title = Some(self.artifact(&id, None)?.title);
            found.artifact_id = Some(id);
        }
        Ok(Some(found))
    }

    /// The person closed the New Design. Answers whether nothing was made of it, so that
    /// nothing is left; work with a screen in it stays in the library.
    pub fn close_new_design(&mut self, chat_id: &str) -> Result<bool, Error> {
        let Some(found) = self.design_new(chat_id)? else {
            return Ok(false);
        };
        if found.artifact_id.is_some() || found.screens > 0 {
            return Ok(false);
        }
        let id = design_messages::latest_new(&self.connection, chat_id)?.unwrap_or_default();
        // Not there any more once a turn that handed nothing over has ended.
        if read_record(&self.connection, &id).is_ok() {
            self.discard_artifact_attempt(&id)?;
        }
        write_scope::run(&self.connection, |tx| {
            design_messages::forget_new(tx, chat_id)
        })?;
        Ok(true)
    }

    pub(super) fn named_design(&self, design: &str) -> Result<Named, Error> {
        let id = super::design_commands::design_id(design);
        let attempt: Option<(Option<String>, Option<String>)> = self
            .connection
            .prepare_cached(
                "SELECT a.artifact_id, v.artifact_id FROM artifact_attempts a
                 LEFT JOIN artifact_versions v ON v.id = a.version_id WHERE a.id = ?1",
            )?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(match attempt {
            Some((None, None)) => Named::Unmade(id.to_owned()),
            Some((None, Some(made))) => Named::Design(made),
            _ => Named::Design(id.to_owned()),
        })
    }

    /// `design open --new`: the unfinished version of this Chat's New Design, made the
    /// first time.
    pub(super) fn open_new_design(
        &mut self,
        title: &str,
        caller: &AppCaller,
        scratchpad: &Path,
    ) -> Result<DesignOpened, Error> {
        self.may_draw_new(caller)?;
        let known = design_messages::latest_new(&self.connection, &caller.chat_id)?
            .filter(|id| read_record(&self.connection, id).is_ok());
        let attempt_id = match known {
            Some(id) => id,
            None => {
                let new = NewArtifactAttempt {
                    target: ArtifactAttemptTarget::New {
                        title: title.to_owned(),
                        summary: None,
                        artifact_type: ArtifactType::Design,
                    },
                    design: None,
                    unit: None,
                    total: None,
                    primary: None,
                    note: None,
                    agent: Some(self.writer_name(caller)?),
                };
                let attempt = self.start_attempt(
                    &Uuid::new_v4().to_string(),
                    new,
                    Some(SessionStart {
                        chat_id: &caller.chat_id,
                        version_id: "",
                    }),
                )?;
                write_scope::run(&self.connection, |tx| {
                    design_messages::draw_new(tx, &caller.chat_id, &attempt.id)
                })?;
                // Named after its first words until the Design has a name of its own.
                if design_messages::began_with_new(&self.connection, &caller.chat_id)? {
                    self.name_chat_after(&caller.chat_id, title)?;
                }
                attempt.id
            }
        };
        self.open_unmade_design(&attempt_id, caller, scratchpad)
    }

    /// The pending New Design of the caller's Chat, or why it may not draw one.
    fn may_draw_new(&self, caller: &AppCaller) -> Result<(), Error> {
        match judge(&self.connection, caller, DesignCommandTarget::New)?.may {
            Ok(_) => Ok(()),
            Err(Refused::NotSentFromHere) => Err(invalid(
                "the person did not start New Design in this Chat. To make a Design they asked \
                 for in words, use `ticketd artifact attempt …` or `ticketd artifact save`.",
            )),
            Err(refused) => Err(invalid(refused.words(false))),
        }
    }

    pub(super) fn open_unmade_design(
        &mut self,
        attempt_id: &str,
        caller: &AppCaller,
        scratchpad: &Path,
    ) -> Result<DesignOpened, Error> {
        self.may_draw_new(caller)?;
        let record = read_record(&self.connection, attempt_id)?;
        if record.attempt.chat_id.as_deref() != Some(&caller.chat_id) {
            return Err(invalid("that unfinished Design belongs to another Chat"));
        }
        if record.attempt.state != ArtifactAttemptState::Writing {
            self.continue_artifact_attempt(attempt_id)?;
        }
        let copy = self.fill_design_copy(attempt_id, scratchpad)?;
        let record = read_record(&self.connection, attempt_id)?;
        let design = record.design.unwrap_or_default();
        let unsaved = delivered_parts(&self.connection, attempt_id)?;
        Ok(DesignOpened {
            artifact_id: attempt_id.to_owned(),
            title: record.attempt.title,
            folder: copy.folder,
            attempt_id: Some(attempt_id.to_owned()),
            starts_from: None,
            current: None,
            screens: design
                .screens
                .iter()
                .map(|screen| DesignScreenFile {
                    id: screen.id.clone(),
                    title: screen.title.clone(),
                    file: screen.destination.file.clone(),
                    unsaved: unsaved.contains(&screen.id),
                })
                .collect(),
            asked: Vec::new(),
            answered_questions: Vec::new(),
            answer_note: None,
            missing: Vec::new(),
            folder_note: Some(copy.note).filter(|note| !note.is_empty()),
            may_save: true,
            why_not: None,
            result: None,
        })
    }

    /// The first save of a New Design: the Artifact, version 1 and the links.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn save_new_design(
        &mut self,
        attempt_id: &str,
        note: Option<String>,
        request_id: &str,
        input: &str,
        caller: &AppCaller,
        scratchpad: &Path,
        check: &dyn Fn() -> Result<(), Error>,
    ) -> Result<DesignSaved, Error> {
        match judge(&self.connection, caller, DesignCommandTarget::New)?.may {
            Ok(MaySave::Save(_)) => {}
            Ok(_) => return Err(invalid("this New Design was saved already")),
            Err(refused) => return Err(invalid(refused.words(true))),
        }
        let attempt = read_record(&self.connection, attempt_id)?.attempt;
        if attempt.chat_id.as_deref() != Some(&caller.chat_id) {
            return Err(invalid("that unfinished Design belongs to another Chat"));
        }
        if matches!(
            attempt.reason,
            Some(ArtifactAttemptReason::Stopped | ArtifactAttemptReason::Restored)
        ) {
            return Err(invalid(format!(
                "this unfinished version was stopped; run `ticketd design open {attempt_id}` to \
                 take it up again"
            )));
        }
        self.take_over_whole(attempt_id, scratchpad)?;
        let writer = self.writer_name(caller)?;
        let links = self.chat(&caller.chat_id)?.links;

        // Read and hash before the write lock is taken.
        let _files = self.attachment_backup_lock()?;
        let mut record = read_record(&self.connection, attempt_id)?;
        let design = record.design.clone().unwrap_or_default();
        if design.screens.is_empty() {
            return Err(invalid(format!(
                "there are no screens yet; write {ARTIFACT_DESIGN_MEMBER} and each page into \
                 the folder"
            )));
        }
        if !record.attempt.missing.is_empty() {
            return Err(invalid(format!(
                "screens are listed without their page: {}. Write each page into the folder, or \
                 remove the screen from {ARTIFACT_DESIGN_MEMBER}",
                record.attempt.missing.join(", ")
            )));
        }
        let held = files(&self.connection, attempt_id)?;
        let primary = self.attempt_primary(&record, &held, None)?;
        for outcome in self.verify_attempt_members(&held)? {
            outcome?;
        }
        if note.is_some() {
            record.attempt.note = note;
        }
        let finish = ArtifactAttemptFinish {
            primary: Some(primary.clone()),
            agent: Some(writer.clone()),
            ..ArtifactAttemptFinish::default()
        };
        let root = self.attachment_directory()?;
        let saved = self.publish(request_id, input, |tx, published| {
            check()?;
            judge(tx, caller, DesignCommandTarget::New)?
                .may
                .map_err(|refused| invalid(refused.words(true)))?;
            let now = read_record(tx, attempt_id)?;
            require_open(&now.attempt)?;
            if files(tx, attempt_id)? != held || now.design.as_ref() != Some(&design) {
                return Err(invalid(
                    "the unfinished version changed while it was saved; run the command again",
                ));
            }
            let (artifact_id, version) = insert_attempt_version(
                tx,
                &root,
                &record,
                &AttemptVersion {
                    primary: &primary,
                    members: &held,
                    base: None,
                    current: None,
                    expected: "",
                    finish: &finish,
                },
                published,
            )?;
            crate::chats::artifacts::credit(
                tx,
                &version.id,
                &caller.chat_id,
                caller.turn_id.as_deref(),
            )?;
            design_messages::made_new(tx, attempt_id, &artifact_id, &version.id)?;
            link_records(tx, &artifact_id, &links, &writer)?;
            finished(tx, attempt_id, &version)?;
            Ok(DesignSaved {
                artifact_id: artifact_id.clone(),
                outcome: DesignOutcome::Saved,
                version: Some(version_of(tx, &artifact_id, &version.id)?),
                note: format!(
                    "Saved v{}. Say in a few words what you made.",
                    version.number
                ),
                unreplied: Vec::new(),
            })
        })?;
        self.release_held(&root, &held);
        Ok(saved)
    }
}

/// Link the tickets, Plans and Documents a Chat is about. A Project comes with its
/// tickets; a record in Trash is left alone.
fn link_records(
    tx: &Connection,
    artifact_id: &str,
    links: &[ChatLink],
    agent: &str,
) -> Result<(), Error> {
    for link in links {
        let (query, owned_by): (_, fn(String) -> ArtifactOwner) = match link.kind {
            ChatLinkKind::Ticket => (
                "SELECT reference FROM tickets WHERE id = ?1 AND NOT trashed",
                ArtifactOwner::Ticket,
            ),
            ChatLinkKind::Plan => ("SELECT id FROM plans WHERE id = ?1", ArtifactOwner::Plan),
            ChatLinkKind::Document => (
                "SELECT id FROM documents WHERE id = ?1 AND NOT trashed",
                ArtifactOwner::Document,
            ),
            ChatLinkKind::Project => continue,
        };
        let Some(found) = tx
            .query_row(query, [&link.id], |row| row.get::<_, String>(0))
            .optional()?
        else {
            continue;
        };
        let owner = owned_by(found);
        crate::artifact_links::link(tx, artifact_id, &owner, &ArtifactPin::Default, Some(agent))?;
    }
    Ok(())
}
