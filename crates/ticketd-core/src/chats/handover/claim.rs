//! Continue: the reviewed handover becomes the Chat's next message, and the Chat's
//! program changes hands. Until the message is accepted it can all be given back.

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    ChatHandover, HandoverDesktopAccess, HandoverPhase, HandoverWait,
    access::{TERMINAL_ACCESS_UNAVAILABLE, TERMINALS_PART},
    draft, not_passed_on, read_one,
    review::{PartVersion, pending},
    send,
};
use crate::chats::{
    CodexAccount, UNSENT_CHAT_INPUT, addressing::set_participant, delete_user_input, log, name,
    read_chat, trim,
};
use crate::participation::MEMORY_SECTION;
use crate::today::{begin_planning_opening, fail_planning_opening};
use crate::{ChatMessage, Error, Workspace};

/// The claim of a saved message: what was sent, and what the person agreed to.
#[derive(Debug, Clone, Default)]
pub struct ContinueHandover {
    pub handover_id: String,
    /// Repeating it returns the handover instead of sending again.
    pub request_id: String,
    pub text: String,
    /// The sign-in of the destination, when it is not the Chat's own.
    pub account: Option<CodexAccount>,
    /// Sections of the review to leave out.
    pub left_out: Vec<String>,
    /// What the person agreed to.
    pub agreed: Vec<PartVersion>,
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
            crate::design_messages::taken_back(connection, message)?;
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
        self.claim_chat_handover_with_access(request, None)
    }

    /// The terminal registry is observed before opening the Workspace write.
    pub fn claim_chat_handover_with_access(
        &mut self,
        request: &ContinueHandover,
        desktop_access: Option<&HandoverDesktopAccess>,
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
            let waits = |(why, message)| Err(Error::HandoverWaits { why, message });
            let word = handover.word();
            match handover.phase {
                HandoverPhase::Review => {}
                HandoverPhase::Waiting => {
                    return refused(&format!("This {word} is not ready to be sent yet."));
                }
                HandoverPhase::Starting
                | HandoverPhase::Sending
                | HandoverPhase::Unknown
                | HandoverPhase::Accepted => {
                    return refused(&format!("This {word} was already sent."));
                }
                HandoverPhase::Cancelled | HandoverPhase::SetAside => {
                    return refused(&format!("This {word} was cancelled."));
                }
            }
            if let Some(why) = handover.waits {
                return waits((why, handover.refusal.clone().unwrap_or_default()));
            }
            if let Some(why) = send::end_wait(&workspace.connection, &handover)? {
                return waits((why, String::new()));
            }
            let files = draft::contents(&workspace.connection, id)?;
            send::require_words(word, &request.text, !files.is_empty())?;
            let used: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM request_outcomes WHERE id = ?1)",
                [&request.request_id],
                |row| row.get(0),
            )?;
            if used {
                return Err(Error::RequestConflict(request.request_id.clone()));
            }
            let chat_id = handover.chat_id.as_str();
            let chat = read_chat(&workspace.connection, chat_id)?;
            if !workspace.chat_execution_folder_available(&chat)? {
                return waits((
                    HandoverWait::Folder,
                    "This Chat's folder is not available.".to_owned(),
                ));
            }
            let checked = match workspace.checked(
                &handover,
                &request.text,
                &request.left_out,
                request.account.as_ref(),
            )? {
                Ok(checked) => checked,
                Err(why) => return waits(why),
            };
            let listed = workspace.listed(&handover, &checked.review, &request.left_out)?;
            let no_desktop = HandoverDesktopAccess::default();
            let observed = desktop_access.unwrap_or(&no_desktop);
            let terminal_parts = workspace.handover_terminal_parts(&handover, observed)?;
            if (desktop_access.is_some() || terminal_parts.is_some()) && !observed.terminals_observed() {
                return waits((HandoverWait::Changed, TERMINAL_ACCESS_UNAVAILABLE.to_owned()));
            }
            let mut now =
                workspace.agreed_parts_for(&handover, &checked.review, &request.left_out)?;
            let mut agreed = request.agreed.clone();
            if let Some((approved, observed)) = terminal_parts {
                agreed.push(approved);
                now.push(observed);
            }
            if let Some(why) = send::difference(&agreed, &now) {
                return waits(why);
            }
            // Desktop observations remain in the device-local access snapshot.
            now.retain(|part| part.id != TERMINALS_PART);
            let mut left_out = request.left_out.clone();
            let record = format!("chat:{chat_id}:record:");
            for omitted in not_passed_on(&workspace.connection, chat_id, None)? {
                if omitted.starts_with(&record) && !left_out.contains(&omitted) {
                    left_out.push(omitted);
                }
            }
            if let Some(agent_id) = handover.to.agent_id.as_deref() {
                for omitted in not_passed_on(&workspace.connection, chat_id, Some(agent_id))? {
                    if omitted.starts_with(MEMORY_SECTION) && !left_out.contains(&omitted) {
                        left_out.push(omitted);
                    }
                }
            }
            let send::Checked {
                review,
                sections,
                account,
            } = checked;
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
            // The same approval gates submission after the destination opens.
            send::save_agreement(connection, id, &now)?;
            // Saving the message clears a scheduled restart, the kept one included.
            connection.execute(
                "UPDATE chat_handovers SET
                     continue_at = ?12, phase = ?2, message_id = ?3, sections = ?4, claim_request_id = ?5,
                     left_out = ?6, draft = ?7, to_participant = ?8, to_model = ?9,
                     to_account = ?10, refusal = NULL, waits = NULL, attempt_id = NULL, stopped = 0,
                     told_links = NULL, told_links_seq = NULL, planning_claim = ?13, listed = ?14,
                     sessions_through =
                         (SELECT COALESCE(MAX(position), 0) FROM chat_sessions WHERE chat_id = ?11)
                 WHERE id = ?1",
                params![
                    id,
                    name(HandoverPhase::Starting)?,
                    receipt.id,
                    serde_json::to_string(&sections)?,
                    request.request_id,
                    serde_json::to_string(&left_out)?,
                    request.text,
                    review.destination.participant,
                    review.destination.model,
                    review.destination.account_id,
                    chat_id,
                    handover.continue_at,
                    planning,
                    serde_json::to_string(&listed)?,
                ],
            )?;
            // What was written after the message is the destination's, and follows it.
            for behind in send::behind(connection, id)? {
                let position = log(connection, chat_id, "message", &behind)?;
                connection.execute(
                    "UPDATE chat_messages SET position = ?2, queue_position = NULL WHERE id = ?1",
                    params![behind, position],
                )?;
            }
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
    /// source has the Chat again, and the message waits for the person.
    pub fn return_chat_handover(
        &mut self,
        handover_id: &str,
        why: HandoverWait,
        sentence: Option<&str>,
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
            if let Some(message) = &handover.message_id {
                crate::design_messages::taken_back(connection, message)?;
                delete_user_input(connection, message)?;
                log(connection, chat_id, "chat", chat_id)?;
            }
            connection.execute(
                "UPDATE chat_handovers SET
                     phase = ?2, message_id = NULL, attempt_id = NULL, sections = NULL,
                     sessions_through = NULL, listed = NULL,
                     released_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'),
                     -- A Stop says more than what the program answered because of it.
                     waits = CASE WHEN ?3 = 'stopped' THEN ?3 ELSE COALESCE(waits,
                         CASE WHEN refusal IS NULL THEN ?3 ELSE 'refused' END) END,
                     refusal = CASE WHEN ?3 = 'stopped' THEN NULL
                         ELSE COALESCE(refusal, ?4) END,
                     told_links = NULL, told_links_seq = NULL,
                     planning_claim = NULL
                 WHERE id = ?1",
                params![
                    handover_id,
                    name(HandoverPhase::Review)?,
                    name(why)?,
                    sentence
                ],
            )?;
            let returned = read_one(connection, "id = ?1", [handover_id])?.ok_or_else(missing)?;
            if let Some(why) = returned.waits {
                self.note_approval_change(&returned, why, returned.refusal.as_deref(), None)?;
            }
            trim(connection, chat_id)?;
            Ok(returned)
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
