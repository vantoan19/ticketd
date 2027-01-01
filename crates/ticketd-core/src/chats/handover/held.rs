//! The messages a handover leaves waiting. A held message stays in the Chat, under the
//! name of whoever it was written for, and is never sent by itself: the person sends,
//! edits or removes each one.
//!
//! A row here only says whom a message was for. The message is held while it also is
//! unsent, so one that turns out to have been delivered is history again. A row for a
//! message whose delivery is unknown keeps its recipient for a resend.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{ChatHandover, HandoverSide};
use crate::chats::{
    UNSENT_CHAT_INPUT, advance_change_floor, log, read_chat, read_message, require_input,
    review_handoff, trim,
};
use crate::participation::other_app;
use crate::write_scope::{replay_outcome, save_outcome};
use crate::{Chat, ChatMessage, Error, Workspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldMessageKind {
    /// Words the person wrote.
    Message,
    /// A ticket sent back for another pass.
    Review,
    /// A question ticketd saved again, so that its answer can reach a discussion.
    Reply,
}

/// One held message and whom it was written for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldChatMessage {
    pub message: ChatMessage,
    pub to: HandoverSide,
    pub kind: HeldMessageKind,
    /// `None` when it may be sent as it is; otherwise why not.
    pub cannot_send: Option<String>,
}

const NOT_A_REPLY: &str = "This message carries a question from a discussion, so it cannot be sent from here yet. Edit it or remove it.";

/// Which side of a handover the messages are held for.
#[derive(Debug, Clone, Copy)]
pub(super) enum Holding {
    /// At acceptance: what was written before the handover's own message, for the one
    /// who had the Chat.
    ForSource,
    /// When that message comes back unsent: what was written after it, for the one it
    /// was written to.
    ForDestination,
}

/// The message named by `?1`, as far as it was addressed to a named Agent.
const NAMED_REQUEST: &str = "SELECT a.rowid FROM chat_agent_requests a
    LEFT JOIN agent_requests ar ON ar.id = a.id
    JOIN request_outcomes ro ON ro.id = COALESCE(ar.resume_command, a.id)
    WHERE a.chat_id = m.chat_id AND ro.outcome = json_quote(m.id)
    ORDER BY a.rowid LIMIT 1";

fn hold_sql(holding: Holding) -> String {
    let (agent_id, agent_name, harness, older, waiting) = match holding {
        // A message with an unknown delivery is saved too: a resend goes to the same
        // one. Only the delivered and the set aside have nobody left to reach.
        Holding::ForSource => (
            "h.from_agent_id",
            "h.from_agent_name",
            "h.from_harness",
            "<",
            "m.role = 'user' AND m.sub_agent_id IS NULL
             AND NOT EXISTS (
                 SELECT 1 FROM chat_submission_attempts s WHERE s.message_id = m.id
                 AND (s.delivery = 'acknowledged' OR s.turn_id IS NOT NULL
                      OR s.decision = 'discarded'))",
        ),
        Holding::ForDestination => (
            "COALESCE(h.to_agent_id, h.from_agent_id)",
            "COALESCE(h.to_agent_name, h.from_agent_name)",
            "h.to_harness",
            ">",
            UNSENT_CHAT_INPUT,
        ),
    };
    // A message an earlier handover holds keeps its first recipient.
    format!(
        "INSERT OR IGNORE INTO chat_held_messages
             (message_id, chat_id, handover_id, agent_id, agent_name, harness)
         SELECT m.id, m.chat_id, h.id,
             CASE WHEN r.rowid IS NULL THEN {agent_id} ELSE r.agent_id END,
             CASE WHEN r.rowid IS NULL THEN {agent_name} ELSE r.agent_name END,
             {harness}
         FROM chat_handovers h
         JOIN chat_messages opening ON opening.id = h.message_id
         JOIN chat_messages m ON m.chat_id = h.chat_id AND m.rowid {older} opening.rowid
         LEFT JOIN chat_agent_requests r ON r.rowid = ({NAMED_REQUEST})
         WHERE h.id = ?1 AND {waiting}"
    )
}

/// Holds what waits on one side of the handover's own message. It runs while that
/// message's row is still there.
pub(super) fn hold(
    connection: &Connection,
    handover: &ChatHandover,
    holding: Holding,
) -> Result<(), Error> {
    if connection.execute(&hold_sql(holding), [&handover.id])? > 0 {
        // These leave the history, which a change cannot say: a live view reads again.
        let chat_id = handover.chat_id.as_str();
        let sequence = log(connection, chat_id, "chat", chat_id)?;
        advance_change_floor(connection, chat_id, sequence)?;
    }
    Ok(())
}

fn held_ids_sql() -> String {
    format!(
        "SELECT h.message_id FROM chat_held_messages h
         JOIN chat_messages m ON m.id = h.message_id
         WHERE h.message_id IN (SELECT value FROM json_each(?1)) AND {UNSENT_CHAT_INPUT}"
    )
}

/// Which of these messages are held.
pub(crate) fn held_ids(
    connection: &Connection,
    message_ids: &[&str],
) -> Result<Vec<String>, Error> {
    Ok(connection
        .prepare_cached(&held_ids_sql())?
        .query_map([serde_json::to_string(message_ids)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Whom a message was saved for, held or not.
pub(crate) fn saved_recipient(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<Option<HandoverSide>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT agent_id, agent_name, harness FROM chat_held_messages
             WHERE message_id = ?2 AND chat_id = ?1",
        )?
        .query_row([chat_id, message_id], |row| {
            Ok(HandoverSide {
                agent_id: row.get(0)?,
                agent_name: row.get(1)?,
                harness: row.get(2)?,
            })
        })
        .optional()?)
}

fn list_sql() -> String {
    format!(
        "SELECT h.message_id, h.agent_id, h.agent_name, h.harness FROM chat_held_messages h
         JOIN chat_messages m ON m.id = h.message_id
         WHERE h.chat_id = ?1 AND {UNSENT_CHAT_INPUT}
         ORDER BY COALESCE(m.queue_position, m.position), m.position"
    )
}

fn kind(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<HeldMessageKind, Error> {
    if review_handoff::is_tied(connection, message_id)? {
        return Ok(HeldMessageKind::Review);
    }
    let reply: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM agent_requests r
             JOIN request_outcomes ro ON ro.id = r.resume_command
             WHERE r.chat_id = ?1 AND ro.outcome = json_quote(?2))",
        )?
        .query_row([chat_id, message_id], |row| row.get(0))?;
    Ok(if reply {
        HeldMessageKind::Reply
    } else {
        HeldMessageKind::Message
    })
}

/// Who would answer a held message sent to `to`, or to whoever is responsible now:
/// an Agent's ID and name, `None` for the ordinary Agent, or why nobody can.
type Readdressed = Result<Option<(String, String)>, String>;

impl Workspace {
    fn readdressed(&self, chat: &Chat, to: Option<&str>) -> Result<Readdressed, Error> {
        let (id, known_name) = match to {
            Some(id) => (id.to_owned(), None),
            None => match self.chat_owner(&chat.id)?.agent {
                Some(agent) => (agent.id, Some(agent.name)),
                None => return Ok(Ok(None)),
            },
        };
        let agent = match self.agent(&id) {
            Ok(agent) => agent,
            Err(Error::AutomationAgentNotFound(_)) => {
                let name = known_name.as_deref().unwrap_or("That Agent");
                return Ok(Err(format!("{name} is no longer available")));
            }
            Err(error) => return Err(error),
        };
        let harness = agent.runs_with.harness.as_str();
        Ok(if self.agent_answers_in(chat, &id, harness)? {
            Ok(Some((id, agent.name)))
        } else {
            Err(other_app(&chat.harness, &agent.name, harness))
        })
    }

    /// The Chat's held messages, in the order they waited in.
    pub fn chat_held_messages(&self, chat_id: &str) -> Result<Vec<HeldChatMessage>, Error> {
        self.read(|workspace| {
            let connection = &workspace.connection;
            let chat = read_chat(connection, chat_id)?;
            let rows = connection
                .prepare_cached(&list_sql())?
                .query_map([chat_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        HandoverSide {
                            agent_id: row.get(1)?,
                            agent_name: row.get(2)?,
                            harness: row.get(3)?,
                        },
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if rows.is_empty() {
                return Ok(Vec::new());
            }
            let unavailable = if chat.trashed {
                Some("Restore this Chat from Trash to send it.".to_owned())
            } else if workspace.open_chat_handover(chat_id)?.is_some() {
                Some("A handoff is waiting in this Chat. Finish or cancel it first.".to_owned())
            } else {
                workspace.readdressed(&chat, None)?.err()
            };
            let mut held = Vec::with_capacity(rows.len());
            for (id, to) in rows {
                let Some(message) = read_message(connection, &id)? else {
                    continue;
                };
                let kind = kind(connection, chat_id, &id)?;
                let cannot_send = if kind == HeldMessageKind::Reply {
                    Some(NOT_A_REPLY.to_owned())
                } else if message.editing {
                    Some("This message is being edited.".to_owned())
                } else {
                    unavailable.clone()
                };
                held.push(HeldChatMessage {
                    message,
                    to,
                    kind,
                    cannot_send,
                });
            }
            Ok(held)
        })
    }

    /// A held message goes only when the person sends it from where it is held.
    pub fn require_not_held_chat_input(&self, message_id: &str) -> Result<(), Error> {
        if held_ids(&self.connection, &[message_id])?.is_empty() {
            return Ok(());
        }
        Err(Error::Chat(
            "This message was held when the Chat changed hands. Send it from the held messages."
                .to_owned(),
        ))
    }

    /// Puts one held message back at the end of the Queue, for `to` (an Agent's ID) or
    /// for whoever is responsible now. It sends nothing. Repeating the command returns
    /// the same message.
    pub fn release_held_chat_input(
        &mut self,
        command_id: &str,
        chat_id: &str,
        message_id: &str,
        to: Option<&str>,
    ) -> Result<ChatMessage, Error> {
        if command_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        self.in_immediate_write(|workspace| {
            let connection = &workspace.connection;
            let missing = || Error::Chat("saved input is missing".to_owned());
            let request = json!({
                "operation": "release_held_chat_input",
                "chat_id": chat_id,
                "message_id": message_id,
                "to": to,
            })
            .to_string();
            if let Some(id) = replay_outcome::<String>(connection, command_id, &request)? {
                return read_message(connection, &id)?.ok_or_else(missing);
            }
            let chat = read_chat(connection, chat_id)?;
            if chat.trashed {
                return Err(Error::ChatTrashed(chat_id.to_owned()));
            }
            super::require_unheld(connection, chat_id)?;
            let message = require_input(connection, chat_id, message_id)?;
            let refused = |reason: &str| Err(Error::Chat(reason.to_owned()));
            if !message.held {
                return refused("This message is not waiting for you to send it.");
            }
            if message.editing {
                return refused("This message is being edited.");
            }
            if kind(connection, chat_id, message_id)? == HeldMessageKind::Reply {
                return refused(NOT_A_REPLY);
            }
            let to = workspace.readdressed(&chat, to)?.map_err(Error::Chat)?;
            connection.execute(
                "DELETE FROM chat_agent_requests WHERE rowid IN (
                     SELECT a.rowid FROM chat_agent_requests a
                     LEFT JOIN agent_requests ar ON ar.id = a.id
                     JOIN request_outcomes ro ON ro.id = COALESCE(ar.resume_command, a.id)
                     WHERE a.chat_id = ?1 AND ro.outcome = json_quote(?2))",
                [chat_id, message_id],
            )?;
            if let Some((agent_id, agent_name)) = to {
                connection.execute(
                    "INSERT INTO chat_agent_requests (id, chat_id, agent_id, agent_name)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![command_id, chat_id, agent_id, agent_name],
                )?;
            }
            save_outcome(connection, command_id, &request, message_id)?;
            connection.execute(
                "DELETE FROM chat_held_messages WHERE message_id = ?1",
                [message_id],
            )?;
            review_handoff::untie(connection, message_id)?;
            // Positions are change sequences, so this one is the latest there is.
            let sequence = log(connection, chat_id, "message", message_id)?;
            connection.execute(
                "UPDATE chat_messages SET position = ?2, queue_position = NULL WHERE id = ?1",
                params![message_id, sequence],
            )?;
            log(connection, chat_id, "chat", chat_id)?;
            trim(connection, chat_id)?;
            read_message(connection, message_id)?.ok_or_else(missing)
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

    use rusqlite::params;

    use super::{Holding, held_ids_sql, hold_sql, list_sql};
    use crate::Workspace;

    /// A Chat's own rows are read through an index, however many other Chats there are.
    #[test]
    fn no_query_reads_the_messages_of_other_chats() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let connection = &workspace.connection;
        connection
            .execute_batch(
                "INSERT INTO chats (id, harness, execution_folder) VALUES ('c', 'h', '/w');
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
                 INSERT INTO chat_messages (id, chat_id, position, role, text, complete)
                 SELECT 'm' || i, 'c', i, 'user', 'x', 1 FROM n;",
            )
            .unwrap();
        for sql in [
            hold_sql(Holding::ForSource),
            hold_sql(Holding::ForDestination),
            list_sql(),
            held_ids_sql(),
        ] {
            let plan: Vec<String> = connection
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(params!["c"], |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            for step in &plan {
                // `json_each` and the recipients of one Chat are the only lists walked.
                assert!(
                    !step.starts_with("SCAN ") || step.contains("VIRTUAL TABLE"),
                    "{step} in {plan:?}"
                );
            }
        }
    }
}
