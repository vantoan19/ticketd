//! Saved Agents: the personal identity a person gives a name, a mention handle and
//! instructions. An Agent is the same record, with the same ID, as the one an Automation
//! runs; its unattended limits stay with `automation_agents`.
//!
//! "Runs with" is the Chat app and model the person's own Chats start with. It is written
//! to the unattended settings too whenever they can hold it, so Automations follow. When
//! they cannot (the app has no unattended mode, or cannot enforce the command limit), the
//! Automation keeps what it ran and only the person's Chats use the new choice.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::change_history::RevisionCause;
use crate::format::{ChangeToken::Moves, Table, add_column_if_missing, named::Migration};
use crate::harnesses::{HARNESS_DESCRIPTORS, find_descriptor};
use crate::{AgentHarness, Error, Workspace, automations::AUTOMATION_NAME_LIMIT};

const HANDLE_LIMIT: usize = 32;
const AVATAR_LIMIT: usize = 8;
const DESCRIPTION_LIMIT: usize = 200;
const MARKDOWN_LIMIT: usize = 20_000;

/// Who an Agent may ask for advice. A column of its own, so a profile saved before it
/// keeps its place in the ledger.
pub(crate) const ADVISERS: Migration = Migration {
    id: "agent-advisers",
    requires: &["agent-profiles"],
    apply: |tx| {
        add_column_if_missing(
            tx,
            "automation_agents",
            "advisers",
            "TEXT NOT NULL DEFAULT '[]'",
        )
    },
    tables: &[Table::exported(
        "automation_agents",
        "id, name, harness, model, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes, any_command, trashed, created_at, handle, avatar, description, preferences, chat_harness, chat_model, advisers",
        Moves,
    )],
};

pub(crate) const PROFILES: Migration = Migration {
    id: "agent-profiles",
    requires: &[],
    apply: migrate,
    tables: &[Table::exported(
        "automation_agents",
        "id, name, harness, model, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes, any_command, trashed, created_at, handle, avatar, description, preferences, chat_harness, chat_model",
        Moves,
    )],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    // No handle is written here: a record stays as it synced until its profile is saved.
    for (column, definition) in [
        ("handle", "TEXT NOT NULL DEFAULT ''"),
        ("avatar", "TEXT NOT NULL DEFAULT ''"),
        ("description", "TEXT NOT NULL DEFAULT ''"),
        ("preferences", "TEXT NOT NULL DEFAULT ''"),
        ("chat_harness", "TEXT"),
        ("chat_model", "TEXT"),
    ] {
        add_column_if_missing(connection, "automation_agents", column, definition)?;
    }
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunsWith {
    pub harness: AgentHarness,
    /// `None` is the Chat app's own default model.
    pub model: Option<String>,
}

impl RunsWith {
    /// What "Runs with" becomes when a change names the app, the model or both; `None`
    /// when it names neither. Another Chat app has other models, so changing the app
    /// drops the model.
    pub fn changed(
        current: Option<&Self>,
        harness: Option<AgentHarness>,
        model: Option<String>,
    ) -> Option<Self> {
        if harness.is_none() && model.is_none() {
            return None;
        }
        let harness = harness
            .or_else(|| current.map(|current| current.harness.clone()))
            .unwrap_or_default();
        let kept = current
            .filter(|current| current.harness == harness)
            .and_then(|current| current.model.clone());
        Some(Self {
            model: model.or(kept),
            harness,
        })
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub handle: String,
    /// Another Agent has the same handle, as two desktops can do before they sync.
    pub handle_ambiguous: bool,
    /// A short mark such as an emoji; empty shows the initials.
    pub avatar: String,
    pub description: String,
    /// Markdown. Automations send it too.
    pub instructions: String,
    /// Markdown the person's own Chats carry; unattended runs never do.
    pub preferences: String,
    pub runs_with: RunsWith,
    /// The IDs of the Agents this one may ask for advice, one level deep.
    pub advisers: Vec<String>,
}

/// What to set on an Agent. An absent field is left as it is.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentChanges {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferences: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_with: Option<RunsWith>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub advisers: Option<Vec<String>>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentSaved {
    pub agent: Agent,
    /// The Automations that run this Agent and take shared changes on their next run.
    pub automations: Vec<String>,
    /// Why Automations still run the Chat app they had, when "Runs with" changed only
    /// for the person's Chats.
    pub unattended_kept: Option<String>,
}

/// The handle a name suggests.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for character in name.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() {
            slug.push(character);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.chars().count() == HANDLE_LIMIT {
            break;
        }
    }
    match slug.trim_end_matches('-') {
        "" => "agent".to_owned(),
        slug => slug.to_owned(),
    }
}

/// `base` cut to make room for a suffix from the ID, which stays the same on every
/// desktop. Longer suffixes are tried only when the shorter is taken too.
fn suffixed(base: &str, id: &str, taken: &BTreeSet<String>) -> String {
    let id: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
    let mut length = 4;
    loop {
        let suffix = &id[..length.min(id.len())];
        let room = HANDLE_LIMIT.saturating_sub(suffix.len() + 1);
        let stem: String = base.chars().take(room).collect();
        let handle = format!("{}-{suffix}", stem.trim_end_matches('-'));
        if !taken.contains(&handle) || length >= id.len() {
            return handle;
        }
        length += 4;
    }
}

/// Every live Agent's handle: the saved one, or for an Agent whose profile was never saved
/// the one derived from its name. Desktops with the same Agents derive the same handles,
/// and nothing is rewritten until the person saves a profile.
pub(crate) fn handles(connection: &Connection) -> Result<BTreeMap<String, String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, name, handle FROM automation_agents WHERE trashed = 0 ORDER BY id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut taken: BTreeSet<String> = rows
        .iter()
        .filter(|(.., handle)| !handle.is_empty())
        .map(|(.., handle)| handle.clone())
        .collect();
    let mut wanted = BTreeMap::<String, usize>::new();
    for (_, name, handle) in &rows {
        if handle.is_empty() {
            *wanted.entry(slug(name)).or_default() += 1;
        }
    }
    let mut handles = BTreeMap::new();
    for (id, name, handle) in rows {
        let handle = if handle.is_empty() {
            let base = slug(&name);
            let shared = wanted.get(&base).is_some_and(|count| *count > 1);
            let handle = if shared || taken.contains(&base) {
                suffixed(&base, &id, &taken)
            } else {
                base
            };
            taken.insert(handle.clone());
            handle
        } else {
            handle
        };
        handles.insert(id, handle);
    }
    Ok(handles)
}

/// Saves the Agent's derived handle, so that a later rename cannot move it.
fn give_handle(connection: &Connection, id: &str) -> Result<(), Error> {
    if let Some(handle) = handles(connection)?.get(id) {
        connection.execute(
            "UPDATE automation_agents SET handle = ?2 WHERE id = ?1 AND handle = ''",
            params![id, handle],
        )?;
    }
    Ok(())
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::InvalidAgent(reason.into())
}

fn bounded(value: &str, limit: usize, what: &str) -> Result<(), Error> {
    if value.chars().count() > limit {
        return Err(invalid(format!("{what} can be at most {limit} characters")));
    }
    Ok(())
}

fn valid_handle(handle: &str) -> Result<String, Error> {
    let handle = handle.trim().trim_start_matches('@').to_lowercase();
    let allowed = handle
        .chars()
        .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    if handle.is_empty()
        || handle.chars().count() > HANDLE_LIMIT
        || !allowed
        || handle.starts_with('-')
        || handle.ends_with('-')
    {
        return Err(invalid(format!(
            "a handle is 1 to {HANDLE_LIMIT} letters, digits, '-' or '_', and does not start or end with '-'"
        )));
    }
    Ok(handle)
}

pub(crate) fn exists(connection: &Connection, id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM automation_agents WHERE id = ?1 AND trashed = 0)",
        )?
        .query_row([id], |row| row.get(0))?)
}

/// Live Agents' `(id, name, resolved_handle)` in display order, without reading
/// large Markdown columns (`instructions`, `preferences`) or parsing `advisers`.
pub(crate) fn summaries(connection: &Connection) -> Result<Vec<(String, String, String)>, Error> {
    let handles = handles(connection)?;
    let mut statement = connection.prepare_cached(
        "SELECT id, name FROM automation_agents WHERE trashed = 0 ORDER BY name COLLATE NOCASE, id",
    )?;
    let mut rows = statement.query([])?;
    let mut items = Vec::with_capacity(handles.len());
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let handle = handles.get(&id).cloned().unwrap_or_default();
        items.push((id, row.get(1)?, handle));
    }
    Ok(items)
}

fn parse_agent_row(
    row: &rusqlite::Row<'_>,
    id: String,
    handle: String,
    handle_ambiguous: bool,
    handles: &BTreeMap<String, String>,
) -> Result<Agent, Error> {
    let unattended = RunsWith {
        harness: harness(row.get(6)?)?,
        model: row.get(7)?,
    };
    let runs_with = match row.get::<_, Option<String>>(8)? {
        Some(chosen) => RunsWith {
            harness: harness(chosen)?,
            model: row.get(9)?,
        },
        None => unattended,
    };
    Ok(Agent {
        handle_ambiguous,
        handle,
        name: row.get(1)?,
        avatar: row.get(2)?,
        description: row.get(3)?,
        instructions: row.get(4)?,
        preferences: row.get(5)?,
        runs_with,
        // Kept as saved, so an Agent that has not synced yet is not dropped.
        advisers: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(10)?)?
            .into_iter()
            .filter(|adviser| handles.contains_key(adviser))
            .collect(),
        id,
    })
}

pub(crate) fn read_agents(connection: &Connection) -> Result<Vec<Agent>, Error> {
    let handles = handles(connection)?;
    let mut uses = BTreeMap::<&str, usize>::new();
    for handle in handles.values() {
        *uses.entry(handle).or_default() += 1;
    }
    let mut statement = connection.prepare_cached(
        "SELECT id, name, avatar, description, instructions, preferences,
                harness, model, chat_harness, chat_model, advisers
         FROM automation_agents WHERE trashed = 0 ORDER BY name COLLATE NOCASE, id",
    )?;
    let mut rows = statement.query([])?;
    let mut agents = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let handle = handles.get(&id).cloned().unwrap_or_default();
        let handle_ambiguous = uses.get(handle.as_str()).is_some_and(|count| *count > 1);
        agents.push(parse_agent_row(
            row,
            id,
            handle,
            handle_ambiguous,
            &handles,
        )?);
    }
    Ok(agents)
}

fn harness(key: String) -> Result<AgentHarness, Error> {
    key.try_into()
        .map_err(|error: crate::harnesses::InvalidHarnessKey| invalid(error.to_string()))
}

fn read_agent_with_handles(
    connection: &Connection,
    id: &str,
    handles: &BTreeMap<String, String>,
) -> Result<Agent, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, name, avatar, description, instructions, preferences,
                harness, model, chat_harness, chat_model, advisers
         FROM automation_agents WHERE id = ?1 AND trashed = 0",
    )?;
    let mut rows = statement.query([id])?;
    let Some(row) = rows.next()? else {
        return Err(Error::AutomationAgentNotFound(id.to_owned()));
    };
    let id: String = row.get(0)?;
    let handle = handles.get(&id).cloned().unwrap_or_default();
    let handle_ambiguous = handles
        .values()
        .filter(|candidate| candidate.as_str() == handle.as_str())
        .count()
        > 1;
    parse_agent_row(row, id, handle, handle_ambiguous, handles)
}

pub(crate) fn read_agent(connection: &Connection, id: &str) -> Result<Agent, Error> {
    if !exists(connection, id)? {
        return Err(Error::AutomationAgentNotFound(id.to_owned()));
    }
    let handles = handles(connection)?;
    read_agent_with_handles(connection, id, &handles)
}

/// Writes the fields `changes` carries over the saved Agent `id`.
fn apply(connection: &Connection, id: &str, changes: AgentChanges) -> Result<AgentSaved, Error> {
    let current = read_agent(connection, id)?;
    give_handle(connection, id)?;
    let automations = crate::automations::using_agent(connection, id)?;
    let text = |column: &str, value: &str| {
        connection.execute(
            &format!("UPDATE automation_agents SET {column} = ?2 WHERE id = ?1"),
            params![id, value],
        )
    };
    if let Some(name) = changes.name {
        let name = name.trim();
        if name.is_empty() {
            return Err(invalid("an Agent needs a name"));
        }
        bounded(name, AUTOMATION_NAME_LIMIT, "a name")?;
        text("name", name)?;
    }
    if let Some(handle) = changes.handle {
        let handle = valid_handle(&handle)?;
        if handles(connection)?
            .iter()
            .any(|(other, taken)| other != id && *taken == handle)
        {
            return Err(invalid(format!("another Agent already uses @{handle}")));
        }
        text("handle", &handle)?;
    }
    if let Some(avatar) = changes.avatar {
        let avatar = avatar.trim();
        bounded(avatar, AVATAR_LIMIT, "an avatar")?;
        text("avatar", avatar)?;
    }
    if let Some(description) = changes.description {
        let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
        bounded(&description, DESCRIPTION_LIMIT, "a description")?;
        text("description", &description)?;
    }
    if let Some(instructions) = changes.instructions {
        bounded(&instructions, MARKDOWN_LIMIT, "instructions")?;
        text("instructions", &instructions)?;
    }
    if let Some(preferences) = changes.preferences {
        bounded(&preferences, MARKDOWN_LIMIT, "preferences")?;
        text("preferences", &preferences)?;
    }
    if let Some(advisers) = changes.advisers {
        let live = handles(connection)?;
        let mut chosen = Vec::new();
        for adviser in advisers {
            if adviser == id {
                return Err(invalid("an Agent cannot be its own adviser"));
            }
            if !live.contains_key(&adviser) {
                return Err(invalid("an adviser must be a saved Agent"));
            }
            if !chosen.contains(&adviser) {
                chosen.push(adviser);
            }
        }
        text("advisers", &serde_json::to_string(&chosen)?)?;
    }
    let mut unattended_kept = None;
    if let Some(runs_with) = changes.runs_with
        && runs_with != current.runs_with
    {
        unattended_kept = set_runs_with(connection, id, runs_with)?;
    }
    Ok(AgentSaved {
        agent: read_agent(connection, id)?,
        automations,
        unattended_kept,
    })
}

fn set_runs_with(
    connection: &Connection,
    id: &str,
    runs_with: RunsWith,
) -> Result<Option<String>, Error> {
    let key = runs_with.harness.as_str().to_owned();
    if find_descriptor(HARNESS_DESCRIPTORS, &key).is_none() {
        return Err(invalid(format!("unknown Chat app '{key}'")));
    }
    let model = runs_with
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty());
    let mut unattended = crate::automation_agents::read_one(connection, id)?.settings;
    unattended.harness = runs_with.harness.clone();
    unattended.model = model.map(str::to_owned);
    match crate::automation_agents::validated(unattended, HARNESS_DESCRIPTORS) {
        Ok(_) => {
            connection.execute(
                "UPDATE automation_agents SET harness = ?2, model = ?3, chat_harness = NULL, chat_model = NULL WHERE id = ?1",
                params![id, key, model],
            )?;
            Ok(None)
        }
        Err(Error::InvalidAutomationAgent(reason)) => {
            connection.execute(
                "UPDATE automation_agents SET chat_harness = ?2, chat_model = ?3 WHERE id = ?1",
                params![id, key, model],
            )?;
            Ok(Some(reason))
        }
        Err(error) => Err(error),
    }
}

/// A profile says what an Agent is told, unattended Automations included, so only the
/// person changes one. The Harness of a Chat or an Automation run proposes the change
/// instead ([`Workspace::propose_change`]). Like [`crate::owner_memory_access`], a guard
/// for well-behaved Harnesses.
pub fn owner_profile_access(
    chat_id: Option<&str>,
    automation_run_id: Option<&str>,
) -> Result<(), Error> {
    if chat_id.is_some() || automation_run_id.is_some() {
        return Err(Error::ProfileNeedsApproval);
    }
    Ok(())
}

impl Workspace {
    /// The saved Agents, by name.
    pub fn agents(&self) -> Result<Vec<Agent>, Error> {
        crate::read_scope::run(&self.connection, read_agents)
    }

    pub fn agent(&self, id: &str) -> Result<Agent, Error> {
        crate::read_scope::run(&self.connection, |connection| read_agent(connection, id))
    }

    /// The Agent with this ID, or with this handle (with or without its `@`).
    pub fn find_agent(&self, reference: &str) -> Result<Agent, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let handles = handles(connection)?;
            if handles.contains_key(reference) {
                return read_agent_with_handles(connection, reference, &handles);
            }
            let handle = reference.trim_start_matches('@').to_lowercase();
            let mut matches = handles
                .iter()
                .filter(|(_, candidate)| candidate.as_str() == handle.as_str());
            let (id, _) = matches
                .next()
                .ok_or_else(|| Error::AutomationAgentNotFound(reference.to_owned()))?;
            if matches.next().is_some() {
                return Err(invalid(format!(
                    "more than one Agent uses @{handle}. Use an Agent ID, or give one of them another handle."
                )));
            }
            read_agent_with_handles(connection, id, &handles)
        })
    }

    /// A new Agent. It gets the default unattended limits, which allow reading only.
    pub fn create_agent(&mut self, changes: AgentChanges) -> Result<AgentSaved, Error> {
        if changes
            .name
            .as_deref()
            .is_none_or(|name| name.trim().is_empty())
        {
            return Err(invalid("an Agent needs a name"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let defaults = crate::AutomationAgentSettings::default();
        crate::write_scope::run(&self.connection, |tx| {
            crate::automation_agents::insert(tx, &id, &defaults)?;
            // Left empty by the insert, so it is taken from the name being set.
            let mut changes = changes;
            if changes.handle.is_none() {
                let others: BTreeSet<String> = handles(tx)?
                    .into_iter()
                    .filter(|(other, _)| *other != id)
                    .map(|(_, handle)| handle)
                    .collect();
                let base = slug(changes.name.as_deref().unwrap_or_default());
                changes.handle = Some(if others.contains(&base) {
                    suffixed(&base, &id, &others)
                } else {
                    base
                });
            }
            apply(tx, &id, changes)
        })
    }

    pub fn update_agent(&mut self, id: &str, changes: AgentChanges) -> Result<AgentSaved, Error> {
        self.update_agent_because(id, changes, RevisionCause::Edit)
    }

    pub(crate) fn update_agent_because(
        &mut self,
        id: &str,
        changes: AgentChanges,
        cause: RevisionCause,
    ) -> Result<AgentSaved, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            crate::change_history::keeping_profile(tx, id, cause, || apply(tx, id, changes))
        })
    }
}
