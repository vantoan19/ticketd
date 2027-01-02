//! The desktop review handoff is saved separately from the ticket decision.
//! A failed Chat write must leave the reviewer's update and status change intact.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{
    Chat, ChatInputStanding, QUEUED_CHAT_INPUT, credit, delete_user_input, invalid, log, read_chat,
    read_message, trim,
};
use crate::write_scope::{request_outcome, save_outcome};
use crate::{Error, SendBackOutcome, Workspace, ticket_change, write_scope::WriteScope};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewHandoffUnavailable {
    NoCredit,
    Archived,
    Trashed,
    Automation,
    NoSession,
    ReviewChanged,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewHandoff {
    Unavailable { reason: ReviewHandoffUnavailable },
    Queued { chat_id: String },
    Sending { chat_id: String },
    Sent { chat_id: String },
    Uncertain { chat_id: String },
    Withdrawn { chat_id: String },
}

#[derive(Serialize, Deserialize)]
struct Target {
    chat_id: String,
    native_session_id: String,
    /// The person sent the held feedback to somebody: it is their own message now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    released: bool,
}

const KEY_PREFIX: &str = "review-handoff:";
const ORIGINAL_SESSION_UNAVAILABLE: &str =
    "the original session for this review feedback is unavailable";

fn key(activity_id: &str) -> String {
    format!("{KEY_PREFIX}{activity_id}")
}

fn target(connection: &Connection, activity_id: &str) -> Result<Option<Target>, Error> {
    let Some((request, _)) = request_outcome(connection, &key(activity_id))? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_str(&request)?))
}

/// The target of feedback that still belongs to the session that was credited.
fn tied_target(connection: &Connection, activity_id: &str) -> Result<Option<Target>, Error> {
    Ok(target(connection, activity_id)?.filter(|target| !target.released))
}

pub(super) fn is_tied(connection: &Connection, activity_id: &str) -> Result<bool, Error> {
    Ok(tied_target(connection, activity_id)?.is_some())
}

/// Ends the tie to that session; the ticket's own state reads as withdrawn, as it
/// does after an edit.
pub(super) fn untie(connection: &Connection, activity_id: &str) -> Result<(), Error> {
    if let Some(mut target) = tied_target(connection, activity_id)? {
        target.released = true;
        connection.execute(
            "UPDATE request_outcomes SET request = ?2 WHERE id = ?1",
            params![key(activity_id), serde_json::to_string(&target)?],
        )?;
    }
    Ok(())
}

fn unavailable(
    connection: &Connection,
    chat: &Chat,
) -> Result<Option<ReviewHandoffUnavailable>, Error> {
    use ReviewHandoffUnavailable::*;
    Ok(if chat.trashed {
        Some(Trashed)
    } else if chat.archived {
        Some(Archived)
    } else if crate::automation_runs::chat_owner(connection, &chat.id)?.is_some() {
        Some(Automation)
    } else {
        None
    })
}

fn standing(
    connection: &Connection,
    activity_id: &str,
    chat_id: String,
) -> Result<ReviewHandoff, Error> {
    let released = target(connection, activity_id)?.is_some_and(|target| target.released);
    let standing = read_message(connection, activity_id)?
        .filter(|_| !released)
        .map(|message| message.standing());
    Ok(match standing {
        Some(ChatInputStanding::Queued) => ReviewHandoff::Queued { chat_id },
        Some(ChatInputStanding::Delivered) => ReviewHandoff::Sent { chat_id },
        Some(ChatInputStanding::Sending) => ReviewHandoff::Sending { chat_id },
        Some(ChatInputStanding::AwaitsDecision) => ReviewHandoff::Uncertain { chat_id },
        Some(ChatInputStanding::SetAside) | None => ReviewHandoff::Withdrawn { chat_id },
    })
}

/// A review handoff's input uses the Activity ID, a Workspace-generated UUID. The
/// receipt keeps its identity even after the person withdraws or edits the input.
pub(crate) fn withdraw(connection: &Connection, activity_id: &str) -> Result<(), Error> {
    if let Some(Target { chat_id, .. }) = tied_target(connection, activity_id)?
        && read_message(connection, activity_id)?
            .is_some_and(|message| message.queued || message.held)
    {
        delete_user_input(connection, activity_id)?;
        log(connection, &chat_id, "chat", &chat_id)?;
        trim(connection, &chat_id)?;
    }
    Ok(())
}

pub(super) fn was_withdrawn(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<bool, Error> {
    Ok(
        target(connection, message_id)?.is_some_and(|target| target.chat_id == chat_id)
            && read_message(connection, message_id)?.is_none(),
    )
}

/// Only the original, eligible native session can receive this automatic input.
/// The dispatch boundary calls this while holding the same write lock as Undo.
pub(super) fn require_original_session(
    connection: &Connection,
    chat: &Chat,
    message_id: &str,
) -> Result<(), Error> {
    if let Some(target) = tied_target(connection, message_id)?
        && (target.chat_id != chat.id
            || chat.native_session_id.as_deref() != Some(&target.native_session_id)
            || unavailable(connection, chat)?.is_some())
    {
        return Err(invalid(ORIGINAL_SESSION_UNAVAILABLE));
    }
    Ok(())
}

impl Workspace {
    /// Save one handoff from the durable Send back decision, even on bridge replay.
    pub fn queue_review_handoff(
        &mut self,
        reference: &str,
        send_request_id: &str,
    ) -> Result<ReviewHandoff, Error> {
        self.chat_write(|connection| {
            let (sent, review_number) = ticket_change::saved_review_handoff_decision(connection, reference, send_request_id)?;
            let activity_id = &sent.activity.id;
            let scope = WriteScope::of(connection);
            if !ticket_change::send_back_is_current(&scope, reference, &sent)? {
                return Ok(ReviewHandoff::Unavailable {
                    reason: ReviewHandoffUnavailable::ReviewChanged,
                });
            }
            if let Some(target) = target(connection, activity_id)? {
                return standing(connection, activity_id, target.chat_id);
            }
            let answered =
                crate::workflows::outcomes::saved_decision(connection, reference, send_request_id)
                    .is_ok_and(|decision| decision.answers());
            let status_numbers = [review_number];
            let mut credits = credit::ticket_credits_scoped(
                connection,
                &sent.ticket.id,
                &sent.ticket.reference,
                Some((&[], &status_numbers)),
            )?;
            let Some(credit) = credits.statuses.remove(&review_number) else {
                return Ok(ReviewHandoff::Unavailable {
                    reason: ReviewHandoffUnavailable::NoCredit,
                });
            };
            let chat = read_chat(connection, &credit.chat_id)?;
            if let Some(reason) = unavailable(connection, &chat)? {
                return Ok(ReviewHandoff::Unavailable { reason });
            }
            // The Agent of the step the ticket went back to reads the words with its next
            // start in this Chat, so they are not sent a second time.
            if crate::workflow_runs::next_start_tells(connection, &chat.id, &sent.ticket)? {
                return Ok(ReviewHandoff::Unavailable {
                    reason: ReviewHandoffUnavailable::Automation,
                });
            }
            let Some(native_session_id) = chat.native_session_id else {
                return Ok(ReviewHandoff::Unavailable {
                    reason: ReviewHandoffUnavailable::NoSession,
                });
            };
            let text = if answered {
                format!(
                    "ticketd · Answer for {reference}\n\nYour question was answered. Read the exact answer with `ticketd activity show {reference} {activity_id}`. If that update still exists, go on where you stopped."
                )
            } else {
                format!(
                    "ticketd · Review feedback for {reference}\n\nThe reviewer sent this ticket back. Read the exact feedback with `ticketd activity show {reference} {activity_id}`. If that update still exists and applies to the current review, address it using the ticket's workflow."
                )
            };
            crate::workflow_runs::go_on(connection, &chat.id, &sent.ticket)?;
            let position = log(connection, &chat.id, "message", activity_id)?;
            connection.execute(
                "INSERT INTO chat_messages (id, chat_id, position, role, text, complete)
                 VALUES (?1, ?2, ?3, 'user', ?4, 1)",
                params![activity_id, chat.id, position, text],
            )?;
            let request = serde_json::to_string(&Target {
                chat_id: chat.id.clone(),
                native_session_id,
                released: false,
            })?;
            save_outcome(connection, &key(activity_id), &request, activity_id)?;
            trim(connection, &chat.id)?;
            Ok(ReviewHandoff::Queued { chat_id: chat.id })
        })
    }

    pub fn review_handoff_status(
        &self,
        reference: &str,
        send_request_id: &str,
    ) -> Result<Option<ReviewHandoff>, Error> {
        self.read(|workspace| {
            let connection = &workspace.connection;
            let (SendBackOutcome { activity, .. }, _) =
                ticket_change::saved_review_handoff_decision(
                    connection,
                    reference,
                    send_request_id,
                )?;
            target(connection, &activity.id)?
                .map(|target| standing(connection, &activity.id, target.chat_id))
                .transpose()
        })
    }

    /// Queue opening must preserve native history for this input.
    pub fn is_review_handoff(&self, message_id: &str) -> Result<bool, Error> {
        is_tied(&self.connection, message_id)
    }

    /// The running session can differ from the last session saved on the Chat.
    pub fn require_review_handoff_runtime(
        &self,
        message_id: &str,
        native_session_id: Option<&str>,
    ) -> Result<(), Error> {
        if let Some(target) = tied_target(&self.connection, message_id)?
            && Some(target.native_session_id.as_str()) != native_session_id
            && read_message(&self.connection, message_id)?.is_some()
        {
            return Err(invalid(ORIGINAL_SESSION_UNAVAILABLE));
        }
        Ok(())
    }

    /// Whether a native resume must keep its original session for queued feedback.
    pub fn has_queued_review_handoff(&self, chat_id: &str) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            &format!(
                "SELECT EXISTS (
                    SELECT 1 FROM chat_messages m
                    JOIN request_outcomes r ON r.id = ?2 || m.id
                    WHERE m.chat_id = ?1 AND {QUEUED_CHAT_INPUT}
                      AND COALESCE(json_extract(r.request, '$.released'), 0) = 0
                )"
            ),
            params![chat_id, KEY_PREFIX],
            |row| row.get(0),
        )?)
    }
}
