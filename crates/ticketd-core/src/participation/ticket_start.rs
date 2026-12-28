//! A Chat started for the Agent assigned to a ticket. Like a follow-up, the Agent is
//! who the Chat was started for, so later messages are theirs. Chats stay on one
//! computer, and so does this.

use rusqlite::{OptionalExtension, params};

use super::chat::Recipient;
use crate::chats::{QUEUED_CHAT_INPUT, journal::workspace_generation};
use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Error, Ticket, TicketPatch, Workspace};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "participation.ticket_starts",
        requires: &["participation.chat_requests"],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS chat_ticket_starts (
                   chat_id TEXT NOT NULL PRIMARY KEY, ticket_id TEXT NOT NULL,
                   agent_id TEXT NOT NULL, agent_name TEXT NOT NULL,
                   request_id TEXT NOT NULL, generation TEXT NOT NULL);
                 CREATE INDEX IF NOT EXISTS chat_ticket_starts_ticket
                   ON chat_ticket_starts(ticket_id, agent_id);
                 CREATE TABLE IF NOT EXISTS ticket_start_assignments (
                   history_number INTEGER NOT NULL PRIMARY KEY);",
            )?;
            Ok(())
        },
        tables: &[
            Table::omitted(
                "chat_ticket_starts",
                "which of this device's Chats was started for an Agent on a ticket",
                Moves,
            ),
            Table::omitted(
                "ticket_start_assignments",
                "assignments made on this device together with a start",
                Moves,
            ),
        ],
    }],
};

/// The last Chat started for an Agent on a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketStart {
    pub chat_id: String,
    /// Its first message never went out.
    pub unsent: bool,
}

impl Workspace {
    /// Records that `chat_id` was started for this Agent on this ticket, and addresses
    /// its first input, saved under `request_id`. Repeating it changes nothing. It
    /// starts nothing.
    pub fn begin_ticket_start(
        &mut self,
        request_id: &str,
        chat_id: &str,
        ticket_id: &str,
        agent_id: &str,
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            let known: Option<(String, String, String)> = workspace
                .connection
                .query_row(
                    "SELECT ticket_id, agent_id, request_id FROM chat_ticket_starts
                     WHERE chat_id = ?1",
                    [chat_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            if let Some(known) = known {
                return if known == (ticket_id.into(), agent_id.into(), request_id.into()) {
                    Ok(())
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            let agent = workspace.agent(agent_id)?;
            workspace.connection.execute(
                "INSERT INTO chat_ticket_starts
                   (chat_id, ticket_id, agent_id, agent_name, request_id, generation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    chat_id,
                    ticket_id,
                    agent_id,
                    agent.name,
                    request_id,
                    workspace_generation(&workspace.connection)?
                ],
            )?;
            Ok(())
        })?;
        self.prepare_chat_input(request_id, chat_id, Some(agent_id), &[])
    }

    /// The last Chat started for this Agent on this ticket that may still be used: not
    /// in Trash, not from before a restore, and on the app the Agent runs with now.
    pub fn last_ticket_start(
        &self,
        ticket_id: &str,
        agent_id: &str,
    ) -> Result<Option<TicketStart>, Error> {
        self.read(|workspace| {
            let harness = workspace.agent(agent_id)?.runs_with.harness;
            Ok(workspace
                .connection
                .query_row(
                    &format!(
                        "SELECT s.chat_id, EXISTS (
                           SELECT 1 FROM chat_messages m WHERE m.chat_id = s.chat_id
                             AND m.position = (SELECT MIN(position) FROM chat_messages
                                               WHERE chat_id = s.chat_id)
                             AND {QUEUED_CHAT_INPUT})
                         FROM chat_ticket_starts s JOIN chats c ON c.id = s.chat_id
                         WHERE s.ticket_id = ?1 AND s.agent_id = ?2 AND s.generation = ?3
                           AND c.trashed = 0 AND c.harness = ?4
                         ORDER BY s.rowid DESC LIMIT 1"
                    ),
                    params![
                        ticket_id,
                        agent_id,
                        workspace_generation(&workspace.connection)?,
                        harness.as_str()
                    ],
                    |row| {
                        Ok(TicketStart {
                            chat_id: row.get(0)?,
                            unsent: row.get(1)?,
                        })
                    },
                )
                .optional()?)
        })
    }

    /// Whether the start made under `request_id` has a Chat that must not be written to
    /// again, so that a repeat of the request needs a new ID.
    pub fn ticket_start_retired(&self, request_id: &str) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM chat_ticket_starts s JOIN chats c ON c.id = s.chat_id
               WHERE s.request_id = ?1 AND (c.trashed = 1 OR s.generation <> ?2))",
            params![request_id, workspace_generation(&self.connection)?],
            |row| row.get(0),
        )?)
    }

    /// The Agent this Chat was started for on this ticket.
    pub fn ticket_start_agent(
        &self,
        chat_id: &str,
        ticket_id: &str,
    ) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT agent_id FROM chat_ticket_starts WHERE chat_id = ?1 AND ticket_id = ?2",
                [chat_id, ticket_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Who a Chat was started for: by following another Chat, or on a ticket.
    pub(super) fn chat_started_for(&self, chat_id: &str) -> Result<Option<Recipient>, Error> {
        if let Some(followed) = self.chat_followed(chat_id)? {
            return Ok(Some(followed.to));
        }
        Ok(self
            .connection
            .query_row(
                "SELECT agent_id, agent_name FROM chat_ticket_starts WHERE chat_id = ?1",
                [chat_id],
                |row| {
                    Ok(Recipient {
                        agent_id: row.get(0)?,
                        agent_name: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Assigns the Agent for a start that follows at once, and marks that history entry:
    /// such an assignment must not also start an Automation.
    pub fn assign_agent_to_start(
        &mut self,
        reference: &str,
        agent_id: &str,
        expected: Option<String>,
    ) -> Result<Ticket, Error> {
        self.in_write_scope(|workspace| {
            let before = workspace.show_ticket(reference)?.assigned_agent;
            let ticket = workspace.change_ticket(
                reference,
                TicketPatch {
                    assigned_agent: Some(Some(agent_id.to_owned())),
                    expected_assigned_agent: Some(expected),
                    ..TicketPatch::default()
                },
            )?;
            if before.map(|agent| agent.id) != ticket.assigned_agent.as_ref().map(|a| a.id.clone())
            {
                workspace.connection.execute(
                    "INSERT INTO ticket_start_assignments (history_number)
                     SELECT MAX(number) FROM ticket_history
                     WHERE ticket_id = ?1 AND kind = 'assigned_agent'",
                    [&ticket.id],
                )?;
            }
            Ok(ticket)
        })
    }

    /// Whether the assignment of this history entry came with its own start.
    pub fn assignment_started_work(&self, history_number: i64) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM ticket_start_assignments WHERE history_number = ?1)",
            [history_number],
            |row| row.get(0),
        )?)
    }
}
