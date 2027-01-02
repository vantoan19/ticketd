//! A Chat started for the Agent assigned to a ticket. Like a follow-up, the Agent is
//! who the Chat was started for, so later messages are theirs. Chats stay on one
//! computer, and so does this.

use rusqlite::{OptionalExtension, params};

use super::chat::Recipient;
use crate::chats::{UNSENT_CHAT_INPUT, addressing::set_participant, journal::workspace_generation};
use crate::events::{self, Acting};
use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::write_scope::request_outcome;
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
                   ON chat_ticket_starts(ticket_id, agent_id);",
            )?;
            Ok(())
        },
        tables: &[Table::omitted(
            "chat_ticket_starts",
            "which of this device's Chats was started for an Agent on a ticket",
            Moves,
        )],
    }],
};

/// The last Chat started for an Agent on a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketStart {
    pub chat_id: String,
    /// The ID its first message is saved and addressed under.
    pub request_id: String,
    pub first_message: FirstMessage,
    /// A message went out and its turn has not ended. The records say so before the
    /// Chat's live state does.
    pub working: bool,
}

/// How far a start's first message got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstMessage {
    /// The Agent's app never opened, so it was not saved.
    Unsaved,
    /// Saved, and never handed to the Agent's app.
    Queued,
    /// Handed over, or removed by the person.
    Sent,
}

impl Workspace {
    /// Records that `chat_id` was started for this Agent on this ticket, makes its next
    /// session the Agent's, and addresses its first input, saved under `request_id`.
    /// Repeating it changes nothing. It starts nothing.
    pub fn begin_ticket_start(
        &mut self,
        request_id: &str,
        chat_id: &str,
        ticket_id: &str,
        agent_id: &str,
    ) -> Result<(), Error> {
        self.begin_ticket_start_with_visit(request_id, chat_id, ticket_id, agent_id, None)
    }

    /// Bind an Assign and start Chat to the same visit that supplied its message.
    pub fn begin_ticket_start_with_visit(
        &mut self,
        request_id: &str,
        chat_id: &str,
        ticket_id: &str,
        agent_id: &str,
        visit: Option<&str>,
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
                let bound = crate::workflow_runs::work(&workspace.connection, chat_id)?;
                return if known == (ticket_id.into(), agent_id.into(), request_id.into())
                    && bound.as_ref().map(|work| work.visit.as_str()) == visit
                {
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
            if let Some(visit) = visit {
                let reference: String = workspace.connection.query_row(
                    "SELECT reference FROM tickets WHERE id = ?1",
                    [ticket_id],
                    |row| row.get(0),
                )?;
                let ticket = workspace.show_ticket(&reference)?;
                crate::workflow_runs::bind(&workspace.connection, chat_id, &ticket, visit)?;
            }
            // The first session opens before the first message, so it must be theirs.
            let (participant, _) = workspace.guest_scope(chat_id, &agent, &[])?;
            set_participant(&workspace.connection, chat_id, Some(&participant))?;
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
        self.last_ticket_start_for_visit(ticket_id, agent_id, None)
    }

    pub fn last_ticket_start_for_visit(
        &self,
        ticket_id: &str,
        agent_id: &str,
        visit: Option<&str>,
    ) -> Result<Option<TicketStart>, Error> {
        self.read(|workspace| {
            let harness = workspace.agent(agent_id)?.runs_with.harness;
            let found: Option<(String, String, bool, bool, bool)> = workspace
                .connection
                .query_row(
                    &format!(
                        "SELECT s.chat_id, s.request_id,
                           EXISTS (SELECT 1 FROM chat_messages m WHERE m.chat_id = s.chat_id),
                           EXISTS (SELECT 1 FROM chat_messages m WHERE m.chat_id = s.chat_id
                             AND m.position = (SELECT MIN(position) FROM chat_messages
                                               WHERE chat_id = s.chat_id)
                             AND {UNSENT_CHAT_INPUT}),
                           EXISTS (SELECT 1 FROM chat_turns t
                             WHERE t.chat_id = s.chat_id AND t.state = 'active')
                           OR EXISTS (SELECT 1 FROM chat_submission_attempts a
                             WHERE a.chat_id = s.chat_id AND a.delivery = 'possible'
                             AND a.turn_id IS NULL)
                         FROM chat_ticket_starts s JOIN chats c ON c.id = s.chat_id
                         LEFT JOIN workflow_chat_work w ON w.chat_id = s.chat_id
                         WHERE w.visit IS ?5 AND w.result_receipt IS NULL
                           AND s.ticket_id = ?1 AND s.agent_id = ?2 AND s.generation = ?3
                           AND c.trashed = 0 AND c.harness = ?4
                         ORDER BY s.rowid DESC LIMIT 1"
                    ),
                    params![
                        ticket_id,
                        agent_id,
                        workspace_generation(&workspace.connection)?,
                        harness.as_str(),
                        visit,
                    ],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .optional()?;
            let Some((chat_id, request_id, any, queued, working)) = found else {
                return Ok(None);
            };
            let first_message = if queued {
                FirstMessage::Queued
            } else if any || request_outcome(&workspace.connection, &request_id)?.is_some() {
                FirstMessage::Sent
            } else {
                FirstMessage::Unsaved
            };
            Ok(Some(TicketStart {
                chat_id,
                request_id,
                first_message,
                working,
            }))
        })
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

    /// The saved Agent's name a Chat's row shows: whoever it was handed to, else who
    /// it was started for. An Agent's Home is named by the Home itself.
    pub fn started_chat_agent_name(&self, chat_id: &str) -> Result<Option<String>, Error> {
        let owner = self.chat_owner(chat_id)?;
        if owner.handover_id.is_some() {
            return Ok(owner.agent.map(|agent| agent.name));
        }
        Ok(self
            .chat_started_for(chat_id)?
            .map(|recipient| recipient.agent_name))
    }

    /// Who a Chat was started for: by following another Chat, on a ticket, or from a
    /// Design.
    pub(crate) fn chat_started_for(&self, chat_id: &str) -> Result<Option<Recipient>, Error> {
        if let Some(followed) = self.chat_followed(chat_id)? {
            // One with no saved Agent is the harness's own.
            return Ok(Some(followed.to).filter(|to| !to.agent_id.is_empty()));
        }
        let on_ticket = self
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
            .optional()?;
        if on_ticket.is_some() {
            return Ok(on_ticket);
        }
        // A Chat whose first message came from a Design for a saved Agent.
        Ok(self
            .connection
            .prepare_cached(
                "SELECT a.id, a.name FROM chat_messages m
                 JOIN design_messages d ON d.message_id = m.id AND d.purpose IN ('change', 'ask')
                 JOIN automation_agents a ON a.id = d.sent_to AND a.trashed = 0
                 WHERE m.chat_id = ?1 AND m.position =
                     (SELECT min(position) FROM chat_messages WHERE chat_id = ?1)",
            )?
            .query_row([chat_id], |row| {
                Ok(Recipient {
                    agent_id: row.get(0)?,
                    agent_name: row.get(1)?,
                })
            })
            .optional()?)
    }

    /// Assigns the Agent for a start that follows at once.
    pub fn assign_agent_to_start(
        &mut self,
        reference: &str,
        agent_id: &str,
        expected: Option<String>,
    ) -> Result<Ticket, Error> {
        self.in_write_scope(|workspace| {
            let own = events::actor(&workspace.connection)?;
            // It comes with its own start, so it logs no event that could start an
            // Automation too. An error undoes the actor with the savepoint.
            events::set_actor(&workspace.connection, Some(Acting::Silent))?;
            let ticket = workspace.change_ticket(
                reference,
                TicketPatch {
                    assigned_agent: Some(Some(agent_id.to_owned())),
                    expected_assigned_agent: Some(expected),
                    ..TicketPatch::default()
                },
            )?;
            events::set_actor(&workspace.connection, own)?;
            Ok(ticket)
        })
    }
}
