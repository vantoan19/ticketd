//! The one link between saved Agents and Chats: which Chats on this computer are an
//! Agent's Home or one it takes part in, and what a Turn in a Home carries about it.
//!
//! It is device-local. A Chat in no Home reads no profile here, so ordinary Chats work
//! with no saved Agents and with the profiles unreadable.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use crate::chats::addressing::ParticipantKey;
use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Error, Workspace};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "agent-home-chats",
        requires: &[],
        apply: migrate,
        tables: &[Table::omitted(
            "agent_home_chats",
            "which of this device's Chats are an Agent's Home",
            Moves,
        )],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    // The newest position is the Agent's Home; the others are the Homes before it.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_home_chats (position INTEGER PRIMARY KEY, chat_id TEXT NOT NULL UNIQUE, agent_id TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS agent_home_chats_agent ON agent_home_chats(agent_id);",
    )?;
    Ok(())
}

/// Every saved Agent looks records up as it needs them; none has knowledge to set up.
const WORKSPACE_LOOKUP: &str = "Earlier work may already answer this. Look it up as needed \
     with `ticketd search`, `ticketd document search` and `ticketd attachment search`; a \
     Document need not be linked to be relevant. File search matches names and details, not \
     contents: say when you found a File you could not read.";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentHome {
    /// `None` until the first message to the Agent starts one.
    pub chat_id: Option<String>,
    /// The Chat app the Home keeps. A Chat never changes it.
    pub chat_harness: Option<String>,
    /// Home Chats this one replaced, newest first. Their transcripts stay readable.
    pub earlier_chat_ids: Vec<String>,
}

/// The Chats a saved Agent takes part in on this computer: its Homes and the Chats it
/// was addressed in. A Chat with several participants is listed once for each.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentChats {
    pub agent_id: String,
    pub name: String,
    /// The Chat app the Agent runs with, such as `codex`.
    pub harness: String,
    pub chat_ids: Vec<String>,
    /// Those that were handed over and are this Agent's now, whoever else took part.
    pub responsible_for: Vec<String>,
}

fn read_home(connection: &Connection, agent_id: &str) -> Result<AgentHome, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT h.chat_id, c.harness FROM agent_home_chats h JOIN chats c ON c.id = h.chat_id
         WHERE h.agent_id = ?1 AND c.trashed = 0 ORDER BY h.position DESC",
    )?;
    let mut chats = statement
        .query_map([agent_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter();
    let (chat_id, chat_harness) = chats.next().unzip();
    Ok(AgentHome {
        chat_id,
        chat_harness,
        earlier_chat_ids: chats.map(|(id, _)| id).collect(),
    })
}

pub(crate) fn home_agent_of(
    connection: &Connection,
    chat_id: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT agent_id FROM agent_home_chats WHERE chat_id = ?1")?
        .query_row([chat_id], |row| row.get(0))
        .optional()?)
}

impl Workspace {
    pub fn agent_home(&self, agent_id: &str) -> Result<AgentHome, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            read_home(connection, agent_id)
        })
    }

    /// Saved Agents that have a Chat here, by name.
    pub fn agent_chats(&self) -> Result<Vec<AgentChats>, Error> {
        self.read(|workspace| {
            let mut by_agent: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut statement = workspace.connection.prepare_cached(
                "SELECT agent_id, chat_id FROM agent_home_chats
                 UNION ALL SELECT participant, chat_id FROM chat_session_participants
                 UNION ALL SELECT participant, chat_id FROM chat_participants
                 UNION ALL SELECT agent_id, chat_id FROM agent_requests
                 UNION ALL SELECT agent_id, chat_id FROM chat_agent_requests
                 UNION ALL SELECT agent_id, chat_id FROM workflow_chat_work
                 WHERE agent_id IS NOT NULL
                 UNION ALL SELECT agent_id, chat_id FROM plan_report_runs
                 WHERE chat_id IS NOT NULL",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                // A guest's session is kept per Project, as `<agent>/project:<id>`.
                let participant = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                let agent_id = ParticipantKey::parse(participant).agent_id;
                let chat_id: String = row.get(1)?;
                if let Some(chats) = by_agent.get_mut(agent_id) {
                    chats.insert(chat_id);
                } else {
                    by_agent
                        .entry(agent_id.to_owned())
                        .or_default()
                        .insert(chat_id);
                }
            }
            drop(rows);
            drop(statement);
            let mut responsible: HashMap<String, Vec<String>> = HashMap::new();
            for (agent_id, chat_id) in crate::chats::handover::handed_over(&workspace.connection)? {
                responsible.entry(agent_id).or_default().push(chat_id);
            }
            // Participants are opaque IDs to Chat; only saved Agents are listed.
            let mut agents_stmt = workspace.connection.prepare_cached(
                "SELECT id, name, COALESCE(chat_harness, harness)
                 FROM automation_agents
                 WHERE trashed = 0
                 ORDER BY name COLLATE NOCASE, id",
            )?;
            let mut agent_rows = agents_stmt.query([])?;
            let mut chats = Vec::new();
            while let Some(row) = agent_rows.next()? {
                let id: String = row.get(0)?;
                let Some(chat_ids) = by_agent.remove(&id) else {
                    continue;
                };
                let harness: crate::AgentHarness = row.get::<_, String>(2)?.try_into().map_err(
                    |error: crate::harnesses::InvalidHarnessKey| {
                        Error::InvalidAgent(error.to_string())
                    },
                )?;
                chats.push(AgentChats {
                    responsible_for: responsible.remove(&id).unwrap_or_default(),
                    agent_id: id,
                    name: row.get(1)?,
                    harness: harness.as_str().to_owned(),
                    chat_ids: chat_ids.into_iter().collect(),
                });
            }
            Ok(chats)
        })
    }

    /// Refuses a new Home Chat that would not follow the one the person was looking at.
    /// `replaces` is that Home, or `None` when they saw none.
    pub fn check_agent_home_start(
        &self,
        agent_id: &str,
        replaces: Option<&str>,
    ) -> Result<(), Error> {
        crate::read_scope::run(&self.connection, |connection| {
            if !crate::agents::exists(connection, agent_id)? {
                return Err(Error::AutomationAgentNotFound(agent_id.to_owned()));
            }
            if read_home(connection, agent_id)?.chat_id.as_deref() != replaces {
                return Err(Error::AgentHomeChanged);
            }
            Ok(())
        })
    }

    /// Makes `chat_id` the Agent's Home. Repeating it changes nothing.
    pub fn set_agent_home(
        &mut self,
        agent_id: &str,
        chat_id: &str,
        replaces: Option<&str>,
    ) -> Result<(), Error> {
        crate::write_scope::run(&self.connection, |tx| {
            let bound = home_agent_of(tx, chat_id)?;
            if let Some(owner) = bound {
                return if owner == agent_id {
                    Ok(())
                } else {
                    Err(Error::AgentHomeChanged)
                };
            }
            if !crate::agents::exists(tx, agent_id)? {
                return Err(Error::AutomationAgentNotFound(agent_id.to_owned()));
            }
            if read_home(tx, agent_id)?.chat_id.as_deref() != replaces {
                return Err(Error::AgentHomeChanged);
            }
            tx.execute(
                "INSERT INTO agent_home_chats (chat_id, agent_id) VALUES (?1, ?2)",
                params![chat_id, agent_id],
            )?;
            Ok(())
        })
    }

    /// The Agent this Chat is, or was, a Home of.
    pub fn home_chat_agent(&self, chat_id: &str) -> Result<Option<String>, Error> {
        home_agent_of(&self.connection, chat_id)
    }

    /// What a new Turn in this Chat carries about its saved Agent: `None` for a Chat
    /// that is no Agent's Home. The person's own words are sent after it, unchanged.
    /// It is read for each Turn, so an edit applies from the next one.
    pub fn agent_turn_context(&self, chat_id: &str) -> Result<Option<String>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let Some(agent_id) = home_agent_of(connection, chat_id)? else {
                return Ok(None);
            };
            // Whoever a handover gave the Chat to gets none of these.
            if crate::chats::handover::accepted_owner(connection, chat_id)?
                .and_then(|owner| owner.agent_id)
                .is_some_and(|owner| owner != agent_id)
            {
                return Ok(None);
            }
            let agent = crate::agents::read_agent(connection, &agent_id)?;
            // Writing to a String cannot fail.
            let mut text = format!(
                "You are answering as the person's saved Agent {} (@{}). \
                 These are its current, editable defaults. The person's request comes first, \
                 then current topic instructions and the Chat's agent guide.",
                agent.name, agent.handle
            );
            for (label, value) in [
                ("Description", &agent.description),
                ("Agent instructions", &agent.instructions),
                ("Saved preferences", &agent.preferences),
            ] {
                if !value.trim().is_empty() {
                    let _ = write!(text, "\n\n{label}:\n{}", value.trim());
                }
            }
            if let Some(guide) = self.adviser_guide(&agent)? {
                let _ = write!(text, "\n\n{guide}");
            }
            text.push_str(
                "\n\nWhen the person asks you to remember something, or states a lasting preference, \
                 offer it with `ticketd memory suggest --all-projects --text \"...\"`, or with \
                 `--project <id>` in place of `--all-projects`. It is saved only if they accept it, \
                 so do not say it is remembered.",
            );
            text.push_str(
                "\n\nTo suggest a change to these defaults or to an Automation, run \
                 `ticketd proposal add --help`. The person decides whether it applies.",
            );
            text.push_str("\n\nEnd of Agent defaults.\n\n");
            text.push_str(WORKSPACE_LOOKUP);
            Ok(Some(text))
        })
    }
}
