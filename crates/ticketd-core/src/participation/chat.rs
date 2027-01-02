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
    Asked, ChatFollowUp, MEMORY_SECTION, defaults_section, follow_up_exclusions, held,
    profile_section, stored,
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
    /// Inputs that name nobody, with the Agent who was responsible when they were sent.
    /// Only in a Chat that was handed over, whose answers come from more than one.
    pub unaddressed: Vec<ChatAgentInput>,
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

pub(crate) struct Recipient {
    pub(crate) agent_id: String,
    pub(crate) agent_name: String,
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
                if !workspace.agent_answers_in(&chat, &agent.id, harness)? {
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
            let unnamed = match recipient {
                Some(_) => None,
                None => match workspace.chat_owner(chat_id)? {
                    // The Home's own Agent is read as their Home below.
                    owner if owner.handover_id.is_some() => {
                        let home = workspace.home_chat_agent(chat_id)?;
                        owner
                            .agent
                            .map(|agent| agent.id)
                            .filter(|agent| Some(agent) != home.as_ref())
                    }
                    _ => workspace.chat_started_for(chat_id)?.map(|to| to.agent_id),
                },
            };
            let recipient = recipient.or(unnamed.as_deref());
            if let Some(agent_id) = recipient {
                let agent = workspace.agent(agent_id)?;
                if !workspace.agent_answers_in(&chat, agent_id, agent.runs_with.harness.as_str())? {
                    return Ok(Vec::new());
                }
                let (participant, project) = workspace.guest_scope(chat_id, &agent, adding)?;
                let mut excluded = excluded.to_vec();
                excluded.extend(crate::chats::handover::not_passed_on(
                    &workspace.connection,
                    chat_id,
                    Some(&agent.id),
                )?);
                let sections = workspace.guest_sections(
                    &agent,
                    project.as_deref(),
                    &chat.harness,
                    text,
                    &excluded,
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
            let mut excluded = excluded.to_vec();
            excluded.extend(crate::chats::handover::not_passed_on(
                &workspace.connection,
                chat_id,
                Some(&agent_id),
            )?);
            let sections = workspace.home_memory_sections(
                &agent_id,
                project.as_ref().map(|project| project.id.as_str()),
                &chat.harness,
                text,
                &excluded,
            )?;
            let mut sent = workspace.home_turn_sections(&agent)?;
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
            let mut sections = workspace.home_turn_sections(&agent)?;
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
    pub(crate) fn as_sent(
        &self,
        chat_id: &str,
        participant: String,
        sections: Vec<ContextSection>,
    ) -> Result<Vec<ContextSection>, Error> {
        let addressing = Addressing::Addressed(AddressedInput {
            participant: Some(participant),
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
    fn home_turn_sections(&self, agent: &Agent) -> Result<Vec<ContextSection>, Error> {
        let mut opening = format!("You are {}.", agent.name);
        if !agent.description.trim().is_empty() {
            opening.push_str("\n\n");
            opening.push_str(agent.description.trim());
        }
        let mut sections = vec![profile_section(agent, opening)];
        if let Some(guide) = self.adviser_guide(agent)? {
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
            let home_owner = workspace.home_chat_agent(chat_id)?;
            let current_home_owner = match &home_owner {
                Some(owner) if workspace.agent_home(owner)?.chat_id.as_deref() == Some(chat_id) => {
                    Some(owner.as_str())
                }
                _ => None,
            };
            // A plain message typed in a planning Chat reaches the ordinary Agent until
            // somebody took the Chat over, so nobody is named as answering it before.
            let owner = workspace.chat_owner(chat_id)?;
            let unnamed_planner = owner.handover_id.is_none()
                && crate::today::planning_chat(&workspace.connection, chat_id)?;
            let answering = owner
                .agent
                .map(|agent| agent.id)
                .filter(|_| !unnamed_planner);
            let (follows, followed_by) = workspace.chat_follow_ups(chat_id)?;
            let inputs = workspace.chat_agent_inputs(chat_id)?;
            let unaddressed = crate::chats::handover::unaddressed(&workspace.connection, chat_id)?
                .into_iter()
                .filter(|sent| {
                    inputs
                        .iter()
                        .all(|input| input.message_id != sent.message_id)
                })
                .collect();
            let mut agents = ChatAgents {
                choices: Vec::new(),
                inputs,
                unaddressed,
                elsewhere: Vec::new(),
                answering: None,
                skipped: workspace.chat_input_skips(chat_id)?,
                follows,
                followed_by,
            };
            for agent in crate::agents::chat_choices(&workspace.connection)? {
                let choice = ChatAgentChoice {
                    id: agent.id,
                    name: agent.name,
                    handle: agent.handle,
                };
                if answering.as_deref() == Some(choice.id.as_str()) {
                    agents.answering = Some(choice.clone());
                }
                // A Home's Agent is not asked into it, until another holds it.
                if current_home_owner == Some(choice.id.as_str())
                    && !answering.as_ref().is_some_and(|held| held != &choice.id)
                {
                    continue;
                }
                let harness = agent.harness.as_str();
                if workspace.agent_answers_in(&chat, &choice.id, harness)? {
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
        let outcome = serde_json::to_string(message_id)?;
        let excluded: Option<String> = self
            .connection
            .prepare_cached(
                "SELECT e.excluded
                 FROM chat_input_exclusions e
                 LEFT JOIN agent_requests ar ON ar.id = e.id
                 JOIN request_outcomes ro ON ro.id = COALESCE(ar.resume_command, e.id)
                 WHERE e.chat_id = ?1 AND ro.outcome = ?2
                 ORDER BY e.rowid
                 LIMIT 1",
            )?
            .query_row(params![chat_id, outcome], |row| row.get(0))
            .optional()?;
        match excluded {
            Some(excluded) => Ok(serde_json::from_str(&excluded)?),
            None => Ok(Vec::new()),
        }
    }

    /// Every saved input that leaves something out, sent from either composer. Of a
    /// discussion's request only the saved facts are carried over to another send.
    fn chat_input_skips(&self, chat_id: &str) -> Result<Vec<ChatInputSkips>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT r.src, r.excluded, ro.outcome
             FROM (
                 SELECT 0 AS src, e.rowid AS ord, e.excluded, COALESCE(ar.resume_command, e.id) AS cmd_id
                 FROM chat_input_exclusions e
                 LEFT JOIN agent_requests ar ON ar.id = e.id
                 WHERE e.chat_id = ?1
                 UNION ALL
                 SELECT 1 AS src, ar.rowid AS ord, ar.excluded, COALESCE(ar.resume_command, ar.id) AS cmd_id
                 FROM agent_requests ar
                 WHERE ar.chat_id = ?1 AND ar.excluded <> '[]'
             ) r
             JOIN request_outcomes ro ON ro.id = r.cmd_id
             ORDER BY r.src, r.ord",
        )?;
        let rows = statement
            .query_map([chat_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut skips = Vec::new();
        for (src, excluded_json, outcome) in rows {
            let Ok(message_id) = serde_json::from_str::<String>(&outcome) else {
                continue;
            };
            let mut excluded: Vec<String> = serde_json::from_str(&excluded_json)?;
            if src == 1 {
                excluded.retain(|id| id.starts_with(MEMORY_SECTION));
                if excluded.is_empty() {
                    continue;
                }
            }
            skips.push(ChatInputSkips {
                message_id,
                excluded,
            });
        }
        Ok(skips)
    }

    /// The saved facts a Home Chat's input is given.
    pub(crate) fn home_memory_sections(
        &self,
        agent_id: &str,
        project_id: Option<&str>,
        harness: &str,
        text: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let mut sections =
            self.memory_sections(agent_id, project_id, harness, text, None, excluded)?;
        sections.retain(|section| !excluded.contains(&section.id));
        Ok(sections)
    }

    /// The inputs of a Chat that were addressed to an Agent, from either composer,
    /// oldest request first, then those a handover was accepted with. Removing an
    /// Agent keeps these.
    pub fn chat_agent_inputs(&self, chat_id: &str) -> Result<Vec<ChatAgentInput>, Error> {
        self.read(|workspace| {
            let mut statement = workspace.connection.prepare_cached(
                "SELECT r.agent_id, r.agent_name, ro.outcome
                 FROM (
                     SELECT 0 AS src, rowid AS ord, agent_id, agent_name,
                            COALESCE(resume_command, id) AS cmd_id
                     FROM agent_requests
                     WHERE chat_id = ?1
                     UNION ALL
                     SELECT 1 AS src, c.rowid AS ord, c.agent_id, c.agent_name,
                            COALESCE(ar.resume_command, c.id) AS cmd_id
                     FROM chat_agent_requests c
                     LEFT JOIN agent_requests ar ON ar.id = c.id
                     WHERE c.chat_id = ?1
                 ) r
                 JOIN request_outcomes ro ON ro.id = r.cmd_id
                 ORDER BY r.src, r.ord",
            )?;
            let mut rows = statement.query([chat_id])?;
            let mut seen = BTreeSet::new();
            let mut inputs = Vec::new();
            while let Some(row) = rows.next()? {
                let outcome: String = row.get(2)?;
                if let Ok(message_id) = serde_json::from_str::<String>(&outcome)
                    && seen.insert(message_id.clone())
                {
                    inputs.push(ChatAgentInput {
                        message_id,
                        agent_id: row.get(0)?,
                        agent_name: row.get(1)?,
                    });
                }
            }
            for input in crate::chats::handover::handed_inputs(&workspace.connection, chat_id)? {
                if seen.insert(input.message_id.clone()) {
                    inputs.push(input);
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
        let outcome = serde_json::to_string(message_id)?;
        let found: Option<(String, Recipient)> = self
            .connection
            .prepare_cached(
                "SELECT r.id, r.agent_id, r.agent_name
                 FROM chat_agent_requests r
                 LEFT JOIN agent_requests ar ON ar.id = r.id
                 JOIN request_outcomes ro ON ro.id = COALESCE(ar.resume_command, r.id)
                 WHERE r.chat_id = ?1 AND ro.outcome = ?2
                 ORDER BY r.rowid
                 LIMIT 1",
            )?
            .query_row(params![chat_id, outcome], |row| {
                Ok((
                    row.get(0)?,
                    Recipient {
                        agent_id: row.get(1)?,
                        agent_name: row.get(2)?,
                    },
                ))
            })
            .optional()?;
        match found {
            Some((request_id, recipient)) => self
                .guest_addressing(chat_id, message_id, recipient, Some(&request_id))
                .map(Some),
            None => Ok(None),
        }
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
        if !self.agent_answers_in(&chat, &agent.id, harness)? {
            return Ok(held(&other_app(&chat.harness, &agent.name, harness)));
        }
        let (participant, project) = self.guest_scope(chat_id, &agent, &[])?;
        let mut excluded = self.left_out(chat_id, message_id)?;
        excluded.extend(crate::chats::handover::not_passed_on(
            &self.connection,
            chat_id,
            Some(&agent.id),
        )?);
        // What a Harness can be given is about the one the Chat runs.
        let mut sections = self.guest_sections(
            &agent,
            project.as_deref(),
            &chat.harness,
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
            participant: Some(participant),
            sections,
            retire_session,
            model: SessionModel::Chat,
        }))
    }

    /// The session a guest answers in, and the Project whose facts belong there. A
    /// session is only resumed for the Project it was opened under. A discussion's
    /// Chat keeps one session per Agent, shared with requests from the discussion.
    pub(crate) fn guest_scope(
        &self,
        chat_id: &str,
        agent: &Agent,
        adding: &[ChatLink],
    ) -> Result<(String, Option<String>), Error> {
        if let Some((_, lead_chat)) = self.advice_chat(chat_id)? {
            return Ok((agent.id.clone(), self.advice_project(&lead_chat)?));
        }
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

pub(crate) fn other_app(chat: &str, agent: &str, harness: &str) -> String {
    format!("this Chat runs on {chat}, and {agent} runs with {harness}")
}
