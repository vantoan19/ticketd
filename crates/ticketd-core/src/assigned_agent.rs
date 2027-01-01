//! The Agent assigned to a ticket. Assigning saves the choice, its history row and a
//! `ticket.assigned` event, which an Automation can react to. It starts no Chat.
//!
//! `tickets.assigned_agent_id` has no foreign key, because a ticket can arrive
//! before its Agent (ADR 0072).

use std::collections::BTreeSet;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Storage, Table};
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
    },
    Migration {
        id: "agents.assignment-event",
        requires: &["agents.assigned-agent"],
        apply: log_assignments,
        tables: &[],
    }],
};

/// An assignment is a Workspace event, so that an Automation can react to it. Like the
/// other events, one that Workspace sync applies has the actor `workspace_sync`.
fn log_assignments(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "DROP TRIGGER IF EXISTS workspace_event_ticket_assigned;
         CREATE TRIGGER workspace_event_ticket_assigned AFTER UPDATE OF assigned_agent_id ON tickets
         WHEN OLD.assigned_agent_id IS NOT NEW.assigned_agent_id BEGIN
             INSERT INTO workspace_events (type, ticket_id, previous, current, actor)
             SELECT 'ticket.assigned', NEW.id,
                 json_object('assigned_agent', OLD.assigned_agent_id),
                 json_object('assigned_agent', NEW.assigned_agent_id),
                 CASE (SELECT applying FROM sync_capture) WHEN 1 THEN 'workspace_sync' ELSE 'person' END;
         END;",
    )?;
    Ok(())
}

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

impl FromSql for AssignedAgent {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?).map_err(|error| FromSqlError::Other(Box::new(error)))
    }
}

/// The assigned Agent of the ticket row `row`, read as an [`AssignedAgent`]. Pass what
/// was read to [`derive_handles`].
pub(crate) fn ref_sql(row: &str) -> String {
    format!(
        "CASE WHEN {row}.assigned_agent_id IS NOT NULL THEN \
         (SELECT json_object('id', {row}.assigned_agent_id, 'name', COALESCE(aa.name, ''), \
         'handle', COALESCE(aa.handle, ''), 'avatar', COALESCE(aa.avatar, ''), \
         'available', json(iif(aa.trashed = 0, 'true', 'false'))) \
         FROM (SELECT 1) LEFT JOIN automation_agents aa ON aa.id = {row}.assigned_agent_id) END"
    )
}

/// An Agent from before handles has none saved: it goes by the derived one.
pub(crate) fn derive_handles<'a>(
    connection: &Connection,
    assigned: impl Iterator<Item = &'a mut AssignedAgent>,
) -> Result<(), Error> {
    let mut unnamed = assigned
        .filter(|agent| agent.available && agent.handle.is_empty())
        .peekable();
    if unnamed.peek().is_some() {
        let handles = agents::handles(connection)?;
        for agent in unnamed {
            agent.handle = handles.get(&agent.id).cloned().unwrap_or_default();
        }
    }
    Ok(())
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

/// Whether an Agent filter still names a saved or retained assignment.
pub(crate) fn exists_for_filter(connection: &Connection, id: &str) -> Result<bool, Error> {
    if agents::exists(connection, id)? {
        return Ok(true);
    }
    Ok(connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM tickets WHERE assigned_agent_id = ?1)")?
        .query_row([id], |row| row.get(0))?)
}

/// The Agent a filter names: a saved one, or a removed one that some ticket still has.
pub(crate) fn resolve_for_filter(connection: &Connection, text: &str) -> Result<String, Error> {
    let unsaved = match resolve(connection, "", text) {
        Ok(id) => return Ok(id),
        Err(error) => error,
    };
    let wanted = text.trim().to_lowercase();
    let handle = wanted.trim_start_matches('@');
    // A name that several saved Agents have is ambiguous, not a removed Agent's.
    if agents::summaries(connection)?
        .iter()
        .any(|(_, name, saved_handle)| name.to_lowercase() == wanted || saved_handle == handle)
    {
        return Err(unsaved);
    }
    let held = connection
        .prepare(
            "SELECT DISTINCT t.assigned_agent_id, COALESCE(a.name, ''), COALESCE(a.handle, '')
               FROM tickets t LEFT JOIN automation_agents a ON a.id = t.assigned_agent_id
              WHERE t.assigned_agent_id IS NOT NULL AND COALESCE(a.trashed, 1) = 1",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let named: Vec<&String> = held
        .iter()
        .filter(|(id, name, saved)| {
            id == text || name.to_lowercase() == wanted || (!saved.is_empty() && saved == handle)
        })
        .map(|(id, _, _)| id)
        .collect();
    match named[..] {
        [id] => Ok(id.clone()),
        [] => Err(unsaved),
        _ => Err(Error::AssignedAgent(format!(
            "'{text}' fits more than one removed Agent. Give its ID."
        ))),
    }
}

/// The ID of the saved Agent with this ID, name or handle. An ID the ticket has held
/// is also taken, so that Undo can write back an Agent that is gone.
pub(crate) fn resolve(
    connection: &Connection,
    ticket_id: &str,
    text: &str,
) -> Result<String, Error> {
    if agents::exists(connection, text)? {
        return Ok(text.to_owned());
    }
    let saved = agents::summaries(connection)?;
    let wanted = text.trim().to_lowercase();
    let handle = wanted.trim_start_matches('@');
    let matches: Vec<_> = saved
        .iter()
        .filter(|(_, name, saved_handle)| name.to_lowercase() == wanted || saved_handle == handle)
        .collect();
    let list = |agents: &[&(String, String, String)]| {
        agents
            .iter()
            .map(|(id, name, handle)| format!("{name} (@{handle}, {id})"))
            .collect::<Vec<_>>()
            .join("; ")
    };
    match matches[..] {
        [(id, _, _)] => Ok(id.clone()),
        [] => {
            let held = connection
                .prepare_cached(
                    "SELECT 1 FROM ticket_history WHERE ticket_id = ?1 AND kind = 'assigned_agent'
                       AND ?2 IN (from_value, to_value)",
                )?
                .query_row([ticket_id, text], |_| Ok(()))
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
    /// Retained choices for saved Agent filters, independent of the current page.
    pub fn held_agent_filter_choices(&self, ids: &[String]) -> Result<Vec<AssignedAgent>, Error> {
        let ids = serde_json::to_string(ids)?;
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT DISTINCT {} FROM tickets t
             WHERE t.assigned_agent_id IN (SELECT value FROM json_each(?1))",
            ref_sql("t")
        ))?;
        let agents = statement
            .query_map([ids], |row| row.get::<_, AssignedAgent>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(agents
            .into_iter()
            .filter(|agent| !agent.available)
            .collect())
    }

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
