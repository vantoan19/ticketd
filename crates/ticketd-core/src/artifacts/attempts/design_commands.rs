//! The Design commands: what an Agent asks of ticketd about one Design, what it is told,
//! and the one rule for who may change it.
//!
//! The command and its answer are one type each, shared by the CLI and the desktop. The
//! desktop hands over the caller it authenticated, never one an argument names, and a
//! check of that caller which the save makes again under the write lock.

use std::{collections::BTreeMap, path::Path};

use super::new_design::Named;
use super::working_copy::copy_folder;

mod ask;
use super::*;
use crate::app_channel::AppCaller;
use crate::chats::addressing::{ParticipantKey, turns_answering};
use crate::design_messages::{self, Sent};
use crate::discussions::revisions::{self, Request};
use crate::harnesses::{HARNESS_DESCRIPTORS, find_descriptor};
use crate::{ArtifactDesignStatus, DesignMissing, FileLocator, artifacts};
pub use ask::{DesignAsked, DesignPartFound, DesignPartPage, design_part};

/// The failure kind of a save that met a newer current version.
const NEWER_VERSION: &str = "newer_version";
const LINK: &str = "ticketd://artifact/";

/// What an Agent asks of ticketd about a Design.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DesignCommand {
    /// Put the Design into the Agent's scratchpad and say what is asked; or, with `new`,
    /// the unfinished version of the New Design of the Chat, named so.
    Open {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        design: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new: Option<String>,
    },
    /// Make one version of what is in the folder.
    Save {
        design: String,
        note: Option<String>,
        request_id: String,
    },
    /// Draw screens into the scratchpad and name what is wrong with them.
    Look {
        design: String,
        #[serde(default)]
        screens: Vec<String>,
        version: Option<String>,
        #[serde(default)]
        dark: bool,
    },
    /// Answer one comment of the request.
    Reply {
        design: String,
        comment: String,
        text: String,
        request_id: String,
    },
    /// Ask the person one question about a screen or a part.
    Ask {
        design: String,
        question: String,
        screen: Option<String>,
        /// The part's own words.
        part: Option<String>,
        /// Up to three ready answers, the recommended one first.
        answers: Vec<String>,
        request_id: String,
    },
}

/// The name of the Agent's tool that runs Design commands without a question for each.
pub const DESIGN_TOOL: &str = "ticketd_design";

/// Said wherever a request tells an Agent which Design command to run.
pub(crate) const DESIGN_TOOL_HINT: &str = "Use the `ticketd_design` tool when you have it (its \
arguments are what follows `ticketd design`); else run the command.";

impl DesignCommand {
    /// The options the Agent's tool never passes on: they would point a command at
    /// another Workspace, and the tool asks nothing (ADR 0081).
    pub const REFUSED_OPTIONS: &'static [&'static str] = &["--workspace", "--target"];

    /// Every verb of the family, as serde knows the variants: a new command is in this
    /// list, and so in the Agent's tool, as soon as it is added here.
    pub fn verbs() -> &'static [&'static str] {
        let mut verbs: &'static [&'static str] = &[];
        let _ = Self::deserialize(VariantNames(&mut verbs));
        verbs
    }

    /// The command as the app channel carries it: the verb, then one JSON word.
    pub fn words(&self) -> Result<Vec<String>, Error> {
        match serde_json::to_value(self)? {
            serde_json::Value::Object(map) => Ok(map
                .into_iter()
                .flat_map(|(verb, rest)| [verb, rest.to_string()])
                .collect()),
            _ => Err(invalid("not a Design command")),
        }
    }

    pub fn from_words(words: &[String]) -> Result<Self, Error> {
        let [verb, rest] = words else {
            return Err(invalid("expected a Design command"));
        };
        let rest: serde_json::Value = serde_json::from_str(rest)?;
        let command = serde_json::Map::from_iter([(verb.clone(), rest)]);
        Ok(serde_json::from_value(command.into())?)
    }
}

/// Reads the variant names serde hands a deserializer, and nothing else.
struct VariantNames<'a>(&'a mut &'static [&'static str]);

impl<'de> serde::Deserializer<'de> for VariantNames<'_> {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: serde::de::Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("only the names are read"))
    }

    fn deserialize_enum<V: serde::de::Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        *self.0 = variants;
        self.deserialize_any(visitor)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map struct identifier
        ignored_any
    }
}

/// What ticketd answers to a [`DesignCommand`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum DesignAnswer {
    Open(Box<DesignOpened>),
    Save(DesignSaved),
    Reply(DesignReplied),
    Look(DesignLooked),
    Ask(DesignAsked),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignReplied {
    pub artifact_id: String,
    pub comment: String,
    /// Comments of the request that still have no reply.
    pub unreplied: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignVersion {
    pub version_id: String,
    pub number: u32,
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignScreenFile {
    pub id: String,
    pub title: String,
    /// The page in the folder that draws it.
    pub file: String,
    /// Its page or a file it shares holds work that is in no version yet.
    pub unsaved: bool,
}

/// One comment of the request this turn answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignComment {
    /// The comment's discussion.
    pub id: String,
    /// The number the person sees it by; none for one without a pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    pub words: String,
    pub screen: Option<String>,
    /// The part of the screen it points at, in that part's own words.
    pub part: Option<String>,
    /// Where on the screen it points, in pixels of the screen or as a share of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// What was said in the comment after its first words, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignQuestionExchange {
    pub question: String,
    pub answer: String,
    /// The screen or part, absent for a question about the whole Design.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignOpened {
    pub artifact_id: String,
    pub title: String,
    /// The folder in the Agent's scratchpad.
    pub folder: PathBuf,
    /// The unfinished version the folder is saved into; none for a caller that only looks.
    pub attempt_id: Option<String>,
    /// None for a New Design, which has no version yet.
    pub starts_from: Option<DesignVersion>,
    /// The current version, when it moved on from the starting one.
    pub current: Option<DesignVersion>,
    pub screens: Vec<DesignScreenFile>,
    pub asked: Vec<DesignComment>,
    /// The person's answers to the Agent's questions, separate from comments to reply to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answered_questions: Vec<DesignQuestionExchange>,
    /// How what was asked is answered, when `design reply` is not the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_note: Option<String>,
    /// What was saved, put back or left alone in the folder.
    pub folder_note: Option<String>,
    pub may_save: bool,
    pub why_not: Option<String>,
    /// The version the request already has.
    pub result: Option<DesignVersion>,
    /// What screens of an imported canvas ask for and do not get.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<DesignMissing>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignOutcome {
    Saved,
    /// The folder holds what is saved already, so no version was added.
    Unchanged,
    /// The request had its result before; nothing more was saved.
    AlreadySaved,
    /// Current moved on: the unfinished version is kept for the person to decide.
    PersonDecides,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSaved {
    pub artifact_id: String,
    pub outcome: DesignOutcome,
    /// The request's version; none while the person decides.
    pub version: Option<DesignVersion>,
    pub note: String,
    /// Comments of the request that still have no reply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreplied: Vec<String>,
}

// Who may change a Design.

/// The turn the caller's session is running, as ticketd knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnNow {
    /// Sent, and not yet seen to start.
    Unknown,
    Running,
    Over,
}

/// One message of this turn that the person sent from this Design.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FromDesign {
    /// The saved Agent it was sent to; none for the Chat's own Harness.
    sent_to: Option<String>,
    stopped: bool,
    answered: bool,
    /// Its save waits for the person to decide.
    waiting: bool,
}

struct Facts<'a> {
    run: bool,
    adviser: bool,
    chat_trashed: bool,
    turn: TurnNow,
    /// The participant of the caller's session; none for the Chat's own.
    participant: Option<&'a str>,
    messages: &'a [FromDesign],
}

/// What a caller that may change the Design has to do, by the messages' places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MaySave {
    /// Its save is the result of these.
    Save(Vec<usize>),
    Waiting(usize),
    Answered(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refused {
    Run,
    Adviser,
    Trashed,
    NoTurnYet,
    TurnOver,
    NotSentFromHere,
    SentToAnother,
    Stopped,
}

impl Refused {
    /// `unfinished` says whether the caller has an unfinished version of the Design.
    pub(super) fn words(self, unfinished: bool) -> String {
        // What a refused caller can still do with its work.
        let place = if unfinished {
            "the unfinished version"
        } else {
            "your folder"
        };
        let kept = format!(
            "Your work stays in {place}; ask the person to send the request from the Design."
        );
        match self {
            Self::Run => "an Automation run can look at a Design but not change it".into(),
            Self::Adviser => "an adviser can look at a Design but not change it; tell the lead \
                              Agent what you would change"
                .into(),
            Self::Trashed => "this Chat is in the trash".into(),
            Self::NoTurnYet => {
                "ticketd has not seen this turn start yet; try again in a moment".into()
            }
            Self::TurnOver => format!("this turn has ended. {kept}"),
            Self::NotSentFromHere => format!(
                "no message of this turn was sent from this Design. {kept} If the person asked \
                 in this Chat itself, `ticketd artifact attempt …` and `ticketd artifact revise` \
                 work and follow the Chat's permissions."
            ),
            Self::SentToAnother => {
                format!("the request from this Design was sent to another Agent. {kept}")
            }
            Self::Stopped => format!("the person stopped this request. {kept}"),
        }
    }
}

/// The one rule for who may change a Design: the lead of a running turn that answers a
/// message the person sent to it from this Design. `open`, `save` and `reply` use it,
/// inside the write that needs it, with the host's check of the session beside it.
fn who_may_change(facts: &Facts<'_>) -> Result<MaySave, Refused> {
    if facts.run {
        return Err(Refused::Run);
    }
    if facts.adviser {
        return Err(Refused::Adviser);
    }
    if facts.chat_trashed {
        return Err(Refused::Trashed);
    }
    match facts.turn {
        TurnNow::Unknown => return Err(Refused::NoTurnYet),
        TurnNow::Over => return Err(Refused::TurnOver),
        TurnNow::Running => {}
    }
    if facts.messages.is_empty() {
        return Err(Refused::NotSentFromHere);
    }
    let caller = facts
        .participant
        .map(|participant| ParticipantKey::parse(participant).agent_id);
    let mine: Vec<(usize, &FromDesign)> = facts
        .messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.sent_to.as_deref() == caller)
        .collect();
    if mine.is_empty() {
        return Err(Refused::SentToAnother);
    }
    let open: Vec<(usize, &FromDesign)> = mine
        .into_iter()
        .filter(|(_, message)| !message.stopped)
        .collect();
    let Some(&(first, _)) = open.first() else {
        return Err(Refused::Stopped);
    };
    let to_save: Vec<usize> = open
        .iter()
        .filter(|(_, message)| !message.answered && !message.waiting)
        .map(|(at, _)| *at)
        .collect();
    Ok(if !to_save.is_empty() {
        MaySave::Save(to_save)
    } else if let Some(&(at, _)) = open.iter().find(|(_, message)| message.waiting) {
        MaySave::Waiting(at)
    } else {
        MaySave::Answered(first)
    })
}

/// What a message of this turn asked from the Design: the older request with one comment,
/// or a Send with several.
enum Asking {
    Request(Request),
    Send(Sent),
}

impl Asking {
    fn key(&self) -> &str {
        match self {
            Self::Request(request) => request.asked.request_id(),
            Self::Send(sent) => &sent.request_id,
        }
    }

    /// The saved Agent it was sent to; none for the Chat's own Harness.
    fn sent_to(&self) -> Option<&str> {
        match self {
            Self::Request(request) => Some(&request.agent_id),
            Self::Send(sent) => sent.sent_to.as_deref(),
        }
    }

    /// The version the work of this turn starts from.
    fn base(&self, conn: &Connection, turn_id: Option<&str>) -> Result<String, Error> {
        match self {
            Self::Request(request) => Ok(request.asked.base().to_owned()),
            Self::Send(sent) => sent.base(conn, turn_id),
        }
    }

    fn withdrawn(&self, conn: &Connection) -> Result<bool, Error> {
        match self {
            Self::Request(request) => Ok(request.asked.withdrawn()),
            Self::Send(sent) => sent.withdrawn(conn),
        }
    }

    fn result(&self, conn: &Connection) -> Result<Option<Option<String>>, Error> {
        match self {
            Self::Request(request) => request.asked.result(conn),
            Self::Send(sent) => Ok(sent.result().map(|version| version.map(str::to_owned))),
        }
    }

    fn awaits_person(&self, conn: &Connection) -> Result<bool, Error> {
        match self {
            Self::Request(request) => request.asked.awaits_person(conn),
            Self::Send(sent) => sent.awaits_person(conn),
        }
    }

    fn waits_on_attempt(&self, conn: &Connection, attempt_id: &str) -> Result<(), Error> {
        match self {
            Self::Request(request) => request.asked.waits_on_attempt(conn, attempt_id),
            Self::Send(sent) => sent.waits_on_attempt(conn, attempt_id),
        }
    }

    /// The request's result: the version, or none where nothing was added.
    fn settle(
        &self,
        conn: &Connection,
        version_id: Option<&str>,
        writer: &str,
    ) -> Result<(), Error> {
        match self {
            Self::Request(request) => match version_id {
                Some(version) => request.asked.saved(conn, version),
                None => request.asked.unchanged(conn),
            },
            Self::Send(sent) => sent.settle(conn, version_id, Some(writer)),
        }
    }
}

/// The rule applied to what the Workspace holds now.
pub(super) struct Verdict {
    requests: Vec<Asking>,
    pub(super) may: Result<MaySave, Refused>,
}

/// What the caller wants to change: a Design, or the New Design of its Chat.
#[derive(Clone, Copy)]
pub(super) enum DesignCommandTarget<'a> {
    Design(&'a str),
    New,
}

pub(super) fn judge(
    tx: &Connection,
    caller: &AppCaller,
    target: DesignCommandTarget<'_>,
) -> Result<Verdict, Error> {
    let trashed: bool = tx
        .query_row(
            "SELECT trashed FROM chats WHERE id = ?1",
            [&caller.chat_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(true);
    let (turn, requests) = match &caller.turn_id {
        None => (TurnNow::Unknown, Vec::new()),
        Some(turn) => {
            let running: Option<bool> = tx
                .query_row(
                    "SELECT state = 'active' FROM chat_turns WHERE id = ?1 AND chat_id = ?2",
                    params![turn, caller.chat_id],
                    |row| row.get(0),
                )
                .optional()?;
            (
                if running == Some(true) {
                    TurnNow::Running
                } else {
                    TurnNow::Over
                },
                match target {
                    DesignCommandTarget::Design(artifact_id) => {
                        revisions::requests_of_turn(tx, &caller.chat_id, turn, artifact_id)?
                            .into_iter()
                            .map(Asking::Request)
                            .chain(
                                design_messages::sends_of_turn(
                                    tx,
                                    &caller.chat_id,
                                    turn,
                                    artifact_id,
                                )?
                                .into_iter()
                                .map(Asking::Send),
                            )
                            .collect::<Vec<_>>()
                    }
                    // It is asked for until it is made, in whichever turn that is.
                    DesignCommandTarget::New => {
                        design_messages::pending_new(tx, &caller.chat_id, turn)?
                            .into_iter()
                            .map(Asking::Send)
                            .collect()
                    }
                },
            )
        }
    };
    let messages = requests
        .iter()
        .map(|request| {
            Ok(FromDesign {
                // New Design is for whoever leads the Chat when it is drawn.
                sent_to: match request {
                    Asking::Send(sent) if sent.new => caller
                        .participant_id
                        .as_deref()
                        .map(|participant| ParticipantKey::parse(participant).agent_id.to_owned()),
                    Asking::Send(_) | Asking::Request(_) => request.sent_to().map(str::to_owned),
                },
                stopped: request.withdrawn(tx)?,
                answered: request.result(tx)?.is_some(),
                waiting: request.awaits_person(tx)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let drawn = match target {
        DesignCommandTarget::Design(artifact_id) => Some(artifact_id.to_owned()),
        DesignCommandTarget::New => design_messages::latest_new(tx, &caller.chat_id)?,
    };
    let stopped = match (&caller.turn_id, drawn) {
        (Some(turn), Some(id)) => stopped_by_person(tx, &caller.chat_id, turn, &id)?,
        _ => false,
    };
    let may = who_may_change(&Facts {
        run: caller.run_id.is_some(),
        adviser: caller.advice_lead_chat_id.is_some(),
        chat_trashed: trashed,
        turn,
        participant: caller.participant_id.as_deref(),
        messages: &messages,
    });
    let may = match may {
        Ok(_) if stopped => Err(Refused::Stopped),
        may => may,
    };
    Ok(Verdict { requests, may })
}

/// The person stopped only the unfinished version while a turn ran: that turn, and what
/// the harness starts by itself after it, may not take it up. A later message or
/// Continue may.
fn stopped_by_person(
    tx: &Connection,
    chat_id: &str,
    turn_id: &str,
    artifact_id: &str,
) -> Result<bool, Error> {
    for turn in turns_answering(tx, chat_id, turn_id)? {
        if super::stopped_in(tx, artifact_id, chat_id, &turn)? {
            return Ok(true);
        }
        let continued: bool = tx
            .prepare_cached("SELECT origin_by IS 'ticketd_continue' FROM chat_turns WHERE id = ?1")?
            .query_row([&turn], |row| row.get(0))?;
        if continued {
            break;
        }
    }
    Ok(false)
}

/// An Artifact's ID out of what names it: the ID or a link.
pub(super) fn design_id(design: &str) -> &str {
    let design = design.trim();
    let Some(target) = design.strip_prefix(LINK) else {
        return design;
    };
    // `<workspace>/<artifact>~<version>`, or the ID alone.
    let target = target.split(['?', '#', '~']).next().unwrap_or(target);
    target.rsplit('/').next().unwrap_or(target)
}

pub(super) fn version_of(
    tx: &Connection,
    artifact_id: &str,
    version_id: &str,
) -> Result<DesignVersion, Error> {
    Ok(DesignVersion {
        version_id: version_id.to_owned(),
        number: artifacts::read_version(tx, artifact_id, version_id)?.number,
        link: format!(
            "{}{artifact_id}~{version_id}",
            crate::artifact_links::uri_prefix(tx)?
        ),
    })
}

/// The files a list of screens opens.
fn destinations(design: &ArtifactDesign) -> BTreeSet<&str> {
    design
        .screens
        .iter()
        .map(|screen| screen.destination.file.as_str())
        .chain(
            design
                .states
                .iter()
                .map(|state| state.destination.file.as_str()),
        )
        .collect()
}

impl Workspace {
    /// Answer a Design command of an authenticated caller. `scratchpad` is that
    /// caller's own, and `check` says whether its session may still act.
    pub fn design_command(
        &mut self,
        command: DesignCommand,
        caller: &AppCaller,
        scratchpad: &Path,
        check: &dyn Fn() -> Result<(), Error>,
    ) -> Result<DesignAnswer, Error> {
        match command {
            DesignCommand::Open { design, new } => {
                check()?;
                let opened = match new {
                    Some(title) if design.is_empty() => {
                        self.open_new_design(&title, caller, scratchpad)?
                    }
                    None if !design.is_empty() => match self.named_design(&design)? {
                        Named::Design(id) => self.open_design(&id, caller, scratchpad)?,
                        Named::Unmade(id) => self.open_unmade_design(&id, caller, scratchpad)?,
                    },
                    _ => return Err(invalid("name a Design, or use --new \"Short name\"")),
                };
                Ok(DesignAnswer::Open(Box::new(opened)))
            }
            DesignCommand::Save {
                design,
                note,
                request_id,
            } => Ok(DesignAnswer::Save(self.save_design(
                design_id(&design),
                note,
                &request_id,
                caller,
                scratchpad,
                check,
            )?)),
            DesignCommand::Reply {
                design,
                comment,
                text,
                request_id,
            } => Ok(DesignAnswer::Reply(self.reply_to_comment(
                design_id(&design),
                &comment,
                &text,
                &request_id,
                caller,
                check,
            )?)),
            // Without the desktop's page to read, a part is not looked for.
            command @ DesignCommand::Ask { .. } => Ok(DesignAnswer::Ask(
                self.design_ask(command, None, caller, scratchpad, check)?,
            )),
            // The desktop draws them; see `design_look`.
            DesignCommand::Look { .. } => Err(invalid("only the desktop can draw a Design")),
        }
    }

    /// The unfinished version this Chat works on for this Design, newest first. One that
    /// waits for the person's choice is theirs now.
    pub(super) fn working_attempt(
        &self,
        artifact_id: &str,
        chat_id: &str,
        from: Option<&str>,
    ) -> Result<Option<ArtifactAttempt>, Error> {
        for attempt in self.artifact_attempts(Some(artifact_id))? {
            if attempt.chat_id.as_deref() == Some(chat_id)
                && from.is_none_or(|from| attempt.starting_version_id.as_deref() == Some(from))
                && !revisions::waits_on(&self.connection, &attempt.id)?
            {
                return Ok(Some(attempt));
            }
        }
        Ok(None)
    }

    /// Whether this caller may read a Design and leave no trace of it: an adviser, a
    /// run or a Chat in the trash has no unfinished version of its own.
    pub(super) fn only_looks(&self, caller: &AppCaller, artifact_id: &str) -> Result<bool, Error> {
        Ok(matches!(
            judge(
                &self.connection,
                caller,
                DesignCommandTarget::Design(artifact_id)
            )?
            .may,
            Err(Refused::Run | Refused::Adviser | Refused::Trashed)
        ))
    }

    /// Who the history names for this caller's work.
    pub(super) fn writer_name(&self, caller: &AppCaller) -> Result<String, Error> {
        if let Some(participant) = &caller.participant_id {
            return Ok(self
                .agent(ParticipantKey::parse(participant).agent_id)?
                .name);
        }
        let harness = self.chat(&caller.chat_id)?.harness;
        Ok(find_descriptor(HARNESS_DESCRIPTORS, &harness)
            .map_or(harness.clone(), |found| found.name.to_owned()))
    }

    fn open_design(
        &mut self,
        artifact_id: &str,
        caller: &AppCaller,
        scratchpad: &Path,
    ) -> Result<DesignOpened, Error> {
        let artifact = self.artifact(artifact_id, None)?;
        if artifact.artifact_type != ArtifactType::Design {
            return Err(invalid(
                "only a Design opens this way; use `ticketd artifact show` and \
                 `ticketd artifact revise`",
            ));
        }
        let Verdict { requests, may } = judge(
            &self.connection,
            caller,
            DesignCommandTarget::Design(artifact_id),
        )?;
        if may == Err(Refused::NoTurnYet) {
            return Err(invalid(Refused::NoTurnYet.words(false)));
        }
        let mine: &[usize] = match &may {
            Ok(MaySave::Save(at)) => at,
            Ok(MaySave::Waiting(at) | MaySave::Answered(at)) => std::slice::from_ref(at),
            Err(_) => &[],
        };
        let result = match mine.first() {
            Some(&at) => match requests[at].result(&self.connection)? {
                Some(Some(version)) => Some(version_of(&self.connection, artifact_id, &version)?),
                _ => None,
            },
            None => None,
        };
        // Work starts from the version the person asked about.
        let asked_base = match &may {
            Ok(MaySave::Save(at)) => match at.first() {
                Some(&at) => Some(requests[at].base(&self.connection, caller.turn_id.as_deref())?),
                None => None,
            },
            _ => None,
        };
        // Only a caller that may save starts an unfinished version or takes one up. Any
        // other reads what there is and changes nothing about it.
        let permitted = matches!(may, Ok(MaySave::Save(_)));
        let onlooker = matches!(may, Err(Refused::Run | Refused::Adviser | Refused::Trashed));
        let known = match asked_base.as_deref() {
            _ if onlooker => None,
            Some(base) => self.working_attempt(artifact_id, &caller.chat_id, Some(base))?,
            None => self.read_attempt(artifact_id, &caller.chat_id, scratchpad)?,
        };
        let attempt = match known {
            Some(attempt) if permitted && attempt.state != ArtifactAttemptState::Writing => {
                Some(self.continue_artifact_attempt(&attempt.id)?)
            }
            Some(attempt) => Some(attempt),
            None if permitted => {
                let version = asked_base
                    .clone()
                    .unwrap_or_else(|| artifact.current_version_id.clone());
                let new = NewArtifactAttempt {
                    target: ArtifactAttemptTarget::Artifact {
                        artifact_id: artifact_id.to_owned(),
                        expected_version_id: None,
                    },
                    design: None,
                    unit: None,
                    total: None,
                    primary: None,
                    note: None,
                    agent: Some(self.writer_name(caller)?),
                };
                Some(self.start_attempt(
                    &Uuid::new_v4().to_string(),
                    new,
                    Some(SessionStart {
                        chat_id: &caller.chat_id,
                        version_id: &version,
                    }),
                )?)
            }
            None => None,
        };
        let (attempt_id, start, folder, folder_note, design, unsaved) = match attempt {
            Some(attempt) => {
                let copy = self.fill_design_copy(&attempt.id, scratchpad)?;
                let design = read_record(&self.connection, &attempt.id)?
                    .design
                    .ok_or_else(|| invalid("only a Design has a working copy"))?;
                let unsaved = delivered_parts(&self.connection, &attempt.id)?;
                (
                    Some(attempt.id),
                    attempt
                        .starting_version_id
                        .unwrap_or_else(|| artifact.current_version_id.clone()),
                    copy.folder,
                    Some(copy.note).filter(|note| !note.is_empty()),
                    design,
                    unsaved,
                )
            }
            None => {
                let left = self.left_with_the_person(artifact_id, scratchpad)?;
                let (folder, note) =
                    self.view_design_copy(artifact_id, &artifact.version, scratchpad)?;
                let note = left
                    .into_iter()
                    .chain(note)
                    .reduce(|all, next| all + " " + &next);
                let design = self.base_design(Some(&artifact.version))?;
                (
                    None,
                    artifact.current_version_id.clone(),
                    folder,
                    note,
                    design,
                    HashSet::new(),
                )
            }
        };
        let mut asked = Vec::new();
        let mut answered_questions = Vec::new();
        let numbers = crate::design_waiting::numbers(&self.connection, artifact_id)?;
        for &at in mine {
            match &requests[at] {
                Asking::Request(request) => asked.push(self.design_comment(
                    request.asked.discussion_id(),
                    request.question.clone(),
                    &design,
                    &numbers,
                )?),
                Asking::Send(sent) if sent.answer => {
                    for (comment, answer) in sent.comments(&self.connection)? {
                        let Some(question) = crate::design_questions::question(
                            &self.connection,
                            &comment.discussion_id,
                        )?
                        else {
                            continue;
                        };
                        answered_questions.push(DesignQuestionExchange {
                            location: design_messages::question_place(
                                &design.screens,
                                question.pinned.as_ref(),
                            ),
                            question: question.question,
                            answer,
                        });
                    }
                }
                Asking::Send(sent) if sent.ask => {}
                Asking::Send(sent) => {
                    for (comment, words) in sent.comments(&self.connection)? {
                        let id = &comment.discussion_id;
                        if crate::discussions::exists(&self.connection, id)? {
                            asked.push(self.design_comment(id, words, &design, &numbers)?);
                        }
                    }
                }
            }
        }
        let why_not = match &may {
            Ok(MaySave::Save(_)) => None,
            Ok(MaySave::Waiting(_)) => Some(
                "the request's save waits for the person to decide about a newer version".into(),
            ),
            Ok(MaySave::Answered(_)) => Some(
                "this request already has its result; ask the person to send another one".into(),
            ),
            Err(refused) => Some(refused.words(attempt_id.is_some())),
        };
        // The older request with one comment takes no `design reply`.
        let legacy_answer = (!mine.is_empty()
            && mine
                .iter()
                .all(|&at| matches!(requests[at], Asking::Request(_))))
        .then(|| {
            "answer this comment in what you say at the end of your turn; it takes no \
             `design reply`"
                .into()
        });
        let answer_note = legacy_answer.or_else(|| {
            mine.iter()
                .any(|&at| matches!(&requests[at], Asking::Send(sent) if sent.ask && !sent.answer))
                .then(|| "answer this message in what you say at the end of your turn".into())
        });
        let missing = match self.artifact_design(artifact_id, Some(&start))? {
            ArtifactDesignStatus::Ready { design } => design.missing.unwrap_or_default(),
            ArtifactDesignStatus::None | ArtifactDesignStatus::Invalid { .. } => Vec::new(),
        };
        Ok(DesignOpened {
            missing,
            answer_note,
            artifact_id: artifact_id.to_owned(),
            title: artifact.title,
            folder,
            attempt_id,
            current: (start != artifact.current_version_id)
                .then(|| version_of(&self.connection, artifact_id, &artifact.current_version_id))
                .transpose()?,
            starts_from: Some(version_of(&self.connection, artifact_id, &start)?),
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
            asked,
            answered_questions,
            folder_note,
            may_save: why_not.is_none(),
            why_not,
            result,
        })
    }

    fn design_comment(
        &self,
        id: &str,
        words: String,
        design: &ArtifactDesign,
        numbers: &HashMap<String, u32>,
    ) -> Result<DesignComment, Error> {
        let thread = self.discussion(id, 20, 0)?;
        let pinned = thread.discussion.file.map(|file| file.pinned);
        let on_page = |page: &str| {
            design
                .screens
                .iter()
                .find(|screen| screen.destination.file == page)
                .map(|screen| screen.id.clone())
        };
        let (screen, part, place) = match pinned {
            None => (None, None, None),
            Some(pinned) => match pinned.locator {
                FileLocator::Design {
                    screen,
                    title,
                    words,
                    x,
                    y,
                    width,
                    height,
                    ..
                } => {
                    let place = crate::design_messages::area(
                        &design.screens,
                        &screen,
                        [x, y, width, height],
                    );
                    (
                        Some(screen),
                        Some(if words.is_empty() { title } else { words }),
                        place,
                    )
                }
                FileLocator::HtmlPassage { page, quote, .. } => (on_page(&page), Some(quote), None),
                FileLocator::Whole
                | FileLocator::ImageRegion { .. }
                | FileLocator::PdfRegion { .. }
                | FileLocator::Time { .. }
                | FileLocator::Slide { .. }
                | FileLocator::Cells { .. }
                | FileLocator::Unread { .. } => (
                    pinned.artifact.and_then(|spot| on_page(&spot.member)),
                    None,
                    None,
                ),
            },
        };
        Ok(DesignComment {
            id: id.to_owned(),
            number: numbers.get(id).copied(),
            words,
            screen,
            part,
            place,
            earlier: thread
                .entries
                .into_iter()
                .skip(1)
                .map(|entry| entry.body)
                .collect(),
        })
    }

    /// One short answer to one comment of the request this turn answers.
    fn reply_to_comment(
        &mut self,
        artifact_id: &str,
        comment: &str,
        text: &str,
        request_id: &str,
        caller: &AppCaller,
        check: &dyn Fn() -> Result<(), Error>,
    ) -> Result<DesignReplied, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        check()?;
        let input =
            serde_json::to_string(&("design_reply", &caller.chat_id, artifact_id, comment, text))?;
        // Read before the rule, so a lost answer is looked up after the turn too.
        if let Some(known) = write_scope::replay_outcome(&self.connection, request_id, &input)? {
            return Ok(known);
        }
        let name = self.writer_name(caller)?;
        self.in_immediate_write(|workspace| {
            check()?;
            let verdict = judge(
                &workspace.connection,
                caller,
                DesignCommandTarget::Design(artifact_id),
            )?;
            if let Err(refused) = verdict.may {
                return Err(invalid(refused.words(false)));
            }
            let caller_agent = caller
                .participant_id
                .as_deref()
                .map(|participant| ParticipantKey::parse(participant).agent_id);
            let mut found = None;
            let mut unreplied = Vec::new();
            for asking in &verdict.requests {
                let Asking::Send(sent) = asking else { continue };
                if sent.sent_to.as_deref() != caller_agent
                    || sent.withdrawn(&workspace.connection)?
                {
                    continue;
                }
                if sent.ask {
                    continue;
                }
                for (held, _) in sent.comments(&workspace.connection)? {
                    let id = held.discussion_id.clone();
                    if id == comment {
                        found = Some((sent, held));
                    } else if held.reply_entry_id.is_none() || held.general {
                        unreplied.push(id);
                    }
                }
            }
            let Some((sent, held)) = found else {
                return Err(invalid(
                    "that comment is not one of the request this turn answers; `ticketd design \
                     open` lists them. A request made from one comment is answered by what you \
                     say at the end of your turn",
                ));
            };
            // The general answer a turn gave makes room for the comment's own, once.
            match held.reply_entry_id.as_ref().filter(|_| !held.general) {
                None => {
                    workspace.design_comment_reply(sent, comment, text, &name, false)?;
                }
                Some(entry) => {
                    let same: bool = workspace.connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM discussion_entries
                         WHERE id = ?1 AND body = ?2)",
                        params![entry, text.trim()],
                        |row| row.get(0),
                    )?;
                    if !same {
                        return Err(invalid(
                            "this comment already has its reply; each comment takes one",
                        ));
                    }
                }
            }
            let replied = DesignReplied {
                artifact_id: artifact_id.to_owned(),
                comment: comment.to_owned(),
                unreplied,
            };
            write_scope::save_outcome(&workspace.connection, request_id, &input, &replied)?;
            Ok(replied)
        })
    }

    /// The comments of these requests that have no reply.
    fn unreplied(&self, requests: &[Asking]) -> Result<Vec<String>, Error> {
        let mut found = Vec::new();
        for asking in requests {
            if let Asking::Send(sent) = asking
                && !sent.ask
            {
                for (comment, _) in sent.comments(&self.connection)? {
                    if comment.reply_entry_id.is_none() || comment.general {
                        found.push(comment.discussion_id);
                    }
                }
            }
        }
        Ok(found)
    }

    /// Save the folder into the unfinished version whole, or say why not.
    pub(super) fn take_over_whole(
        &mut self,
        attempt_id: &str,
        scratchpad: &Path,
    ) -> Result<(), Error> {
        self.require_own_copy(attempt_id, scratchpad)?;
        let screens = |workspace: &Self| -> Result<Vec<String>, Error> {
            Ok(read_record(&workspace.connection, attempt_id)?
                .design
                .map(|design| design.screens.into_iter().map(|screen| screen.id).collect())
                .unwrap_or_default())
        };
        // First without handing anything over by name, which would settle differences the
        // Agent has not looked at. The list of screens may change while it is read.
        for by_name in [false, true] {
            let hand_over = if by_name { screens(self)? } else { Vec::new() };
            let copy = self.take_over_design_copy(attempt_id, scratchpad, &hand_over)?;
            if !(copy.differing.is_empty() && copy.skipped.is_empty()) {
                return Err(invalid(format!(
                    "the folder was not saved whole, so no version was made. {}",
                    copy.note
                )));
            }
        }
        Ok(())
    }

    /// A page the list of screens named in the starting version and no longer names
    /// leaves the unfinished version, unless a page or stylesheet that stays names it.
    /// Answers with what left.
    fn leave_out_removed_pages(
        &mut self,
        attempt_id: &str,
        base: &ArtifactVersion,
        design: &ArtifactDesign,
    ) -> Result<Vec<ArtifactMember>, Error> {
        let before = self.base_design(Some(base))?;
        let held = files(&self.connection, attempt_id)?;
        let members: BTreeMap<&str, &ArtifactMember> = base
            .members
            .iter()
            .chain(&held)
            .map(|member| (member.name.as_str(), member))
            .collect();
        let now = destinations(design);
        let mut gone: BTreeSet<&str> = destinations(&before)
            .into_iter()
            .filter(|file| !now.contains(file) && members.contains_key(file))
            .collect();
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        let mut texts = Vec::new();
        for (name, member) in &members {
            let names_others = Path::new(name)
                .extension()
                .and_then(|found| found.to_str())
                .is_some_and(|found| ["html", "htm", "css", "js"].contains(&found));
            if names_others {
                let mut text = String::new();
                if self
                    .open_attempt_member(member)?
                    .read_to_string(&mut text)
                    .is_ok()
                {
                    texts.push((*name, text));
                }
            }
        }
        // A page that stays may in turn name another.
        while let Some(named) = gone.iter().copied().find(|file| {
            texts
                .iter()
                .any(|(name, text)| !gone.contains(name) && text.contains(file))
        }) {
            gone.remove(named);
        }
        let left: Vec<ArtifactMember> = gone.iter().map(|name| members[name].clone()).collect();
        write_scope::run(&self.connection, |tx| {
            require_open(&read_record(tx, attempt_id)?.attempt)?;
            for name in &gone {
                for table in ["artifact_attempt_parts", "artifact_attempt_files"] {
                    tx.execute(
                        &format!("DELETE FROM {table} WHERE attempt_id = ?1 AND name = ?2"),
                        params![attempt_id, name],
                    )?;
                }
            }
            Ok::<_, Error>(())
        })?;
        let root = self.attachment_directory()?;
        self.drop_folders(&root, left.iter().map(|member| member.file_id.clone()));
        Ok(left)
    }

    fn save_design(
        &mut self,
        artifact_id: &str,
        note: Option<String>,
        request_id: &str,
        caller: &AppCaller,
        scratchpad: &Path,
        check: &dyn Fn() -> Result<(), Error>,
    ) -> Result<DesignSaved, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        check()?;
        let note = normalize_note(note)?;
        let input = serde_json::to_string(&("design_save", &caller.chat_id, artifact_id, &note))?;
        // A reply that was lost is looked up, whatever became of the turn since.
        if let Some(known) = write_scope::replay_outcome(&self.connection, request_id, &input)? {
            return Ok(known);
        }
        let artifact_id = &match self.named_design(artifact_id)? {
            Named::Design(id) => id,
            Named::Unmade(attempt) => {
                return self.save_new_design(
                    &attempt, note, request_id, &input, caller, scratchpad, check,
                );
            }
        };
        let verdict = judge(
            &self.connection,
            caller,
            DesignCommandTarget::Design(artifact_id),
        )?;
        let may = match verdict.may {
            Ok(may) => may,
            Err(refused) => {
                let unfinished = self
                    .working_attempt(artifact_id, &caller.chat_id, None)?
                    .is_some();
                return Err(invalid(refused.words(unfinished)));
            }
        };
        let to_save = match may {
            MaySave::Save(at) => at,
            MaySave::Waiting(_) => return Ok(person_decides(artifact_id)),
            MaySave::Answered(at) => {
                let version = verdict.requests[at]
                    .result(&self.connection)?
                    .flatten()
                    .map(|version| version_of(&self.connection, artifact_id, &version))
                    .transpose()?;
                return Ok(DesignSaved {
                    artifact_id: artifact_id.to_owned(),
                    outcome: DesignOutcome::AlreadySaved,
                    version,
                    unreplied: self.unreplied(&verdict.requests)?,
                    note: "This request already has its result, so nothing more was saved. \
                           What you changed since stays in your folder; ask the person to send \
                           another request."
                        .into(),
                });
            }
        };
        let first = &verdict.requests[to_save[0]];
        let base_id = first.base(&self.connection, caller.turn_id.as_deref())?;
        let writer = match first {
            Asking::Request(request) => request.asked.agent().to_owned(),
            Asking::Send(_) => self.writer_name(caller)?,
        };
        let answers: Vec<String> = to_save
            .iter()
            .map(|&at| verdict.requests[at].key().to_owned())
            .collect();
        let attempt = self
            .working_attempt(artifact_id, &caller.chat_id, Some(&base_id))?
            .ok_or_else(|| {
                invalid(format!(
                    "nothing is open for this request; run `ticketd design open {artifact_id}` \
                     first"
                ))
            })?;
        if matches!(
            attempt.reason,
            Some(ArtifactAttemptReason::Stopped | ArtifactAttemptReason::Restored)
        ) {
            return Err(invalid(format!(
                "this unfinished version was stopped; run `ticketd design open {artifact_id}` \
                 to take it up again"
            )));
        }
        self.take_over_whole(&attempt.id, scratchpad)?;
        let base = artifacts::read_version(&self.connection, artifact_id, &base_id)?;
        let design = read_record(&self.connection, &attempt.id)?
            .design
            .ok_or_else(|| invalid("only a Design is saved this way"))?;
        let left = self.leave_out_removed_pages(&attempt.id, &base, &design)?;

        // Read and hash before the write lock is taken.
        let _files = self.attachment_backup_lock()?;
        let mut record = read_record(&self.connection, &attempt.id)?;
        if !record.attempt.missing.is_empty() {
            return Err(invalid(format!(
                "screens are listed without their page: {}. Write each page into the folder, or \
                 remove the screen from {ARTIFACT_DESIGN_MEMBER}",
                record.attempt.missing.join(", ")
            )));
        }
        let held = files(&self.connection, &attempt.id)?;
        let unopened: Vec<&str> = destinations(&design)
            .into_iter()
            .filter(|file| !held.iter().any(|member| member.name == *file))
            .collect();
        if !unopened.is_empty() {
            return Err(invalid(format!(
                "{ARTIFACT_DESIGN_MEMBER} names pages that are not in the folder: {}",
                unopened.join(", ")
            )));
        }
        // The version keeps opening with the same page while it has it.
        let opens_first = Some(&base.primary)
            .filter(|primary| held.iter().any(|member| member.name == **primary));
        let primary = self.attempt_primary(&record, &held, opens_first)?;
        for outcome in self.verify_attempt_members(&held)? {
            outcome?;
        }
        if note.is_some() {
            record.attempt.note.clone_from(&note);
        }
        let finish = ArtifactAttemptFinish {
            primary: Some(primary.clone()),
            agent: Some(writer.clone()),
            ..ArtifactAttemptFinish::default()
        };
        let root = self.attachment_directory()?;
        let saved = self.publish(request_id, &input, |tx, published| {
            // Everything that may have moved is read again, under the write lock.
            check()?;
            let now = judge(tx, caller, DesignCommandTarget::Design(artifact_id))?;
            let at = match now.may.map_err(|refused| invalid(refused.words(true)))? {
                MaySave::Save(at)
                    if at
                        .iter()
                        .map(|&at| now.requests[at].key())
                        .eq(answers.iter().map(String::as_str)) =>
                {
                    at
                }
                _ => {
                    return Err(invalid(
                        "the request changed while its save was made; run the command again",
                    ));
                }
            };
            let asked = at.iter().map(|&at| &now.requests[at]);
            let attempt_now = read_record(tx, &attempt.id)?;
            require_open(&attempt_now.attempt)?;
            if files(tx, &attempt.id)? != held || attempt_now.design.as_ref() != Some(&design) {
                return Err(invalid(
                    "the unfinished version changed while it was saved; run the command again",
                ));
            }
            let current = read_artifact(tx, artifact_id, None)?;
            if current.unresolved.is_some() || current.current_version_id != base_id {
                // The person's choice makes the version, with the dialogs for a save
                // that failed.
                tx.execute(
                    "UPDATE artifact_attempts SET state = 'unfinished', reason = 'save_failed',
                         error = 'a newer version was saved first', error_code = ?2,
                         pending = ?3, note = ?4
                     WHERE id = ?1",
                    params![
                        attempt.id,
                        NEWER_VERSION,
                        serde_json::to_string(&Pending::Finish(finish.clone()))?,
                        record.attempt.note
                    ],
                )?;
                for asked in asked {
                    asked.waits_on_attempt(tx, &attempt.id)?;
                }
                return Ok(person_decides(artifact_id));
            }
            let mut unreplied = Vec::new();
            for &at in &at {
                if let Asking::Send(sent) = &now.requests[at]
                    && !sent.ask
                {
                    for (comment, _) in sent.comments(tx)? {
                        if comment.reply_entry_id.is_none() || comment.general {
                            unreplied.push(comment.discussion_id);
                        }
                    }
                }
            }
            let submitted = artifacts::handoff_key(
                &primary,
                held.iter()
                    .map(|m| (m.name.as_str(), m.role.as_str(), m.sha256.as_str())),
            );
            if version_key(&current.version) == submitted {
                finished(tx, &attempt.id, &current.version)?;
                for asked in asked {
                    asked.settle(tx, None, &writer)?;
                }
                return Ok(DesignSaved {
                    artifact_id: artifact_id.to_owned(),
                    outcome: DesignOutcome::Unchanged,
                    version: Some(version_of(tx, artifact_id, &base_id)?),
                    unreplied,
                    note: "The folder holds what is saved already, so no version was added.".into(),
                });
            }
            let (_, version) = insert_attempt_version(
                tx,
                &root,
                &record,
                &AttemptVersion {
                    primary: &primary,
                    members: &held,
                    base: Some(&base),
                    current: Some(&current),
                    expected: &base_id,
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
            for asked in asked {
                asked.settle(tx, Some(&version.id), &writer)?;
            }
            finished(tx, &attempt.id, &version)?;
            Ok(DesignSaved {
                artifact_id: artifact_id.to_owned(),
                outcome: DesignOutcome::Saved,
                version: Some(version_of(tx, artifact_id, &version.id)?),
                note: if unreplied.is_empty() {
                    format!(
                        "Saved v{}. Say in a few words what you changed.",
                        version.number
                    )
                } else {
                    format!(
                        "Saved v{}. Now answer each comment with `ticketd design reply`.",
                        version.number
                    )
                },
                unreplied,
            })
        })?;
        if matches!(
            saved.outcome,
            DesignOutcome::Saved | DesignOutcome::Unchanged
        ) {
            self.release_held(&root, &held);
        }
        // A page that left the Design leaves the folder with it, unless it changed since:
        // older versions keep it.
        let folder = copy_folder(scratchpad, artifact_id);
        for member in left {
            let path = folder.join(&member.name);
            if path_digest(&path).as_ref() == Some(&member.sha256)
                && let Err(error) = fs::remove_file(&path)
            {
                tracing::warn!(error_kind = ?error.kind(), "could not remove a page from a folder");
            }
        }
        Ok(saved)
    }
}

fn person_decides(artifact_id: &str) -> DesignSaved {
    DesignSaved {
        artifact_id: artifact_id.to_owned(),
        outcome: DesignOutcome::PersonDecides,
        version: None,
        note: "A newer version was saved first. Nothing was overwritten: your work is kept as \
               an unfinished version, and the person decides what becomes of it. Tell them, and \
               do not save it another way."
            .into(),
        unreplied: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_tool_knows_every_design_command_by_its_word() {
        let verbs = DesignCommand::verbs();
        assert!(verbs.starts_with(&["open", "save"]), "{verbs:?}");
        assert!(verbs.contains(&"reply"), "{verbs:?}");
        let save = DesignCommand::Save {
            design: "a".into(),
            note: None,
            request_id: "r".into(),
        };
        assert!(verbs.contains(&save.words().unwrap()[0].as_str()));
    }

    fn message(sent_to: Option<&str>, stopped: bool, answered: bool, waiting: bool) -> FromDesign {
        FromDesign {
            sent_to: sent_to.map(str::to_owned),
            stopped,
            answered,
            waiting,
        }
    }

    #[test]
    fn who_may_change_a_design() {
        let mine = || message(Some("lead"), false, false, false);
        let stopped = || message(Some("lead"), true, false, false);
        let answered = || message(Some("lead"), false, true, false);
        let waiting = || message(Some("lead"), false, false, true);
        let other = || message(Some("other"), false, false, false);
        let own_harness = || message(None, false, false, false);
        let lead = Some("lead");
        let ok = |may| Ok::<_, Refused>(may);
        let save = |at: &[usize]| Ok(MaySave::Save(at.to_vec()));
        use Refused::*;
        use TurnNow::{Over, Running, Unknown};

        type Case<'a> = (
            &'a str,
            (bool, bool, bool),
            TurnNow,
            Option<&'a str>,
            Vec<FromDesign>,
            Result<MaySave, Refused>,
        );
        let none = (false, false, false);
        let cases: Vec<Case<'_>> = vec![
            (
                "the lead it was sent to",
                none,
                Running,
                lead,
                vec![mine()],
                save(&[0]),
            ),
            (
                "the Agent's Project session",
                none,
                Running,
                Some("lead/project:p1"),
                vec![mine()],
                save(&[0]),
            ),
            (
                "the Chat's own Harness, sent to it",
                none,
                Running,
                None,
                vec![own_harness()],
                save(&[0]),
            ),
            (
                "a request that joined the turn",
                none,
                Running,
                lead,
                vec![mine(), answered(), mine()],
                save(&[0, 2]),
            ),
            (
                "an Automation run",
                (true, false, false),
                Running,
                lead,
                vec![mine()],
                Err(Run),
            ),
            (
                "an adviser",
                (false, true, false),
                Running,
                lead,
                vec![mine()],
                Err(Adviser),
            ),
            (
                "a trashed Chat",
                (false, false, true),
                Running,
                lead,
                vec![mine()],
                Err(Trashed),
            ),
            (
                "a turn not seen to start",
                none,
                Unknown,
                lead,
                vec![mine()],
                Err(NoTurnYet),
            ),
            (
                "a turn that ended",
                none,
                Over,
                lead,
                vec![mine()],
                Err(TurnOver),
            ),
            (
                "no message from the Design",
                none,
                Running,
                lead,
                vec![],
                Err(NotSentFromHere),
            ),
            (
                "sent to another Agent",
                none,
                Running,
                lead,
                vec![other()],
                Err(SentToAnother),
            ),
            (
                "sent to an Agent, called by the Chat's own Harness",
                none,
                Running,
                None,
                vec![mine()],
                Err(SentToAnother),
            ),
            (
                "sent to the Chat, called by a saved Agent",
                none,
                Running,
                lead,
                vec![own_harness()],
                Err(SentToAnother),
            ),
            (
                "a stopped request",
                none,
                Running,
                lead,
                vec![stopped()],
                Err(Stopped),
            ),
            (
                "a request answered already",
                none,
                Running,
                lead,
                vec![answered()],
                ok(MaySave::Answered(0)),
            ),
            (
                "a save the person decides about",
                none,
                Running,
                lead,
                vec![answered(), waiting()],
                ok(MaySave::Waiting(1)),
            ),
        ];
        for (what, (run, adviser, chat_trashed), turn, participant, messages, expected) in cases {
            let facts = Facts {
                run,
                adviser,
                chat_trashed,
                turn,
                participant,
                messages: &messages,
            };
            assert_eq!(who_may_change(&facts), expected, "{what}");
        }
    }
}
