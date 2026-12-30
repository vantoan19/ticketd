//! What an Agent or an Automation was set to before it changed, so the person can go
//! back. Restoring saves over the same record, so its ID and every reference stay.
//!
//! The history is device-local. A restore is an ordinary change, and syncs as one.
//!
//! An Agent's profile is remembered at each change. An Automation is remembered when
//! an accepted proposal or a restore changes it; the person's own editing is not.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use uuid::Uuid;

use crate::{Agent, AgentChanges, Error, ProposedChange, Workspace};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionCause {
    /// The person saved the profile.
    Edit,
    /// The person typed in the Automation's agent panel, which saves as it goes.
    AutomationEditor,
    Proposal,
    Restore,
}

impl RevisionCause {
    fn as_str(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::AutomationEditor => "automation_editor",
            Self::Proposal => "proposal",
            Self::Restore => "restore",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "automation_editor" => Self::AutomationEditor,
            "proposal" => Self::Proposal,
            "restore" => Self::Restore,
            _ => Self::Edit,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Revision {
    pub id: String,
    /// What it was, as the change that would set it again.
    pub configuration: ProposedChange,
    /// What replaced it, and when.
    pub cause: RevisionCause,
    pub replaced_at: String,
}

/// An Agent's whole profile, as changes that set every field.
pub(crate) fn profile(agent: &Agent) -> AgentChanges {
    AgentChanges {
        name: Some(agent.name.clone()),
        handle: Some(agent.handle.clone()),
        avatar: Some(agent.avatar.clone()),
        description: Some(agent.description.clone()),
        instructions: Some(agent.instructions.clone()),
        preferences: Some(agent.preferences.clone()),
        runs_with: Some(agent.runs_with.clone()),
        advisers: Some(agent.advisers.clone()),
    }
}

pub(crate) fn remember(
    connection: &Connection,
    target_id: &str,
    before: &ProposedChange,
    cause: RevisionCause,
) -> Result<(), Error> {
    // The panel saves at every keystroke: one typing session is one change.
    if cause == RevisionCause::AutomationEditor {
        let typing: bool = connection.query_row(
            "SELECT COALESCE((SELECT cause = 'automation_editor' AND replaced_at > strftime('%Y-%m-%dT%H:%M:%fZ','now','-10 minutes') FROM configuration_revisions WHERE target_id = ?1 ORDER BY rowid DESC LIMIT 1), 0)",
            [target_id],
            |row| row.get(0),
        )?;
        if typing {
            return Ok(());
        }
    }
    let configuration =
        serde_json::to_string(before).map_err(|error| Error::InvalidProposal(error.to_string()))?;
    connection.execute(
        "INSERT INTO configuration_revisions (id, target_id, configuration, cause) VALUES (?1, ?2, ?3, ?4)",
        params![Uuid::new_v4().to_string(), target_id, configuration, cause.as_str()],
    )?;
    Ok(())
}

/// Runs `change` on a saved Agent and remembers the profile it replaced, if it did.
pub(crate) fn keeping_profile<T>(
    connection: &Connection,
    agent_id: &str,
    cause: RevisionCause,
    change: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    let before = profile(&crate::agents::read_agent(connection, agent_id)?);
    let result = change()?;
    let after = crate::agents::read_agent(connection, agent_id)?;
    record_if_changed(connection, agent_id, before, &after, cause)?;
    Ok(result)
}

/// Like [`keeping_profile`], passing the already-read Agent into `change` and borrowing the
/// updated Agent from its result to avoid redundant `read_agent` queries.
pub(crate) fn keeping_profile_with<T>(
    connection: &Connection,
    agent_id: &str,
    cause: RevisionCause,
    change: impl FnOnce(Agent) -> Result<T, Error>,
    after: impl FnOnce(&T) -> &Agent,
) -> Result<T, Error> {
    let current = crate::agents::read_agent(connection, agent_id)?;
    let before = profile(&current);
    let result = change(current)?;
    record_if_changed(connection, agent_id, before, after(&result), cause)?;
    Ok(result)
}

fn record_if_changed(
    connection: &Connection,
    agent_id: &str,
    before: AgentChanges,
    after: &Agent,
    cause: RevisionCause,
) -> Result<(), Error> {
    if profile(after) != before {
        let before = ProposedChange::Agent {
            agent_id: Some(agent_id.to_owned()),
            changes: before,
        };
        remember(connection, agent_id, &before, cause)?;
    }
    Ok(())
}

const COLUMNS: &str = "id, configuration, cause, replaced_at";

fn read_row(row: &Row<'_>) -> rusqlite::Result<(String, String, String, String)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

fn decode(
    (id, configuration, cause, replaced_at): (String, String, String, String),
) -> Result<Revision, Error> {
    Ok(Revision {
        id,
        configuration: serde_json::from_str(&configuration)
            .map_err(|error| Error::InvalidProposal(error.to_string()))?,
        cause: RevisionCause::parse(&cause),
        replaced_at,
    })
}

pub(crate) fn read_revision(connection: &Connection, id: &str) -> Result<Revision, Error> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM configuration_revisions WHERE id = ?1"),
            [id],
            read_row,
        )
        .optional()?
        .ok_or_else(|| Error::RevisionNotFound(id.to_owned()))
        .and_then(decode)
}

impl Workspace {
    /// The earlier configurations of the Agent or Automation `target_id`, newest first.
    pub fn revisions(&self, target_id: &str) -> Result<Vec<Revision>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare(&format!(
                "SELECT {COLUMNS} FROM configuration_revisions WHERE target_id = ?1 ORDER BY rowid DESC"
            ))?;
            let rows = statement
                .query_map([target_id], read_row)?
                .collect::<Result<Vec<_>, _>>()?;
            rows.into_iter().map(decode).collect()
        })
    }
}
