//! Addressing a saved Agent from a Chat's own composer. The recipient is fixed with
//! the input's request ID before the input is saved, so queued words keep it whatever
//! is chosen afterwards. Each Agent answers in a session of their own and the Chat's
//! original session is left as it was.

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{defaults_section, held, input_of, stored};
use crate::chats::addressing::ParticipantKey;
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{AddressedInput, Addressing, Error, Workspace};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "participation.chat_requests",
        requires: &["participation.create"],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS chat_agent_requests (
                   id TEXT NOT NULL PRIMARY KEY, chat_id TEXT NOT NULL,
                   agent_id TEXT NOT NULL, agent_name TEXT NOT NULL);
                 CREATE INDEX IF NOT EXISTS chat_agent_requests_chat
                   ON chat_agent_requests(chat_id);",
            )?;
            Ok(())
        },
        tables: &[Table::omitted(
            "chat_agent_requests",
            "device-local recipient of each addressed Chat input",
            Unchanged,
        )],
    }],
};

/// A saved input that was addressed to an Agent, by the name they had then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAgentInput {
    pub message_id: String,
    pub agent_id: String,
    pub agent_name: String,
}

/// What a Chat's composer can address and what it already has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAgents {
    /// Agents that run on this Chat's app, by name. The Agent whose Home this is
    /// answers here already and is left out.
    pub choices: Vec<ChatAgentChoice>,
    pub inputs: Vec<ChatAgentInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAgentChoice {
    pub id: String,
    pub name: String,
    pub handle: String,
}

struct Recipient {
    agent_id: String,
    agent_name: String,
}

impl Workspace {
    /// Fix who the input saved under `request_id` is for. Call it for a person's
    /// explicit send, before saving the input. Repeating it changes nothing; another
    /// recipient under the same ID is refused. It starts nothing.
    pub fn address_chat_agent(
        &mut self,
        request_id: &str,
        chat_id: &str,
        agent_id: &str,
    ) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let known: Option<(String, String)> = workspace
                .connection
                .query_row(
                    "SELECT chat_id, agent_id FROM chat_agent_requests WHERE id = ?1",
                    [request_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((chat, agent)) = known {
                return if chat == chat_id && agent == agent_id {
                    Ok(())
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            let agent = workspace.agent(agent_id)?;
            let chat = workspace.chat(chat_id)?;
            if chat.trashed {
                return Err(Error::ChatTrashed(chat.id));
            }
            let harness = agent.runs_with.harness.as_str();
            if chat.harness != harness {
                return Err(Error::Chat(other_app(&chat.harness, &agent.name, harness)));
            }
            workspace.connection.execute(
                "INSERT INTO chat_agent_requests (id, chat_id, agent_id, agent_name)
                 VALUES (?1, ?2, ?3, ?4)",
                params![request_id, chat_id, agent_id, agent.name],
            )?;
            Ok(())
        })
    }

    /// Reads only.
    pub fn chat_agents(&self, chat_id: &str) -> Result<ChatAgents, Error> {
        let chat = self.chat(chat_id)?;
        let mut choices = Vec::new();
        for agent in self.agents()? {
            if agent.runs_with.harness.as_str() == chat.harness
                && self.agent_home(&agent.id)?.chat_id.as_deref() != Some(chat_id)
            {
                choices.push(ChatAgentChoice {
                    id: agent.id,
                    name: agent.name,
                    handle: agent.handle,
                });
            }
        }
        Ok(ChatAgents {
            choices,
            inputs: self.chat_agent_inputs(chat_id)?,
        })
    }

    /// The inputs of a Chat that were addressed to an Agent, from either composer,
    /// oldest request first. Removing an Agent keeps these.
    pub fn chat_agent_inputs(&self, chat_id: &str) -> Result<Vec<ChatAgentInput>, Error> {
        self.read(|workspace| {
            let mut requests: Vec<(String, String, String)> =
                stored(&workspace.connection, "chat_id = ?1", chat_id)?
                    .into_iter()
                    .map(|request| (request.id, request.agent_id, request.agent_name))
                    .collect();
            let mut statement = workspace.connection.prepare(
                "SELECT id, agent_id, agent_name FROM chat_agent_requests
                 WHERE chat_id = ?1 ORDER BY rowid",
            )?;
            for row in
                statement.query_map([chat_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            {
                requests.push(row?);
            }
            let mut seen = BTreeSet::new();
            let mut inputs = Vec::new();
            for (request_id, agent_id, agent_name) in requests {
                if let Some(message_id) = input_of(&workspace.connection, &request_id)?
                    && seen.insert(message_id.clone())
                {
                    inputs.push(ChatAgentInput {
                        message_id,
                        agent_id,
                        agent_name,
                    });
                }
            }
            Ok(inputs)
        })
    }

    /// The addressing of an input sent from the Chat composer; `None` for any other.
    pub(super) fn chat_guest_addressing(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Option<Addressing>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT id, agent_id, agent_name FROM chat_agent_requests WHERE chat_id = ?1",
        )?;
        let requests = statement
            .query_map([chat_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Recipient {
                        agent_id: row.get(1)?,
                        agent_name: row.get(2)?,
                    },
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (request_id, recipient) in requests {
            if input_of(&self.connection, &request_id)?.as_deref() == Some(message_id) {
                return self
                    .guest_addressing(chat_id, message_id, recipient)
                    .map(Some);
            }
        }
        Ok(None)
    }

    fn guest_addressing(
        &self,
        chat_id: &str,
        message_id: &str,
        to: Recipient,
    ) -> Result<Addressing, Error> {
        let agent = match self.agent(&to.agent_id) {
            Ok(agent) => agent,
            Err(Error::AutomationAgentNotFound(_)) => {
                return Ok(held(&format!("{} is no longer available", to.agent_name)));
            }
            Err(error) => return Err(error),
        };
        let chat = self.chat(chat_id)?;
        let harness = agent.runs_with.harness.as_str();
        if chat.harness != harness {
            return Ok(held(&other_app(&chat.harness, &agent.name, harness)));
        }
        // A session is only resumed for the Project it was opened under. A discussion's
        // Chat keeps one session per Agent, shared with requests from the discussion.
        let (participant, project) = match self.chat_discussion(chat_id)? {
            Some(discussion) => (agent.id.clone(), self.discussion_project(&discussion)?),
            None => match self.resolve_chat_project(chat_id)? {
                Some(project) => (
                    ParticipantKey {
                        agent_id: &agent.id,
                        project_id: Some(&project.id),
                    }
                    .to_string(),
                    Some(project.id),
                ),
                None => (agent.id.clone(), None),
            },
        };
        let mut sections = vec![defaults_section(&agent)];
        sections.extend(self.memory_sections(
            &agent.id,
            project.as_deref(),
            harness,
            &self.chat_input_text(message_id)?,
            None,
        )?);
        let retire_session =
            self.session_holds_withdrawn_memory(chat_id, &participant, project.as_deref(), &[])?;
        Ok(Addressing::Addressed(AddressedInput {
            participant,
            sections,
            retire_session,
        }))
    }
}

fn other_app(chat: &str, agent: &str, harness: &str) -> String {
    format!("this Chat runs on {chat}, and {agent} runs with {harness}")
}
