//! Addressing a saved Agent from a Chat's own composer. The recipient is fixed with
//! the input's request ID before the input is saved, so queued words keep it whatever
//! is chosen afterwards. Each Agent answers in a session of their own and the Chat's
//! original session is left as it was.

use std::collections::BTreeSet;

use std::path::Path;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Asked, ChatFollowUp, MEMORY_SECTION, NEW_DISCUSSION, defaults_section, follow_up_exclusions,
    held, input_of, profile_section, stored,
};
use crate::chats::addressing::ParticipantKey;
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{
    AddressedInput, Addressing, Agent, ChatLink, ContextSection, ContextSectionKind, Error,
    SessionModel, Workspace,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        EXCLUSIONS,
        Migration {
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
        },
    ],
};

const EXCLUSIONS: Migration = Migration {
    id: "participation.chat_exclusions",
    requires: &[],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS chat_input_exclusions (
               id TEXT NOT NULL PRIMARY KEY, chat_id TEXT NOT NULL, excluded TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS chat_input_exclusions_chat
               ON chat_input_exclusions(chat_id);",
        )?;
        Ok(())
    },
    tables: &[Table::omitted(
        "chat_input_exclusions",
        "device-local context each Chat input leaves out",
        Unchanged,
    )],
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
    /// Agents on another Chat app, by name: asking one continues in a new Chat.
    pub elsewhere: Vec<ChatAgentElsewhere>,
    /// Who answers words with no recipient: the Agent asked last in a discussion's
    /// Chat, the one whose Home this is, or the one a follow-up was started for.
    /// `None` in an ordinary Chat.
    pub answering: Option<ChatAgentChoice>,
    /// Saved inputs that leave context out.
    pub skipped: Vec<ChatInputSkips>,
    /// The Chat this one continues.
    pub follows: Option<ChatFollowUp>,
    /// Chats that continue this one, oldest first.
    pub followed_by: Vec<ChatFollowUp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAgentElsewhere {
    pub id: String,
    pub name: String,
    pub handle: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInputSkips {
    pub message_id: String,
    pub excluded: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAgentChoice {
    pub id: String,
    pub name: String,
    pub handle: String,
}

pub(super) struct Recipient {
    pub(super) agent_id: String,
    pub(super) agent_name: String,
}

impl Workspace {
    /// [`Workspace::prepare_chat_input`] for a recipient and nothing left out.
    pub fn address_chat_agent(
        &mut self,
        request_id: &str,
        chat_id: &str,
        agent_id: &str,
    ) -> Result<(), Error> {
        self.prepare_chat_input(request_id, chat_id, Some(agent_id), &[])
    }

    /// Fix who the input saved under `request_id` is for, and the context sections it
    /// leaves out. Call it for a person's explicit send, before saving the input.
    /// Repeating it changes nothing; anything else under the same ID is refused. It
    /// starts nothing.
    pub fn prepare_chat_input(
        &mut self,
        request_id: &str,
        chat_id: &str,
        agent_id: Option<&str>,
        excluded: &[String],
    ) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let recipient: Option<(String, String)> = workspace
                .connection
                .query_row(
                    "SELECT chat_id, agent_id FROM chat_agent_requests WHERE id = ?1",
                    [request_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let skipped: Option<(String, String)> = workspace
                .connection
                .query_row(
                    "SELECT chat_id, excluded FROM chat_input_exclusions WHERE id = ?1",
                    [request_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let encoded = serde_json::to_string(excluded)?;
            if recipient.is_some() || skipped.is_some() {
                let same_recipient = match (&recipient, agent_id) {
                    (Some((chat, known)), Some(agent)) => chat == chat_id && known == agent,
                    (None, None) => true,
                    _ => false,
                };
                let same_skips = match &skipped {
                    Some((chat, known)) => chat == chat_id && *known == encoded,
                    None => excluded.is_empty(),
                };
                return if same_recipient && same_skips {
                    Ok(())
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            if let Some(agent_id) = agent_id {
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
            }
            if !excluded.is_empty() {
                workspace.connection.execute(
                    "INSERT INTO chat_input_exclusions (id, chat_id, excluded)
                     VALUES (?1, ?2, ?3)",
                    params![request_id, chat_id, encoded],
                )?;
            }
            Ok(())
        })
    }

    /// Exactly what sending `text` from this Chat's composer would supply now with the
    /// input, in order. A Home Chat's defaults travel with its Turn and lead the list.
    /// Empty for words no Agent answers. Reads only.
    pub fn preview_chat_input_context(
        &self,
        chat_id: &str,
        recipient: Option<&str>,
        text: &str,
        adding: &[ChatLink],
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let chat = workspace.chat(chat_id)?;
            let started_for = match recipient {
                Some(_) => None,
                None => workspace.chat_followed(chat_id)?,
            };
            let recipient = recipient.or(started_for
                .as_ref()
                .map(|followed| followed.to.agent_id.as_str()));
            if let Some(agent_id) = recipient {
                let agent = workspace.agent(agent_id)?;
                if chat.harness != agent.runs_with.harness.as_str() {
                    return Ok(Vec::new());
                }
                let (participant, project) = workspace.guest_scope(chat_id, &agent, adding)?;
                let sections = workspace.guest_sections(
                    &agent,
                    project.as_deref(),
                    &chat.harness,
                    text,
                    excluded,
                )?;
                return workspace.as_sent(chat_id, participant, sections);
            }
            if let Some(discussion) = workspace.chat_discussion(chat_id)? {
                let Some(request) = stored(&workspace.connection, "chat_id = ?1", chat_id)?.pop()
                else {
                    return Ok(Vec::new());
                };
                let excluded = follow_up_exclusions(
                    serde_json::from_str(&request.excluded)?,
                    excluded.to_vec(),
                );
                let asked = Asked {
                    question: text,
                    harness: Some(&chat.harness),
                    excluded: &excluded,
                    change: None,
                    thread: None,
                };
                let sections =
                    workspace.context_for_words(&discussion, &request.agent_id, asked)?;
                return workspace.as_sent(chat_id, request.agent_id, sections);
            }
            let Some(agent_id) = workspace.home_chat_agent(chat_id)? else {
                return Ok(Vec::new());
            };
            let agent = workspace.agent(&agent_id)?;
            let project = workspace.resolve_chat_project_with(chat_id, adding)?;
            let sections = workspace.home_memory_sections(
                &agent_id,
                project.as_ref().map(|project| project.id.as_str()),
                &chat.harness,
                text,
                excluded,
            )?;
            let mut sent = workspace.home_turn_sections(chat_id, &agent)?;
            sent.extend(workspace.as_sent(chat_id, agent_id, sections)?);
            Ok(sent)
        })
    }

    /// [`Workspace::preview_chat_input_context`] for the first words of a Home Chat
    /// that does not exist yet, from what it would be created with. Reads only.
    #[allow(clippy::too_many_arguments)] // The unsaved Chat's parts, then the message's.
    pub fn preview_new_home_context(
        &self,
        agent_id: &str,
        harness: &str,
        folder: Option<&Path>,
        worktree_id: Option<Uuid>,
        links: &[ChatLink],
        text: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let agent = workspace.agent(agent_id)?;
            let project = workspace.resolve_new_chat_project(folder, worktree_id, links)?;
            // A Chat not created yet has no ID to name.
            let mut sections = workspace.home_turn_sections(NEW_DISCUSSION, &agent)?;
            sections.extend(workspace.home_memory_sections(
                agent_id,
                project.as_ref().map(|project| project.id.as_str()),
                harness,
                text,
                excluded,
            )?);
            Ok(sections)
        })
    }

    /// `sections` with what the host adds to every addressed input as it sends it:
    /// the advisers and any advice still owed.
    pub(super) fn as_sent(
        &self,
        chat_id: &str,
        participant: String,
        sections: Vec<ContextSection>,
    ) -> Result<Vec<ContextSection>, Error> {
        let addressing = Addressing::Addressed(AddressedInput {
            participant,
            sections,
            retire_session: false,
            model: SessionModel::Chat,
        });
        match self.extend_lead_addressing(chat_id, addressing)? {
            Addressing::Addressed(input) => Ok(input.sections),
            Addressing::Ordinary | Addressing::Held { .. } => {
                Err(Error::Chat("the context could not be previewed".to_owned()))
            }
        }
    }

    /// What a Home Chat's Turn says of its Agent apart from the input: their defaults
    /// as the person wrote them, and who they may ask.
    fn home_turn_sections(
        &self,
        chat_id: &str,
        agent: &Agent,
    ) -> Result<Vec<ContextSection>, Error> {
        let mut opening = format!("You are {}.", agent.name);
        if !agent.description.trim().is_empty() {
            opening.push_str("\n\n");
            opening.push_str(agent.description.trim());
        }
        let mut sections = vec![profile_section(agent, opening)];
        if let Some(guide) = self.adviser_guide(chat_id, agent)? {
            sections.push(ContextSection::new(
                format!("agent:{}:advisers", agent.id),
                ContextSectionKind::AgentDefaults,
                guide,
            ));
        }
        Ok(sections)
    }

    /// Reads only.
    pub fn chat_agents(&self, chat_id: &str) -> Result<ChatAgents, Error> {
        self.read(|workspace| {
            let chat = workspace.chat(chat_id)?;
            let answering = match workspace.chat_discussion(chat_id)? {
                Some(_) => stored(&workspace.connection, "chat_id = ?1", chat_id)?
                    .pop()
                    .map(|request| request.agent_id),
                None => match workspace.chat_followed(chat_id)? {
                    Some(followed) => Some(followed.to.agent_id),
                    None => workspace.home_chat_agent(chat_id)?,
                },
            };
            let (follows, followed_by) = workspace.chat_follow_ups(chat_id)?;
            let mut agents = ChatAgents {
                choices: Vec::new(),
                inputs: workspace.chat_agent_inputs(chat_id)?,
                elsewhere: Vec::new(),
                answering: None,
                skipped: workspace.chat_input_skips(chat_id)?,
                follows,
                followed_by,
            };
            for agent in workspace.agents()? {
                let choice = ChatAgentChoice {
                    id: agent.id,
                    name: agent.name,
                    handle: agent.handle,
                };
                if answering.as_deref() == Some(choice.id.as_str()) {
                    agents.answering = Some(choice.clone());
                }
                if workspace.agent_home(&choice.id)?.chat_id.as_deref() == Some(chat_id) {
                    continue;
                }
                let harness = agent.runs_with.harness.as_str();
                if harness == chat.harness {
                    agents.choices.push(choice);
                } else {
                    agents.elsewhere.push(ChatAgentElsewhere {
                        reason: other_app(&chat.harness, &choice.name, harness),
                        id: choice.id,
                        name: choice.name,
                        handle: choice.handle,
                    });
                }
            }
            Ok(agents)
        })
    }

    /// The context sections a saved input typed in this Chat leaves out.
    pub(super) fn left_out(&self, chat_id: &str, message_id: &str) -> Result<Vec<String>, Error> {
        Ok(self
            .chat_exclusions(chat_id)?
            .into_iter()
            .find(|skips| skips.message_id == message_id)
            .map(|skips| skips.excluded)
            .unwrap_or_default())
    }

    fn chat_exclusions(&self, chat_id: &str) -> Result<Vec<ChatInputSkips>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT id, excluded FROM chat_input_exclusions WHERE chat_id = ?1 ORDER BY rowid",
        )?;
        let rows = statement
            .query_map([chat_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut skips = Vec::new();
        for (request_id, excluded) in rows {
            if let Some(message_id) = input_of(&self.connection, &request_id)? {
                skips.push(ChatInputSkips {
                    message_id,
                    excluded: serde_json::from_str(&excluded)?,
                });
            }
        }
        Ok(skips)
    }

    /// Every saved input that leaves something out, sent from either composer. Of a
    /// discussion's request only the saved facts are carried over to another send.
    fn chat_input_skips(&self, chat_id: &str) -> Result<Vec<ChatInputSkips>, Error> {
        let mut skips = self.chat_exclusions(chat_id)?;
        for request in stored(&self.connection, "chat_id = ?1", chat_id)? {
            let mut excluded: Vec<String> = serde_json::from_str(&request.excluded)?;
            excluded.retain(|id| id.starts_with(MEMORY_SECTION));
            if !excluded.is_empty()
                && let Some(message_id) = input_of(&self.connection, &request.id)?
            {
                skips.push(ChatInputSkips {
                    message_id,
                    excluded,
                });
            }
        }
        Ok(skips)
    }

    /// The saved facts a Home Chat's input is given.
    pub(super) fn home_memory_sections(
        &self,
        agent_id: &str,
        project_id: Option<&str>,
        harness: &str,
        text: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let mut sections = self.memory_sections(agent_id, project_id, harness, text, None)?;
        sections.retain(|section| !excluded.contains(&section.id));
        Ok(sections)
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
                    .guest_addressing(chat_id, message_id, recipient, Some(&request_id))
                    .map(Some);
            }
        }
        Ok(None)
    }

    /// `request_id` is the one the input was addressed with, if it was.
    pub(super) fn guest_addressing(
        &self,
        chat_id: &str,
        message_id: &str,
        to: Recipient,
        request_id: Option<&str>,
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
        let (participant, project) = self.guest_scope(chat_id, &agent, &[])?;
        let excluded = self.left_out(chat_id, message_id)?;
        let mut sections = self.guest_sections(
            &agent,
            project.as_deref(),
            harness,
            &self.chat_input_text(message_id)?,
            &excluded,
        )?;
        if let Some(request_id) = request_id {
            sections.extend(self.carried_chat(chat_id, request_id, &excluded)?);
        }
        let retire_session = self.session_holds_withdrawn_memory(
            chat_id,
            &participant,
            project.as_deref(),
            &excluded,
        )?;
        Ok(Addressing::Addressed(AddressedInput {
            participant,
            sections,
            retire_session,
            model: SessionModel::Chat,
        }))
    }

    /// The session a guest answers in, and the Project whose facts belong there. A
    /// session is only resumed for the Project it was opened under. A discussion's
    /// Chat keeps one session per Agent, shared with requests from the discussion.
    fn guest_scope(
        &self,
        chat_id: &str,
        agent: &Agent,
        adding: &[ChatLink],
    ) -> Result<(String, Option<String>), Error> {
        Ok(match self.chat_discussion(chat_id)? {
            Some(discussion) => (
                agent.id.clone(),
                self.readable_discussion_project(&discussion)?,
            ),
            None => match self.resolve_chat_project_with(chat_id, adding)? {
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
        })
    }

    /// Instructions are never left out: a guest without their own would be given the
    /// defaults of the Home they are a guest in.
    pub(super) fn guest_sections(
        &self,
        agent: &Agent,
        project_id: Option<&str>,
        harness: &str,
        text: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let mut sections = vec![defaults_section(agent)];
        sections.extend(self.home_memory_sections(&agent.id, project_id, harness, text, excluded)?);
        Ok(sections)
    }
}

pub(super) fn other_app(chat: &str, agent: &str, harness: &str) -> String {
    format!("this Chat runs on {chat}, and {agent} runs with {harness}")
}
