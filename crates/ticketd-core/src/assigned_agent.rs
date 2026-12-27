//! The Agent assigned to a ticket. Assigning saves the choice and starts nothing:
//! no workspace event, Automation, Chat or review request reacts to it.
//!
//! `tickets.assigned_agent_id` has no foreign key, because a ticket can arrive
//! before its Agent (ADR 0072).

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Storage, Table};
use crate::hydrate::Ids;
use crate::write_scope::WriteScope;
use crate::{Error, TicketPatch, Workspace, agents, automations, history};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "agents.assigned-agent",
        requires: &["statuses.project-statuses"],
        apply: migrate,
        tables: &[Table::exported(
            "tickets",
            "number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at, project_status_id, assigned_agent_id",
            Moves,
        )
        .legacy_export_order(29)],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    crate::format::add_column_if_missing(connection, "tickets", "assigned_agent_id", "TEXT")?;
    // The upload mark names every ticket column.
    crate::sync::capture::migrate_unchanged_tickets(connection)
}

/// The Agent a ticket is assigned to, as the ticket shows it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignedAgent {
    pub id: String,
    /// Empty while the Agent has not arrived from another desktop.
    pub name: String,
    pub handle: String,
    pub avatar: String,
    /// False once the Agent is removed, and before it arrives.
    pub available: bool,
}

/// The assigned Agent of each of these tickets that has one.
pub(crate) fn of_tickets(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, AssignedAgent>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT t.id, t.assigned_agent_id, a.name, a.handle, a.avatar, a.trashed = 0
           FROM tickets t LEFT JOIN automation_agents a ON a.id = t.assigned_agent_id
          WHERE t.id IN (SELECT value FROM json_each(?1)) AND t.assigned_agent_id IS NOT NULL",
    )?;
    let mut found = statement
        .query_map([ids.json()], |row| {
            let text = |index| {
                row.get::<_, Option<String>>(index)
                    .map(Option::unwrap_or_default)
            };
            Ok((
                row.get::<_, String>(0)?,
                AssignedAgent {
                    id: row.get(1)?,
                    name: text(2)?,
                    handle: text(3)?,
                    avatar: text(4)?,
                    available: row.get::<_, Option<bool>>(5)?.unwrap_or(false),
                },
            ))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    // An Agent from before handles has none saved: it goes by the derived one.
    if found
        .values()
        .any(|agent| agent.available && agent.handle.is_empty())
    {
        let handles = agents::handles(connection)?;
        for agent in found.values_mut().filter(|agent| agent.handle.is_empty()) {
            agent.handle = handles.get(&agent.id).cloned().unwrap_or_default();
        }
    }
    Ok(found)
}

/// Make the assignment a patch asks for. True when the ticket's Agent changed.
pub(crate) fn change(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    reference: &str,
    patch: &TicketPatch,
) -> Result<bool, Error> {
    let Some(asked) = &patch.assigned_agent else {
        return Ok(false);
    };
    let stored: Option<String> = scope.query_row(
        "SELECT assigned_agent_id FROM tickets WHERE id = ?1",
        [ticket_id],
        |row| row.get(0),
    )?;
    if patch
        .expected_assigned_agent
        .as_ref()
        .is_some_and(|expected| *expected != stored)
    {
        return Err(Error::TicketChanged(reference.to_owned()));
    }
    let id = asked
        .as_deref()
        .map(|text| resolve(scope, ticket_id, text))
        .transpose()?;
    if id == stored {
        return Ok(false);
    }
    scope.execute(
        "UPDATE tickets SET assigned_agent_id = ?2 WHERE id = ?1",
        params![ticket_id, id],
    )?;
    history::record(
        scope,
        ticket_id,
        "assigned_agent",
        stored.as_deref().unwrap_or(""),
        id.as_deref().unwrap_or(""),
        patch.editing_agent.as_deref(),
    )?;
    Ok(true)
}

/// The ID of the saved Agent with this ID, name or handle. An ID the ticket has held
/// is also taken, so that Undo can write back an Agent that is gone.
fn resolve(connection: &Connection, ticket_id: &str, text: &str) -> Result<String, Error> {
    let saved = agents::read_agents(connection)?;
    if saved.iter().any(|agent| agent.id == text) {
        return Ok(text.to_owned());
    }
    let wanted = text.trim().to_lowercase();
    let handle = wanted.trim_start_matches('@');
    let matches: Vec<_> = saved
        .iter()
        .filter(|agent| agent.name.to_lowercase() == wanted || agent.handle == handle)
        .collect();
    let list = |agents: &[&agents::Agent]| {
        agents
            .iter()
            .map(|agent| format!("{} (@{}, {})", agent.name, agent.handle, agent.id))
            .collect::<Vec<_>>()
            .join("; ")
    };
    match matches[..] {
        [agent] => Ok(agent.id.clone()),
        [] => {
            let held = connection
                .query_row(
                    "SELECT 1 FROM ticket_history WHERE ticket_id = ?1 AND kind = 'assigned_agent'
                       AND ?2 IN (from_value, to_value)",
                    [ticket_id, text],
                    |_| Ok(()),
                )
                .optional()?;
            if held.is_some() {
                return Ok(text.to_owned());
            }
            Err(Error::AssignedAgent(if saved.is_empty() {
                format!("there is no Agent '{text}': no Agents are saved yet")
            } else {
                format!(
                    "there is no Agent '{text}'. Choose one of: {}",
                    list(&saved.iter().collect::<Vec<_>>())
                )
            }))
        }
        _ => Err(Error::AssignedAgent(format!(
            "'{text}' fits more than one Agent: {}. Give its ID.",
            list(&matches)
        ))),
    }
}

impl Workspace {
    /// The IDs of the Agents this Project already uses: those assigned to one of its
    /// tickets, or run by an Automation that works on its tickets. `None` is no Project.
    pub fn project_agents(&self, project_id: Option<&str>) -> Result<Vec<String>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut used = connection
                .prepare_cached(
                    "SELECT DISTINCT assigned_agent_id FROM tickets
                      WHERE project_id IS ?1 AND trashed = 0 AND assigned_agent_id IS NOT NULL",
                )?
                .query_map([project_id], |row| row.get(0))?
                .collect::<Result<BTreeSet<String>, _>>()?;
            used.extend(automations::agents_for_project(connection, project_id)?);
            Ok(used.into_iter().collect())
        })
    }
}
