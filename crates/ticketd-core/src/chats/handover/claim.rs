//! Continue: the reviewed handover becomes the Chat's next message, and the Chat's
//! program changes hands. Until the message is accepted it can all be given back.

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    ChatHandover, HandoverPhase, draft,
    held::{self, Holding},
    kinds, read_one,
    review::{PartVersion, pending},
};
use crate::chats::{
    CodexAccount, UNSENT_CHAT_INPUT, addressing::set_participant, delete_user_input, log, name,
    read_chat, trim,
};
use crate::today::{begin_planning_opening, fail_planning_opening};
use crate::{ChatMessage, ContextSection, Error, Workspace};

/// The person's Continue: the instruction, what they left out, and the review they read.
#[derive(Debug, Clone, Default)]
pub struct ContinueHandover {
    pub handover_id: String,
    /// Repeating it returns the handover instead of sending again.
    pub request_id: String,
    pub text: String,
    /// [`super::HandoverDraft::revision`] as the person's window has it. The files of
    /// the draft are sent; another window's later save is never sent over unseen.
    pub draft_revision: i64,
    /// The sign-in of the destination, when it is not the Chat's own.
    pub account: Option<CodexAccount>,
    /// Sections of the review to leave out.
    pub left_out: Vec<String>,
    /// [`super::HandoverReview::parts`] as the person read them.
    pub seen: Vec<PartVersion>,
    /// Parts of what the destination can open that only the caller can read, such as
    /// terminals: as the person read them, and as they are just before this claim. A
    /// difference is refused like one of core's own.
    pub seen_elsewhere: Vec<PartVersion>,
    pub found_elsewhere: Vec<PartVersion>,
}

/// The parts that changed, appeared or went away since the person read them.
fn differences(seen: &[PartVersion], now: &[PartVersion]) -> Vec<String> {
    let version = |parts: &[PartVersion], id: &str| {
        parts
            .iter()
            .find(|part| part.id == id)
            .map(|part| part.version.clone())
    };
    let changed = now
        .iter()
        .filter(|part| version(seen, &part.id).as_ref() != Some(&part.version));
    let gone = seen.iter().filter(|part| version(now, &part.id).is_none());
    changed.chain(gone).map(|part| part.id.clone()).collect()
}

/// Which program a Chat may run.
enum Binding<'a> {
    Source,
    Destination { account: Option<&'a str> },
}

/// The only write of a Chat's Harness, account, settings and participant for a handover.
/// It names the only program that may exist for the Chat, so it needs the proof that
/// none is left, and uses it up.
fn move_binding(
    connection: &Connection,
    handover: &ChatHandover,
    to: Binding<'_>,
) -> Result<(), Error> {
    let released: bool = connection.query_row(
        "SELECT released_at IS NOT NULL FROM chat_handovers WHERE id = ?1",
        [&handover.id],
        |row| row.get(0),
    )?;
    if !released {
        return Err(Error::Chat(
            "The Chat's program has not been proven gone yet.".to_owned(),
        ));
    }
    write_binding(connection, handover, to)?;
    connection.execute(
        "UPDATE chat_handovers SET released_at = NULL WHERE id = ?1",
        [&handover.id],
    )?;
    Ok(())
}

fn write_binding(
    connection: &Connection,
    handover: &ChatHandover,
    to: Binding<'_>,
) -> Result<(), Error> {
    // The destination starts with no settings of the source: nothing it was allowed
    // there carries over.
    let (harness, account, settings, participant) = match to {
        Binding::Source => (
            &handover.from.harness,
            handover.from.account.as_deref(),
            handover.from.settings.as_deref(),
            handover.from.participant.as_deref(),
        ),
        Binding::Destination { account } => (
            &handover.to.harness,
            account,
            None,
            handover.to.participant.as_deref(),
        ),
    };
    let chat_id = handover.chat_id.as_str();
    connection.execute(
        "UPDATE chats SET harness = ?2, codex_account = ?3, effective_settings = ?4,
             binding = binding + 1
         WHERE id = ?1",
        params![chat_id, harness, account, settings],
    )?;
    set_participant(connection, chat_id, participant)?;
    log(connection, chat_id, "chat", chat_id)?;
    Ok(())
}

/// Puts the source's program back for a handover that ends without being accepted. A
/// message that never left is removed; one that may have is set aside, so it is never
/// sent to anyone else.
pub(super) fn give_back(connection: &Connection, handover: &ChatHandover) -> Result<(), Error> {
    if !matches!(
        handover.phase,
        HandoverPhase::Starting | HandoverPhase::Sending | HandoverPhase::Unknown
    ) {
        return Ok(());
    }
    write_binding(connection, handover, Binding::Source)?;
    fail_planning_opening(connection, &handover.id)?;
    // What was written since Continue is for the destination, never for the source.
    held::hold(connection, handover, Holding::ForDestination)?;
    if let Some(message) = &handover.message_id {
        connection.execute(
            "UPDATE chat_submission_attempts SET decision = 'discarded'
             WHERE message_id = ?1 AND delivery IN ('possible', 'uncertain') AND turn_id IS NULL",
            [message],
        )?;
        // Also not one that was set aside and then turned out to have arrived.
        let unsent: bool = connection.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM chat_messages m WHERE m.id = ?1 AND {UNSENT_CHAT_INPUT})"
            ),
            [message],
            |row| row.get(0),
        )?;
        if unsent {
            delete_user_input(connection, message)?;
        }
        log(connection, &handover.chat_id, "message", message)?;
    }
    Ok(())
}

impl Workspace {
    /// Saves the words and the reviewed sections, and moves the Chat's binding to the
    /// destination, in one write. Nothing is written when it is refused.
    pub fn claim_chat_handover(
        &mut self,
        request: &ContinueHandover,
    ) -> Result<ChatHandover, Error> {
        if request.request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        self.in_immediate_write(|workspace| {
            let id = request.handover_id.as_str();
            let handover = pending(workspace, id)?;
            let claimed: Option<String> = workspace.connection.query_row(
                "SELECT claim_request_id FROM chat_handovers WHERE id = ?1",
                [id],
                |row| row.get(0),
            )?;
            if claimed.as_deref() == Some(request.request_id.as_str()) {
                return Ok(handover);
            }
            let refused = |message: &str| Err(Error::Chat(message.to_owned()));
            let word = handover.word();
            match handover.phase {
                HandoverPhase::Review => {}
                HandoverPhase::Waiting => {
                    return refused(&format!("This {word} is not ready to be reviewed yet."));
                }
                HandoverPhase::Starting
                | HandoverPhase::Sending
                | HandoverPhase::Unknown
                | HandoverPhase::Accepted => {
                    return refused(&format!(
                        "This {word} was already continued in another window."
                    ));
                }
                HandoverPhase::Cancelled | HandoverPhase::SetAside => {
                    return refused(&format!("This {word} was cancelled."));
                }
            }
            let text = request.text.trim_start();
            if text.starts_with('/') || text.starts_with('!') {
                return refused(&format!(
                    "A {word} cannot start with a command. Write what should happen next."
                ));
            }
            let files = draft::contents(&workspace.connection, id)?;
            if text.is_empty() && files.is_empty() {
                return refused("Write what should happen next.");
            }
            let used: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM request_outcomes WHERE id = ?1)",
                [&request.request_id],
                |row| row.get(0),
            )?;
            if used {
                return Err(Error::RequestConflict(request.request_id.clone()));
            }
            let chat_id = handover.chat_id.as_str();
            // Asked again in this write, whatever the person reviewed: the work may have
            // been taken back since.
            let (agent_name, harness) = (handover.to.agent_name.clone(), &handover.to.harness);
            let taker = kinds::Taker {
                agent_id: handover.to.agent_id.as_deref(),
                agent_name: agent_name.as_deref(),
                harness,
                permission: handover.to.permission.as_deref(),
            };
            let live = kinds::live_at_begin(&workspace.connection, id)?;
            let rule = workspace.kind_rule(chat_id, Some(&taker), Some(&live))?;
            if let Some(blocker) = rule.blocker(&live) {
                return refused(&blocker.message);
            }

            let review = workspace.review_of(&handover, &request.text)?;
            let mut changed = differences(&request.seen, &review.parts);
            if request.draft_revision != handover.draft_revision {
                changed.push("draft".to_owned());
            }
            for id in differences(&request.seen_elsewhere, &request.found_elsewhere) {
                if !changed.contains(&id) {
                    changed.push(id);
                }
            }
            if !changed.is_empty() {
                return Err(Error::HandoverChanged { changed });
            }
            if review.over > 0 {
                return refused(&format!(
                    "The excerpts are {} characters over what a handoff can carry. Edit or \
                     remove some.",
                    review.over
                ));
            }
            let mut sections: Vec<ContextSection> = Vec::new();
            for section in &review.sections {
                if request.left_out.contains(&section.id) && section.id.starts_with("handover:") {
                    return refused("Remove that excerpt from the brief instead.");
                }
                if !request.left_out.contains(&section.id) {
                    sections.push(section.clone().sent());
                } else if !section.removable {
                    return refused(&format!("\"{}\" cannot be left out.", section.title));
                }
            }
            let chat = read_chat(&workspace.connection, chat_id)?;
            let own = chat
                .codex_account
                .as_ref()
                .filter(|own| Some(own.id.to_string()) == review.destination.account_id);
            let account = match (&review.destination.account_id, &request.account, own) {
                (None, _, _) => None,
                (Some(_), _, Some(own)) => Some(serde_json::to_string(own)?),
                (Some(wanted), Some(account), None) if account.id.to_string() == *wanted => {
                    Some(serde_json::to_string(account)?)
                }
                _ => {
                    return refused(&format!(
                        "The sign-in chosen for this {word} is not available."
                    ));
                }
            };

            // The settings can have changed since the handover began.
            workspace.connection.execute(
                "UPDATE chat_handovers SET
                     (from_settings, from_account) =
                         (SELECT effective_settings, codex_account FROM chats WHERE id = chat_id),
                     from_participant =
                         (SELECT participant FROM chat_participants p WHERE p.chat_id = ?2)
                 WHERE id = ?1",
                params![id, chat_id],
            )?;
            // The opening of a planning Chat is itself a planning Turn, which the
            // person's Continue asks for.
            let planning =
                begin_planning_opening(&workspace.connection, chat_id, request.text.trim())?;
            let receipt = match &planning {
                Some(claim) => workspace.save_planning_opening(
                    &request.request_id,
                    claim,
                    chat_id,
                    &request.text,
                    &files,
                )?,
                None => {
                    workspace
                        .save_chat_input_with_change(
                            Some(&request.request_id),
                            chat_id,
                            &request.text,
                            &files,
                            None,
                        )?
                        .0
                }
            };
            let connection = &workspace.connection;
            // Saving the message clears a scheduled restart, the kept one included.
            connection.execute(
                "UPDATE chat_handovers SET
                     continue_at = ?12, phase = ?2, message_id = ?3, sections = ?4, claim_request_id = ?5,
                     left_out = ?6, draft = ?7, to_participant = ?8, to_model = ?9,
                     to_account = ?10, refusal = NULL, attempt_id = NULL, stopped = 0,
                     told_links = NULL, told_links_seq = NULL, planning_claim = ?13,
                     sessions_through =
                         (SELECT COALESCE(MAX(position), 0) FROM chat_sessions WHERE chat_id = ?11)
                 WHERE id = ?1",
                params![
                    id,
                    name(HandoverPhase::Starting)?,
                    receipt.id,
                    serde_json::to_string(&sections)?,
                    request.request_id,
                    serde_json::to_string(&request.left_out)?,
                    request.text,
                    review.destination.participant,
                    review.destination.model,
                    review.destination.account_id,
                    chat_id,
                    handover.continue_at,
                    planning,
                ],
            )?;
            let claimed = pending(workspace, id)?;
            move_binding(
                connection,
                &claimed,
                Binding::Destination {
                    account: account.as_deref(),
                },
            )?;
            trim(connection, chat_id)?;
            pending(workspace, id)
        })
    }

    /// For a destination that is proven gone and was never given the message: the
    /// source has the Chat again, and the handover waits in review with its draft.
    pub fn return_chat_handover(
        &mut self,
        handover_id: &str,
        reason: &str,
    ) -> Result<ChatHandover, Error> {
        self.chat_write(|connection| {
            let missing = || Error::Chat("that handoff was not found".to_owned());
            let handover = read_one(connection, "id = ?1", [handover_id])?.ok_or_else(missing)?;
            if handover.phase != HandoverPhase::Starting {
                return Err(Error::Chat(
                    "The handoff may already have been sent and cannot be returned.".to_owned(),
                ));
            }
            let chat_id = handover.chat_id.as_str();
            move_binding(connection, &handover, Binding::Source)?;
            fail_planning_opening(connection, handover_id)?;
            held::hold(connection, &handover, Holding::ForDestination)?;
            if let Some(message) = &handover.message_id {
                delete_user_input(connection, message)?;
                log(connection, chat_id, "chat", chat_id)?;
            }
            connection.execute(
                "UPDATE chat_handovers SET
                     phase = ?2, message_id = NULL, attempt_id = NULL, sections = NULL,
                     sessions_through = NULL,
                     released_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'),
                     refusal = COALESCE(refusal, ?3), told_links = NULL, told_links_seq = NULL,
                     planning_claim = NULL
                 WHERE id = ?1",
                params![handover_id, name(HandoverPhase::Review)?, reason],
            )?;
            trim(connection, chat_id)?;
            read_one(connection, "id = ?1", [handover_id])?.ok_or_else(missing)
        })
    }

    /// The saved message a claimed handover sends; it is in no list until accepted.
    pub fn chat_handover_message(&self, handover_id: &str) -> Result<Option<ChatMessage>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let message: Option<String> = connection
                .query_row(
                    "SELECT message_id FROM chat_handovers WHERE id = ?1",
                    [handover_id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            match message {
                Some(message) => crate::chats::read_message(connection, &message),
                None => Ok(None),
            }
        })
    }

    /// Raised with every change of the program a Chat may run, so an older copy of the
    /// Chat can be told from a current one.
    pub fn chat_binding(&self, chat_id: &str) -> Result<i64, Error> {
        self.connection
            .query_row(
                "SELECT binding FROM chats WHERE id = ?1",
                [chat_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::ChatNotFound(chat_id.to_owned()))
    }
}
