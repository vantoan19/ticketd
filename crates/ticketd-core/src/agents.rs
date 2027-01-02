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
pub(crate) const AVATAR_LIMIT: usize = 8;
pub(crate) const DESCRIPTION_LIMIT: usize = 200;
pub(crate) const MARKDOWN_LIMIT: usize = 20_000;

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

impl Agent {
    /// The profile's model on this Harness. A model name means nothing to another one,
    /// which then gets its own default.
    pub fn model_on(&self, harness: &str) -> Option<String> {
        self.runs_with
            .model
            .clone()
            .filter(|_| self.runs_with.harness.as_str() == harness)
    }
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

/// Lightweight Agent summary for Chat composers without reading Markdown bodies or advisers.
pub(crate) struct AgentChoiceSummary {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) handle: String,
    pub(crate) harness: AgentHarness,
}

/// Live Agents' `(id, name, resolved_handle, runs_with_harness)` in display order,
/// without reading large Markdown columns (`instructions`, `preferences`) or parsing `advisers`.
pub(crate) fn chat_choices(connection: &Connection) -> Result<Vec<AgentChoiceSummary>, Error> {
    let rows = {
        let mut statement = connection.prepare_cached(
            "SELECT id, name, handle, COALESCE(chat_harness, harness)
             FROM automation_agents
             WHERE trashed = 0
             ORDER BY name COLLATE NOCASE, id",
        )?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let derived = if rows.iter().any(|(_, _, handle, _)| handle.is_empty()) {
        Some(handles(connection)?)
    } else {
        None
    };
    let mut items = Vec::with_capacity(rows.len());
    for (id, name, handle, harness_key) in rows {
        let handle = if handle.is_empty() {
            derived
                .as_ref()
                .and_then(|map| map.get(&id))
                .cloned()
                .unwrap_or_default()
        } else {
            handle
        };
        items.push(AgentChoiceSummary {
            id,
            name,
            handle,
            harness: parse_harness(harness_key)?,
        });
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
        harness: parse_harness(row.get(6)?)?,
        model: row.get(7)?,
    };
    let runs_with = match row.get::<_, Option<String>>(8)? {
        Some(chosen) => RunsWith {
            harness: parse_harness(chosen)?,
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

pub(crate) fn parse_harness(key: String) -> Result<AgentHarness, Error> {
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
    let mut statement = connection.prepare_cached(
        "SELECT a.id, a.name, a.avatar, a.description, a.instructions, a.preferences,
                a.harness, a.model, a.chat_harness, a.chat_model, a.advisers, a.handle,
                CASE WHEN a.handle <> '' THEN
                    EXISTS(SELECT 1 FROM automation_agents o
                           WHERE o.trashed = 0 AND o.handle = a.handle AND o.id <> a.id)
                ELSE 0 END
         FROM automation_agents a
         WHERE a.id = ?1 AND a.trashed = 0",
    )?;
    let mut rows = statement.query([id])?;
    let Some(row) = rows.next()? else {
        return Err(Error::AutomationAgentNotFound(id.to_owned()));
    };
    let id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let avatar: String = row.get(2)?;
    let description: String = row.get(3)?;
    let instructions: String = row.get(4)?;
    let preferences: String = row.get(5)?;
    let unattended = RunsWith {
        harness: parse_harness(row.get(6)?)?,
        model: row.get(7)?,
    };
    let runs_with = match row.get::<_, Option<String>>(8)? {
        Some(chosen) => RunsWith {
            harness: parse_harness(chosen)?,
            model: row.get(9)?,
        },
        None => unattended,
    };
    let advisers_json: String = row.get(10)?;
    let saved_handle: String = row.get(11)?;
    let saved_ambiguous: bool = row.get(12)?;
    drop(rows);
    drop(statement);

    let (handle, handle_ambiguous, advisers) = if saved_handle.is_empty() {
        let all_handles = handles(connection)?;
        let handle = all_handles.get(&id).cloned().unwrap_or_default();
        let handle_ambiguous = all_handles
            .values()
            .filter(|candidate| candidate.as_str() == handle.as_str())
            .count()
            > 1;
        let advisers = if advisers_json == "[]" {
            Vec::new()
        } else {
            serde_json::from_str::<Vec<String>>(&advisers_json)?
                .into_iter()
                .filter(|adviser| all_handles.contains_key(adviser))
                .collect()
        };
        (handle, handle_ambiguous, advisers)
    } else {
        let advisers = if advisers_json == "[]" {
            Vec::new()
        } else {
            let raw: Vec<String> = serde_json::from_str(&advisers_json)?;
            if raw.is_empty() {
                Vec::new()
            } else {
                let live: BTreeSet<String> = connection
                    .prepare_cached(
                        "SELECT id FROM automation_agents
                         WHERE trashed = 0 AND id IN (SELECT value FROM json_each(?1))",
                    )?
                    .query_map([&advisers_json], |row| row.get(0))?
                    .collect::<Result<_, _>>()?;
                raw.into_iter()
                    .filter(|adviser| live.contains(adviser))
                    .collect()
            }
        };
        (saved_handle, saved_ambiguous, advisers)
    };
    Ok(Agent {
        id,
        name,
        handle,
        handle_ambiguous,
        avatar,
        description,
        instructions,
        preferences,
        runs_with,
        advisers,
    })
}

/// Writes the fields `changes` carries over the saved Agent `id`.
fn apply(connection: &Connection, id: &str, changes: AgentChanges) -> Result<AgentSaved, Error> {
    let current = read_agent(connection, id)?;
    apply_to(connection, current, changes)
}

/// Writes the fields `changes` carries over the already-loaded saved Agent `current`.
fn apply_to(
    connection: &Connection,
    current: Agent,
    changes: AgentChanges,
) -> Result<AgentSaved, Error> {
    let id = current.id.as_str();
    let name = match changes.name {
        Some(name) => {
            let name = name.trim();
            if name.is_empty() {
                return Err(invalid("an Agent needs a name"));
            }
            bounded(name, AUTOMATION_NAME_LIMIT, "a name")?;
            Some(name.to_owned())
        }
        None => None,
    };
    let mut live_handles: Option<BTreeMap<String, String>> = None;
    let handle = match changes.handle {
        Some(handle) => {
            let handle = valid_handle(&handle)?;
            let taken = live_handles.insert(handles(connection)?);
            if taken
                .iter()
                .any(|(other, used)| other != id && *used == handle)
            {
                return Err(invalid(format!("another Agent already uses @{handle}")));
            }
            Some(handle)
        }
        None => None,
    };
    let avatar = match changes.avatar {
        Some(avatar) => {
            let avatar = avatar.trim();
            bounded(avatar, AVATAR_LIMIT, "an avatar")?;
            Some(avatar.to_owned())
        }
        None => None,
    };
    let description = match changes.description {
        Some(description) => {
            let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
            bounded(&description, DESCRIPTION_LIMIT, "a description")?;
            Some(description)
        }
        None => None,
    };
    let instructions = match changes.instructions {
        Some(instructions) => {
            bounded(&instructions, MARKDOWN_LIMIT, "instructions")?;
            Some(instructions)
        }
        None => None,
    };
    let preferences = match changes.preferences {
        Some(preferences) => {
            bounded(&preferences, MARKDOWN_LIMIT, "preferences")?;
            Some(preferences)
        }
        None => None,
    };
    let advisers = match changes.advisers {
        Some(advisers) => {
            let live = match &live_handles {
                Some(map) => map,
                None => live_handles.insert(handles(connection)?),
            };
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
            Some(serde_json::to_string(&chosen)?)
        }
        None => None,
    };
    let has_field_update = name.is_some()
        || handle.is_some()
        || avatar.is_some()
        || description.is_some()
        || instructions.is_some()
        || preferences.is_some()
        || advisers.is_some();
    if has_field_update {
        connection
            .prepare_cached(
                "UPDATE automation_agents
                 SET name = COALESCE(?2, name),
                     handle = COALESCE(?3, NULLIF(handle, ''), ?9),
                     avatar = COALESCE(?4, avatar),
                     description = COALESCE(?5, description),
                     instructions = COALESCE(?6, instructions),
                     preferences = COALESCE(?7, preferences),
                     advisers = COALESCE(?8, advisers)
                 WHERE id = ?1",
            )?
            .execute(params![
                id,
                name,
                handle,
                avatar,
                description,
                instructions,
                preferences,
                advisers,
                current.handle,
            ])?;
    } else {
        connection
            .prepare_cached(
                "UPDATE automation_agents SET handle = ?2 WHERE id = ?1 AND handle = ''",
            )?
            .execute(params![id, current.handle])?;
    }
    let mut unattended_kept = None;
    if let Some(runs_with) = changes.runs_with
        && runs_with != current.runs_with
    {
        unattended_kept = set_runs_with(connection, id, runs_with)?;
    }
    let automations = crate::automations::using_agent(connection, id)?;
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

/// A restore replaces the whole Workspace, who works at each step included, so an
/// Agent does not run one.
pub fn restore_access(chat_id: Option<&str>, automation_run_id: Option<&str>) -> Result<(), Error> {
    if chat_id.is_some() || automation_run_id.is_some() {
        return Err(Error::AutomationRun(
            "an Agent can't restore a backup. Ask the person to restore it".into(),
        ));
    }
    Ok(())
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
        self.create_agent_as(&uuid::Uuid::new_v4().to_string(), changes)
    }

    /// As [`Workspace::create_agent`], with an ID chosen beforehand, so that what is
    /// planned can already name the Agent.
    pub(crate) fn create_agent_as(
        &mut self,
        id: &str,
        changes: AgentChanges,
    ) -> Result<AgentSaved, Error> {
        if changes
            .name
            .as_deref()
            .is_none_or(|name| name.trim().is_empty())
        {
            return Err(invalid("an Agent needs a name"));
        }
        let defaults = crate::AutomationAgentSettings::default();
        crate::write_scope::run(&self.connection, |tx| {
            crate::automation_agents::insert(tx, id, &defaults)?;
            // Left empty by the insert, so it is taken from the name being set.
            let mut changes = changes;
            if changes.handle.is_none() {
                let others: BTreeSet<String> = handles(tx)?
                    .into_iter()
                    .filter(|(other, _)| other != id)
                    .map(|(_, handle)| handle)
                    .collect();
                let base = slug(changes.name.as_deref().unwrap_or_default());
                changes.handle = Some(if others.contains(&base) {
                    suffixed(&base, id, &others)
                } else {
                    base
                });
            }
            apply(tx, id, changes)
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
            crate::change_history::keeping_profile_with(
                tx,
                id,
                cause,
                |current| apply_to(tx, current, changes),
                |saved| &saved.agent,
            )
        })
    }
}
