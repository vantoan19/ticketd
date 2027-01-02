//! Named statuses owned by the Workspace or one Project, and the pair a ticket keeps.
//!
//! `tickets.status` is the kind and `tickets.project_status_id` names one of the
//! statuses of that kind in its scope. An empty ID shows the default of the kind, so
//! the first statuses in a scope rewrite no ticket. [`shown_sql`] is the one definition of
//! the status a ticket shows, and [`write`] and [`set_project`] are the two writes that
//! keep the pair valid. The database refuses any other pair.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, Value, ValueRef};
use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A waiting step shared by all workflow owners, regardless of its display name.
pub(crate) const NEEDS_INFO_STATUS_ID: &str = "3e080ae5-dc6d-57cf-af73-01430aa6bbdb";

mod source_choice;

pub use source_choice::{
    ProjectStatusSourceChange, ProjectStatusSourceOutcome, ProjectStatusSourcePreview,
    ProjectStatusSourceSample,
};
pub(crate) use source_choice::{project_source, source_mode};

use crate::events::{self, Acting};
use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Storage, Table};
use crate::ordered_names::{self, GAP};
use crate::sync_files::{SyncRecord, SyncValue, WORKSPACE_STATUS_OWNER};
use crate::write_scope::{self, WriteScope};
use crate::{
    Error, ProjectStatusSource, Status, TicketTagColor, Workspace, automations, history, inbox,
    projects, source,
};

const TICKETS: Table = Table::exported(
    "tickets",
    "number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at, project_status_id",
    Moves,
)
.legacy_export_order(29);
const DEFINITIONS: Table = Table::exported(
    "project_statuses",
    "id, project_id, name, kind, color, position, is_default, trashed",
    Moves,
);
const HISTORY: Table = Table::exported(
    "ticket_history",
    "number, ticket_id, kind, from_value, to_value, timestamp, editing_agent, origin_id, sync_snapshot, from_status_id, to_status_id",
    Moves,
)
.legacy_export_order(31);
const ORIGINS: Table = Table::exported(
    "record_origins",
    "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id",
    Moves,
)
.legacy_export_order(33);

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "statuses.project-statuses",
            requires: &[],
            apply: migrate,
            tables: &[DEFINITIONS, TICKETS, HISTORY],
        },
        Migration {
            id: "statuses.sync",
            requires: &["statuses.project-statuses"],
            apply: |transaction| crate::sync::migrate_project_status_capture(transaction),
            tables: &[],
        },
        Migration {
            id: "statuses.record-origin-ids",
            requires: &["statuses.project-statuses"],
            apply: migrate_origin_ids,
            tables: &[ORIGINS],
        },
        Migration {
            id: "statuses.workspace-statuses",
            requires: &["statuses.record-origin-ids", "statuses.sync"],
            apply: migrate_workspace_statuses,
            tables: &[DEFINITIONS],
        },
        Migration {
            id: "statuses.share-workspace-statuses",
            requires: &["statuses.workspace-statuses"],
            apply: |connection| migrate_ticket_rules(connection, TicketStatusRules::Shared),
            tables: &[],
        },
        source_choice::MIGRATION,
    ],
};

/// A status origin names the Project statuses it moved between, so that a move within a
/// kind reaches another desktop's history.
fn migrate_origin_ids(connection: &Transaction<'_>) -> Result<(), Error> {
    for column in ["from_status_id", "to_status_id"] {
        crate::format::add_column_if_missing(connection, "record_origins", column, "TEXT")?;
    }
    connection.execute_batch(
        "DROP VIEW IF EXISTS visible_ticket_history;
         CREATE VIEW visible_ticket_history AS
         SELECT h.number, h.ticket_id, h.kind, h.from_value, h.to_value, h.timestamp,
                h.editing_agent, CASE WHEN h.sync_snapshot = 0 THEN h.origin_id END AS origin_id,
                h.from_status_id, h.to_status_id
           FROM ticket_history h
          WHERE h.sync_snapshot = 0 OR NOT EXISTS (
                SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                 AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value)
         UNION ALL
         SELECT -o.rowid, o.ticket_id, 'status', o.from_status, o.to_status, o.created_at,
                NULL, o.id, o.from_status_id, o.to_status_id
           FROM record_origins o WHERE o.kind = 'status'
            AND NOT EXISTS (SELECT 1 FROM ticket_history h WHERE h.origin_id = o.id AND h.sync_snapshot = 0);",
    )?;
    Ok(())
}

/// The default status of `kind` in `project`, both SQL expressions: empty when the
/// Project has none, so the built-in status applies.
pub(crate) fn default_sql(project: &str, kind: &str) -> String {
    default_in_scope_sql(project, kind, "IS")
}

fn default_in_scope_sql(project: &str, kind: &str, comparison: &str) -> String {
    format!(
        "(SELECT ps_d.id FROM project_statuses ps_d WHERE ps_d.project_id {comparison} {project} \
         AND ps_d.kind = {kind} AND ps_d.trashed = 0 \
         ORDER BY ps_d.is_default DESC, ps_d.position, ps_d.id LIMIT 1)"
    )
}

/// The owner of the ticket's effective status set, as a SQL expression.
fn legacy_owner_sql(project: &str) -> String {
    format!(
        "(CASE WHEN EXISTS (SELECT 1 FROM project_statuses ps_owner
            WHERE ps_owner.project_id = {project} AND ps_owner.trashed = 0)
         THEN {project} END)"
    )
}

// The built-in set has no definition rows. Empty owner IDs already mark legacy rows.
pub(crate) fn owner_sql(project: &str) -> String {
    format!(
        "(CASE (SELECT status_source FROM projects WHERE id = {project})
            WHEN 'workspace' THEN NULL
            WHEN 'private' THEN {project}
            WHEN 'built_in' THEN char(0)
            ELSE {} END)",
        legacy_owner_sql(project)
    )
}

/// The effective owner for a ticket. A Project's private and built-in choices
/// take precedence over Workspace type configuration.
fn original_typed_owner_sql(project: &str, type_id: &str) -> String {
    format!(
        "(COALESCE({}, CASE WHEN {type_id} IS NOT NULL THEN (
            SELECT w.id FROM ticket_types tt JOIN workflows w ON w.id = tt.workflow_id
            WHERE tt.id = {type_id} AND tt.trashed = 0 AND w.trashed = 0
              AND EXISTS (SELECT 1 FROM project_statuses ws
                  WHERE ws.project_id = w.id AND ws.trashed = 0)
        ) END))",
        owner_sql(project)
    )
}

/// One resolver for status writes, hydration, synchronization and set-based reads.
pub(crate) fn owner_sql_for_type(project: &str, type_id: &str) -> String {
    owner_sql_with_project_policy(
        project,
        type_id,
        &owner_sql(project),
        "workflow_project.typed_tickets",
    )
}

fn owner_sql_with_project_policy(
    project: &str,
    type_id: &str,
    legacy: &str,
    typed_tickets: &str,
) -> String {
    let everyday = crate::workflows::EVERYDAY_ID;
    format!(
        "(CASE WHEN {type_id} IS NULL THEN {legacy} ELSE COALESCE((
            SELECT CASE WHEN workflow_override.value = '{everyday}' THEN NULL
                ELSE COALESCE(
                    (SELECT w.id FROM workflows w
                      WHERE w.id = workflow_override.value AND w.trashed = 0 AND EXISTS (
                        SELECT 1 FROM project_statuses ws WHERE ws.project_id = w.id AND ws.trashed = 0)),
                    CASE WHEN workflow_override.value = 'own' OR {typed_tickets} IS NULL THEN {legacy} END,
                    (SELECT COALESCE(
                        (SELECT copy.id FROM workflows copy
                          WHERE copy.project_id = {project} AND copy.copy_of = w.id AND copy.trashed = 0
                            AND EXISTS (SELECT 1 FROM project_statuses cs
                              WHERE cs.project_id = copy.id AND cs.trashed = 0)
                          ORDER BY copy.id LIMIT 1),
                        w.id)
                       FROM workflows w WHERE w.id = workflow_type.workflow_id AND w.trashed = 0
                         AND EXISTS (SELECT 1 FROM project_statuses ws
                             WHERE ws.project_id = w.id AND ws.trashed = 0))
                ) END
            FROM ticket_types workflow_type
            LEFT JOIN projects workflow_project ON workflow_project.id = {project}
            LEFT JOIN json_each(workflow_type.projects) workflow_override ON workflow_override.key = {project}
            WHERE workflow_type.id = {type_id} AND workflow_type.trashed = 0
        ), CASE WHEN NOT EXISTS (SELECT 1 FROM ticket_types t WHERE t.id = {type_id} AND t.trashed = 0)
              THEN {legacy} END) END)"
    )
}

pub(crate) fn owner_for_type(
    connection: &Connection,
    project: Option<&str>,
    type_id: Option<&str>,
) -> Result<Option<String>, Error> {
    if type_id.is_none() {
        return owner_of(connection, project);
    }
    Ok(connection
        .prepare_cached(&format!("SELECT {}", owner_sql_for_type("?1", "?2")))?
        .query_row(params![project, type_id], |row| row.get(0))?)
}

pub(crate) fn owner_of(
    connection: &Connection,
    project: Option<&str>,
) -> Result<Option<String>, Error> {
    let Some(project) = project else {
        return Ok(None);
    };
    Ok(connection
        .prepare_cached(&format!("SELECT {}", owner_sql("?1")))?
        .query_row([project], |row| row.get(0))?)
}

/// The id of the Project status the ticket row `row` shows, empty for a built-in one.
pub(crate) fn shown_sql(row: &str) -> String {
    format!(
        "COALESCE({row}.project_status_id, {})",
        default_sql(
            &owner_sql_for_type(&format!("{row}.project_id"), &format!("{row}.type_id")),
            &format!("{row}.status")
        )
    )
}

/// The `project_status` of the ticket row `row`, read as a [`ProjectStatusRef`].
pub(crate) fn ref_sql(row: &str) -> String {
    format!(
        "CASE WHEN {row}.project_status_id IS NOT NULL THEN \
             (SELECT json_object('id', ps_s.id, 'name', ps_s.name, 'color', ps_s.color) \
              FROM project_statuses ps_s WHERE ps_s.id = {row}.project_status_id) \
         ELSE \
             (SELECT json_object('id', ps_s.id, 'name', ps_s.name, 'color', ps_s.color) \
              FROM project_statuses ps_s \
              WHERE ps_s.project_id IS {} AND ps_s.kind = {row}.status AND ps_s.trashed = 0 \
              ORDER BY ps_s.is_default DESC, ps_s.position, ps_s.id LIMIT 1) \
         END",
        owner_sql_for_type(&format!("{row}.project_id"), &format!("{row}.type_id"))
    )
}

/// Resolve the [`ProjectStatusRef`] shown by each `(project_id, status, project_status_id)`
/// entry in constant queries, matching [`ref_sql`].
pub(crate) fn hydrate_refs(
    connection: &Connection,
    items: &[(Option<&str>, Status, Option<&str>)],
) -> Result<Vec<Option<ProjectStatusRef>>, Error> {
    let pairs: Vec<_> = items
        .iter()
        .map(|&(project, kind, status)| (project, None, kind, status))
        .collect();
    hydrate_typed_refs(connection, &pairs)
}

type TypedStatusKey<'a> = (Option<&'a str>, Option<&'a str>, Status, Option<&'a str>);

fn has_project_workflow_choices(
    connection: &Connection,
    pairs: &HashSet<(Option<&str>, Option<&str>)>,
) -> Result<bool, Error> {
    let mut projects = HashSet::new();
    let mut types = HashSet::new();
    for &(project, ticket_type) in pairs {
        if let Some(ticket_type) = ticket_type {
            types.insert(ticket_type);
            projects.extend(project);
        }
    }
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workflows WHERE copy_of IS NOT NULL AND trashed = 0)
                 OR EXISTS(SELECT 1 FROM json_each(?1) ids JOIN projects p ON p.id = ids.value
                            WHERE p.typed_tickets IS NOT NULL)
                 OR EXISTS(SELECT 1 FROM json_each(?2) ids JOIN ticket_types ty ON ty.id = ids.value
                            WHERE ty.projects <> '{}' AND ty.trashed = 0)",
        )?
        .query_row(
            params![
                serde_json::to_string(&projects)?,
                serde_json::to_string(&types)?
            ],
            |row| row.get(0),
        )?)
}

pub(crate) fn hydrate_typed_refs(
    connection: &Connection,
    items: &[TypedStatusKey<'_>],
) -> Result<Vec<Option<ProjectStatusRef>>, Error> {
    let mut explicit_ids = HashSet::new();
    let mut implicit_pairs = HashSet::new();
    for &(project, ticket_type, _, stored) in items {
        if let Some(id) = stored {
            explicit_ids.insert(id);
        } else if project.is_some() || ticket_type.is_some() {
            implicit_pairs.insert((project, ticket_type));
        }
    }

    // Resolve each Project/type pair once, then fetch only the defaults for the
    // resulting owner/kind pairs. No hydration work depends on unused steps.
    let mut owners = HashMap::new();
    if !implicit_pairs.is_empty() {
        let pairs = serde_json::to_string(&implicit_pairs)?;
        let project = "json_extract(p.value, '$[0]')";
        let ticket_type = "json_extract(p.value, '$[1]')";
        // With no Project overrides, opt-outs or copies, the original
        // typed owner expression is equivalent and skips those lookups per pair.
        let owner = if implicit_pairs.iter().all(|(_, kind)| kind.is_none()) {
            owner_sql(project)
        } else if has_project_workflow_choices(connection, &implicit_pairs)? {
            owner_sql_for_type(project, ticket_type)
        } else {
            original_typed_owner_sql(project, ticket_type)
        };
        let mut statement = connection.prepare_cached(&format!(
            "SELECT {project}, {ticket_type}, {owner} FROM json_each(?1) p"
        ))?;
        let mut rows = statement.query([pairs])?;
        while let Some(row) = rows.next()? {
            owners.insert(
                (
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ),
                row.get::<_, Option<String>>(2)?,
            );
        }
    }
    let default_keys: Vec<_> = items
        .iter()
        .map(|&(project, ticket_type, kind, stored)| {
            if stored.is_some() {
                return None;
            }
            let owner = owners
                .get(&(project.map(str::to_owned), ticket_type.map(str::to_owned)))
                .and_then(Option::as_deref);
            (owner != Some("\0")).then(|| (owner, kind.to_string()))
        })
        .collect();
    let defaults: HashSet<_> = default_keys.iter().flatten().collect();

    let mut by_id = HashMap::new();
    let mut by_default = HashMap::new();
    if !explicit_ids.is_empty() || !defaults.is_empty() {
        let owner = "json_extract(keys.value, '$[0]')";
        let kind = "json_extract(keys.value, '$[1]')";
        let mut stmt = connection.prepare_cached(&format!(
            "SELECT id, name, color, NULL, NULL FROM project_statuses
              WHERE id IN (SELECT value FROM json_each(?1))
             UNION ALL
             SELECT ps.id, ps.name, ps.color, ps.project_id, ps.kind
               FROM json_each(?2) keys JOIN project_statuses ps ON ps.id = {}",
            default_sql(owner, kind),
        ))?;
        let mut rows = stmt.query(params![
            serde_json::to_string(&explicit_ids)?,
            serde_json::to_string(&defaults)?,
        ])?;
        while let Some(row) = rows.next()? {
            let color: String = row.get(2)?;
            let status_ref = ProjectStatusRef {
                id: row.get(0)?,
                name: row.get(1)?,
                color: serde_json::from_value(color.into())?,
            };
            if let Some(kind) = row.get::<_, Option<String>>(4)? {
                by_default.insert((row.get::<_, Option<String>>(3)?, kind), status_ref);
            } else {
                by_id.insert(status_ref.id.clone(), status_ref);
            }
        }
    }
    Ok(items
        .iter()
        .zip(default_keys)
        .map(|(&(_, _, _, stored), default)| match stored {
            Some(id) => by_id.get(id).cloned(),
            None => default.and_then(|(owner, kind)| {
                by_default.get(&(owner.map(str::to_owned), kind)).cloned()
            }),
        })
        .collect())
}

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS project_statuses (
            id TEXT NOT NULL PRIMARY KEY,
            project_id TEXT NOT NULL,
            name TEXT NOT NULL,
            kind TEXT NOT NULL CHECK (kind IN ('Todo', 'In progress', 'In review', 'Done', 'Canceled')),
            color TEXT NOT NULL,
            position INTEGER NOT NULL,
            is_default INTEGER NOT NULL DEFAULT 0,
            trashed INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS project_statuses_by_kind ON project_statuses(project_id, kind);",
    )?;
    for (table, column) in [
        ("tickets", "project_status_id"),
        ("ticket_history", "from_status_id"),
        ("ticket_history", "to_status_id"),
        ("record_versions", "project_status_id"),
    ] {
        crate::format::add_column_if_missing(connection, table, column, "TEXT")?;
    }
    migrate_ticket_rules(connection, TicketStatusRules::ProjectOnly)?;
    connection.execute_batch(
        "DROP VIEW IF EXISTS visible_ticket_history;
         CREATE VIEW visible_ticket_history AS
         SELECT h.number, h.ticket_id, h.kind, h.from_value, h.to_value, h.timestamp,
                h.editing_agent, CASE WHEN h.sync_snapshot = 0 THEN h.origin_id END AS origin_id,
                h.from_status_id, h.to_status_id
           FROM ticket_history h
          WHERE h.sync_snapshot = 0 OR NOT EXISTS (
                SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                 AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value)
         UNION ALL
         SELECT -o.rowid, o.ticket_id, 'status', o.from_status, o.to_status, o.created_at,
                NULL, o.id, NULL, NULL
           FROM record_origins o WHERE o.kind = 'status'
            AND NOT EXISTS (SELECT 1 FROM ticket_history h WHERE h.origin_id = o.id AND h.sync_snapshot = 0);",
    )?;
    // The upload mark names every ticket column.
    crate::sync::capture::migrate_unchanged_tickets(connection)?;
    Ok(())
}

fn migrate_workspace_statuses(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "DROP TRIGGER ticket_status_pair_insert;
         DROP TRIGGER ticket_status_pair_update;
         DROP TRIGGER workspace_event_ticket_status_changed;
         DROP TRIGGER record_version_ticket;
         CREATE TABLE workspace_and_project_statuses (
            id TEXT NOT NULL PRIMARY KEY,
            project_id TEXT,
            name TEXT NOT NULL,
            kind TEXT NOT NULL CHECK (kind IN ('Todo', 'In progress', 'In review', 'Done', 'Canceled')),
            color TEXT NOT NULL,
            position INTEGER NOT NULL,
            is_default INTEGER NOT NULL DEFAULT 0,
            trashed INTEGER NOT NULL DEFAULT 0);
         INSERT INTO workspace_and_project_statuses (id, project_id, name, kind, color, position, is_default, trashed)
         SELECT id, project_id, name, kind, color, position, is_default, trashed FROM project_statuses;
         DROP TABLE project_statuses;
         ALTER TABLE workspace_and_project_statuses RENAME TO project_statuses;
         CREATE INDEX project_statuses_by_kind ON project_statuses(project_id, kind);",
    )?;
    crate::sync::migrate_project_status_capture(connection)?;
    migrate_ticket_rules(connection, TicketStatusRules::Separate)
}

enum TicketStatusRules {
    ProjectOnly,
    Separate,
    Shared,
    Chosen,
    Typed,
    ProjectWorkflows,
}

pub(crate) fn migrate_typed_ticket_rules(connection: &Transaction<'_>) -> Result<(), Error> {
    migrate_ticket_rules(connection, TicketStatusRules::Typed)
}

pub(crate) fn install_waiting_status(connection: &Transaction<'_>) -> Result<(), Error> {
    let applying: i64 =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    let token: i64 = connection.query_row(
        "SELECT token FROM workspace_changes WHERE id = 1",
        [],
        |row| row.get(0),
    )?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    connection.execute(
        "INSERT INTO project_statuses (id, project_id, name, kind, color, position)
         VALUES (?1, char(1), 'Needs info', 'Todo', 'yellow', 0)",
        [NEEDS_INFO_STATUS_ID],
    )?;
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    // Installing a built-in status changes no existing ticket or editable definition.
    connection.execute(
        "UPDATE workspace_changes SET token = ?1 WHERE id = 1 AND token != ?1",
        [token],
    )?;
    connection.execute_batch(&format!(
        "CREATE INDEX tickets_waiting_for_answer ON tickets(project_status_id)
           WHERE project_status_id = '{NEEDS_INFO_STATUS_ID}';"
    ))?;
    Ok(())
}

pub(crate) fn migrate_project_workflow_ticket_rules(
    connection: &Transaction<'_>,
) -> Result<(), Error> {
    migrate_ticket_rules(connection, TicketStatusRules::ProjectWorkflows)
}

fn migrate_ticket_rules(
    connection: &Transaction<'_>,
    rules: TicketStatusRules,
) -> Result<(), Error> {
    // A move within a kind is a change too; writing the ID a ticket already shows, and
    // the ID a Project move gives it, are not.
    let shown = |row: &str| {
        let owner = format!("{row}.project_id");
        let kind = format!("{row}.status");
        let default = match rules {
            TicketStatusRules::ProjectOnly => default_in_scope_sql(&owner, &kind, "="),
            TicketStatusRules::Separate => default_sql(&owner, &kind),
            TicketStatusRules::Shared => default_sql(&legacy_owner_sql(&owner), &kind),
            TicketStatusRules::Chosen => default_sql(&owner_sql(&owner), &kind),
            TicketStatusRules::Typed => default_sql(
                &original_typed_owner_sql(&owner, &format!("{row}.type_id")),
                &kind,
            ),
            TicketStatusRules::ProjectWorkflows => default_sql(
                &owner_sql_for_type(&owner, &format!("{row}.type_id")),
                &kind,
            ),
        };
        format!("COALESCE({row}.project_status_id, {default})")
    };
    let (old, new) = (shown("OLD"), shown("NEW"));
    let moved = format!("(OLD.project_id IS NEW.project_id AND {old} IS NOT {new})");
    let status = format!("(OLD.status IS NOT NEW.status OR {moved})");
    let values = |row: &str, shown: &str| {
        format!(
            "CASE WHEN {old} IS NULL AND {new} IS NULL THEN json_object('status', {row}.status) \
             ELSE json_object('status', {row}.status, 'project_status', {shown}) END"
        )
    };
    let (previous, current) = (values("OLD", &old), values("NEW", &new));
    let new_owner = match rules {
        TicketStatusRules::ProjectOnly | TicketStatusRules::Separate => "NEW.project_id".into(),
        TicketStatusRules::Shared => legacy_owner_sql("NEW.project_id"),
        TicketStatusRules::Chosen => owner_sql("NEW.project_id"),
        TicketStatusRules::Typed => original_typed_owner_sql("NEW.project_id", "NEW.type_id"),
        TicketStatusRules::ProjectWorkflows => owner_sql_for_type("NEW.project_id", "NEW.type_id"),
    };
    let paired_columns = match rules {
        TicketStatusRules::Typed | TicketStatusRules::ProjectWorkflows => {
            "status, project_id, project_status_id, type_id"
        }
        _ => "status, project_id, project_status_id",
    };
    let valid_owner = if matches!(rules, TicketStatusRules::ProjectWorkflows) {
        format!(
            "(project_id IS {new_owner} OR (id = '{NEEDS_INFO_STATUS_ID}' AND project_id IS char(1)))"
        )
    } else {
        format!("project_id IS {new_owner}")
    };
    let pair = format!(
        "NEW.project_status_id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM project_statuses WHERE id = NEW.project_status_id
              AND {valid_owner} AND kind = NEW.status AND trashed = 0)"
    );
    let refuse = "SELECT RAISE(ABORT, 'a ticket''s status and Project status must agree');";
    connection.execute_batch(&format!(
        "DROP TRIGGER IF EXISTS ticket_status_pair_insert;
         DROP TRIGGER IF EXISTS ticket_status_pair_update;
         CREATE TRIGGER ticket_status_pair_insert BEFORE INSERT ON tickets WHEN {pair} BEGIN {refuse} END;
         CREATE TRIGGER ticket_status_pair_update BEFORE UPDATE OF {paired_columns} ON tickets
         WHEN {pair} BEGIN {refuse} END;

         DROP TRIGGER IF EXISTS workspace_event_ticket_status_changed;
         CREATE TRIGGER workspace_event_ticket_status_changed AFTER UPDATE OF status, project_status_id ON tickets
         WHEN {status} BEGIN
             INSERT INTO workspace_events (type, ticket_id, previous, current, actor)
             SELECT 'ticket.status_changed', NEW.id, {previous}, {current},
                 CASE (SELECT applying FROM sync_capture) WHEN 1 THEN 'workspace_sync' ELSE 'person' END;
         END;

         DROP TRIGGER IF EXISTS record_version_ticket;
         CREATE TRIGGER record_version_ticket AFTER UPDATE ON tickets
         WHEN OLD.title IS NOT NEW.title OR OLD.body IS NOT NEW.body
             OR {status} OR OLD.trashed IS NOT NEW.trashed
         BEGIN
             INSERT INTO record_versions (kind, record_id, changed, title, body, status, project_status_id, trashed, device)
             VALUES ('ticket', OLD.id, trim(
                 CASE WHEN OLD.title IS NOT NEW.title THEN 'title ' ELSE '' END
                 || CASE WHEN OLD.body IS NOT NEW.body THEN 'body ' ELSE '' END
                 || CASE WHEN {status} THEN 'status ' ELSE '' END
                 || CASE WHEN OLD.trashed IS NOT NEW.trashed THEN 'trashed' ELSE '' END),
                 OLD.title, OLD.body, OLD.status, {old}, OLD.trashed, (SELECT origin FROM sync_capture));
         END;"
    ))?;
    Ok(())
}

/// A Project status as a ticket or a history entry shows it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatusRef {
    pub id: String,
    pub name: String,
    pub color: TicketTagColor,
}

impl FromSql for ProjectStatusRef {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?).map_err(|error| FromSqlError::Other(Box::new(error)))
    }
}

/// One status a Project uses.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatus {
    /// Empty for a built-in status, which the Project does not own.
    pub id: Option<String>,
    pub name: String,
    pub kind: Status,
    pub color: TicketTagColor,
    pub default: bool,
    /// Tickets showing it, those in Trash excluded.
    pub tickets: u64,
}

/// A Project's statuses in order, then the built-in ones that apply for the kinds it
/// has none of.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatuses {
    /// Whether the Project has statuses of its own.
    pub own: bool,
    pub statuses: Vec<ProjectStatus>,
}

/// What is known before a status is deleted.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatusRemovalPreview {
    /// The tickets that would move, those in Trash included.
    pub tickets: u64,
    /// The Automations on this computer that the deletion would switch off.
    pub automations: u64,
    pub suggested: Option<ProjectStatusRef>,
}

/// A changed impact needs a new confirmation. Only an applied change writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", content = "value", rename_all = "snake_case")]
pub enum StatusChange<T> {
    Applied(T),
    Changed(StatusChangePreview),
}

/// Tickets and Automations affected by an edit or deletion of a named status.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusChangePreview {
    /// All affected tickets, including those in Trash.
    pub tickets: u64,
    pub trashed_tickets: u64,
    pub automations: u64,
    pub target: Option<ProjectStatusRef>,
    pub projects: Vec<StatusImpactProject>,
}

/// The tickets within a Project that a status change would move.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusImpactProject {
    pub id: String,
    pub name: String,
    pub tickets: u64,
    pub trashed_tickets: u64,
}

/// A deleted status and the tickets it moved: what Undo needs.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedProjectStatus {
    pub project_id: String,
    pub status: ProjectStatusRef,
    /// Empty when no ticket had to move.
    pub target: Option<ProjectStatusRef>,
    pub tickets: Vec<RemovedStatusTicket>,
    /// The order before the deletion, as status ids.
    previous_order: Vec<String>,
    /// The Automations the deletion switched off on this computer.
    pub switched_off: Vec<String>,
    /// What the statuses had whose outcomes led to the deleted one, by status id.
    #[serde(default)]
    outcomes_before: Vec<(String, Vec<crate::WorkflowOutcome>)>,
}

/// A ticket a removal moved.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedStatusTicket {
    pub reference: String,
    /// The history row of the move. While it is the ticket's last status change,
    /// nobody has changed the status since.
    history_number: i64,
}

/// Where a status goes in the order, beside another named by name or id.
#[derive(Debug, Clone, Copy)]
pub enum StatusPlace<'a> {
    Before(&'a str),
    After(&'a str),
}

/// What to change about one status; what is left out stays.
#[derive(Debug, Default, Clone)]
pub struct ProjectStatusEdit {
    pub name: Option<String>,
    pub kind: Option<Status>,
    pub color: Option<TicketTagColor>,
    /// Make it the default of its kind.
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Row {
    id: String,
    name: String,
    kind: Status,
    color: TicketTagColor,
    position: i64,
    default: bool,
}

/// The statuses effective for `project_id` (resolving Workspace / Private / BuiltIn ownership).
pub(crate) fn rows_for_project(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<Vec<Row>, Error> {
    let owner = owner_of(connection, project_id)?;
    rows(connection, owner.as_deref())
}

pub(crate) fn rows_for_type(
    connection: &Connection,
    project: Option<&str>,
    type_id: Option<&str>,
) -> Result<Vec<Row>, Error> {
    let owner = owner_for_type(connection, project, type_id)?;
    rows(connection, owner.as_deref())
}

fn default_row_for(rows: &[Row], kind: Status) -> Option<&Row> {
    rows.iter()
        .filter(|row| row.kind == kind)
        .min_by_key(|row| (!row.default, row.position, row.id.as_str()))
}

pub(crate) fn default_id_in(rows: &[Row], kind: Status) -> Option<String> {
    default_row_for(rows, kind).map(|row| row.id.clone())
}

pub(crate) fn default_ref_in(rows: &[Row], kind: Status) -> Option<ProjectStatusRef> {
    default_row_for(rows, kind).map(Row::reference)
}

pub(crate) fn belongs_in(rows: &[Row], id: &str, kind: Status) -> bool {
    rows.iter().any(|row| row.id == id && row.kind == kind)
}

/// The Project's own statuses, in order.
fn rows(connection: &Connection, project_id: Option<&str>) -> Result<Vec<Row>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, name, kind, color, position, is_default FROM project_statuses
          WHERE project_id IS ?1 AND trashed = 0 ORDER BY position, id",
    )?;
    let rows = statement
        .query_map([project_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, bool>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, name, kind, color, position, default)| {
            Ok(Row {
                id,
                name,
                kind: kind.parse()?,
                color: serde_json::from_value(color.into())?,
                position,
                default,
            })
        })
        .collect()
}

/// The id of the default status of `kind` in the Project, if it has one.
pub(crate) fn default_of(
    connection: &Connection,
    project_id: Option<&str>,
    kind: Status,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(&format!("SELECT {}", default_sql(&owner_sql("?1"), "?2")))?
        .query_row(params![project_id, kind.to_string()], |row| row.get(0))?)
}

/// The displayed default for a kind. In a named Workflow, Todo without a
/// corresponding status means the configured start.
pub(crate) fn default_status_for_type(
    connection: &Connection,
    project: Option<&str>,
    type_id: Option<&str>,
    kind: Status,
) -> Result<Option<String>, Error> {
    if type_id.is_none() {
        return default_of(connection, project, kind);
    }
    let owner = owner_for_type(connection, project, type_id)?;
    let id: Option<String> = connection
        .prepare_cached(&format!("SELECT {}", default_sql("?1", "?2")))?
        .query_row(params![owner, kind.to_string()], |row| row.get(0))?;
    if id.is_some() || kind != Status::Todo {
        return Ok(id);
    }
    Ok(connection
        .prepare_cached(
            "SELECT s.id FROM workflows w JOIN project_statuses s ON s.project_id = w.id
         LEFT JOIN workflow_steps m ON m.status_id = s.id
         WHERE w.id = ?1 AND w.trashed = 0 AND s.trashed = 0
             AND s.kind IN ('Todo', 'In progress', 'In review')
         ORDER BY COALESCE(m.start, 0) DESC, s.position, s.id LIMIT 1",
        )?
        .query_row([owner], |row| row.get(0))
        .optional()?)
}

/// The default status of `kind` in the Project or Workspace as a [`ProjectStatusRef`], if any.
pub(crate) fn default_ref_of(
    connection: &Connection,
    project_id: Option<&str>,
    kind: Status,
) -> Result<Option<ProjectStatusRef>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT id, name, color FROM project_statuses
              WHERE id = {}",
            default_sql(&owner_sql("?1"), "?2")
        ))?
        .query_row(params![project_id, kind.to_string()], |row| {
            let color: String = row.get(2)?;
            Ok(ProjectStatusRef {
                id: row.get(0)?,
                name: row.get(1)?,
                color: serde_json::from_value(color.into()).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
            })
        })
        .optional()?)
}

pub(crate) fn belongs_for_type(
    connection: &Connection,
    id: &str,
    project: Option<&str>,
    type_id: Option<&str>,
    kind: Status,
) -> Result<bool, Error> {
    let owner = owner_for_type(connection, project, type_id)?;
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM project_statuses
               WHERE id = ?1 AND (project_id IS ?2 OR (id = ?4 AND project_id IS char(1)))
                 AND kind = ?3 AND trashed = 0)",
        )?
        .query_row(
            params![id, owner, kind.to_string(), NEEDS_INFO_STATUS_ID],
            |row| row.get(0),
        )?)
}

/// The kind of a status, deleted ones too.
pub(crate) fn kind_of(connection: &Connection, id: &str) -> Result<Option<Status>, Error> {
    Ok(connection
        .prepare_cached("SELECT kind FROM project_statuses WHERE id = ?1")?
        .query_row([id], |row| row.get::<_, String>(0))
        .optional()?
        .map(|kind| kind.parse::<Status>())
        .transpose()?)
}

/// The name of a status, deleted ones too.
pub(crate) fn name_of(connection: &Connection, id: &str) -> Option<String> {
    connection
        .prepare_cached("SELECT name FROM project_statuses WHERE id = ?1")
        .and_then(|mut read| read.query_row([id], |row| row.get(0)))
        .ok()
}

/// The ID the ticket stores and the ID it shows.
pub(crate) fn of_ticket(
    connection: &Connection,
    ticket_id: &str,
) -> Result<(Option<String>, Option<String>), Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT t.project_status_id, {} FROM tickets t WHERE t.id = ?1",
            shown_sql("t")
        ))?
        .query_row([ticket_id], |row| Ok((row.get(0)?, row.get(1)?)))?)
}

/// Write a ticket's kind and Project status in one step, with its title and body when
/// they change in the same write. `status_id` is written as given: empty names only the
/// kind.
pub(crate) fn write(
    connection: &Connection,
    ticket_id: &str,
    kind: Status,
    status_id: Option<&str>,
    title: Option<&str>,
    body: Option<&str>,
) -> Result<(), Error> {
    crate::dispatch::before_ticket_change(connection, ticket_id)?;
    connection
        .prepare_cached(
            "UPDATE tickets SET title = COALESCE(?1, title), body = COALESCE(?2, body),
                status = ?3, project_status_id = ?4 WHERE id = ?5",
        )?
        .execute(params![title, body, kind.to_string(), status_id, ticket_id])?;
    Ok(())
}

/// Give a ticket the default status of `kind` in its Project.
pub(crate) fn write_kind(
    connection: &Connection,
    ticket_id: &str,
    kind: Status,
) -> Result<(), Error> {
    let (project, type_id): (Option<String>, Option<String>) = connection
        .prepare_cached("SELECT project_id, type_id FROM tickets WHERE id = ?1")?
        .query_row([ticket_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut status =
        default_status_for_type(connection, project.as_deref(), type_id.as_deref(), kind)?;
    // Source tracking owns the kind rather than a named Workflow's start.
    if let Some(id) = &status
        && kind_of(connection, id)? != Some(kind)
    {
        status = None;
    }
    write(connection, ticket_id, kind, status.as_deref(), None, None)
}

/// The status a ticket that showed `from` takes in a Project with `kind`: `from` while
/// the Project has it, else the Project's status with the same name and kind, else the
/// kind's default. A built-in status (no `from`) has its kind's name.
pub(crate) fn carried(
    connection: &Connection,
    from: Option<&str>,
    project_id: Option<&str>,
    kind: Status,
) -> Result<Option<String>, Error> {
    carried_for_type(connection, from, project_id, None, kind)
}

pub(crate) fn carried_for_type(
    connection: &Connection,
    from: Option<&str>,
    project: Option<&str>,
    type_id: Option<&str>,
    kind: Status,
) -> Result<Option<String>, Error> {
    if from == Some(NEEDS_INFO_STATUS_ID) && kind == Status::Todo {
        return Ok(Some(NEEDS_INFO_STATUS_ID.into()));
    }
    let source = from
        .map(|from| {
            connection
                .prepare_cached("SELECT name, project_id FROM project_statuses WHERE id = ?1")?
                .query_row([from], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })
                .optional()
        })
        .transpose()?
        .flatten();
    let owner = owner_for_type(connection, project, type_id)?;
    let own = rows(connection, owner.as_deref())?;
    if let Some(from) = from {
        if belongs_in(&own, from, kind) {
            return Ok(Some(from.to_owned()));
        }
        if type_id.is_some()
            && let (Some((_, Some(source_owner))), Some(target)) = (&source, owner.as_deref())
        {
            let (is_copy, is_original): (bool, bool) = connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM workflows WHERE id = ?2 AND copy_of = ?1),
                            EXISTS(SELECT 1 FROM workflows WHERE id = ?1 AND copy_of = ?2)",
                )?
                .query_row(params![source_owner, target], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?;
            let carried = if is_copy {
                let id = crate::workflows::copy_step_id(target, from);
                own.iter().find(|row| row.id == id && row.kind == kind)
            } else if is_original {
                own.iter().find(|row| {
                    row.kind == kind
                        && crate::workflows::copy_step_id(source_owner, &row.id) == from
                })
            } else {
                None
            };
            if let Some(carried) = carried {
                return Ok(Some(carried.id.clone()));
            }
        }
    }
    let name = source
        .map_or_else(|| kind.to_string(), |(name, _)| name)
        .to_lowercase();
    Ok(source_choice::carried_row(&own, from, &name, kind).map(|row| row.id.clone()))
}

/// Put a ticket in a Project. A status belongs to one Project, so a move takes the
/// status of the same name and kind in the new one, in the same write.
pub(crate) fn set_project(
    connection: &Connection,
    ticket_id: &str,
    project_id: Option<&str>,
) -> Result<(), Error> {
    let (current, type_id, kind, stored): (Option<String>, Option<String>, String, Option<String>) =
        connection
            .prepare_cached(
                "SELECT project_id, type_id, status, project_status_id FROM tickets WHERE id = ?1",
            )?
            .query_row([ticket_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
    if current.as_deref() == project_id {
        return Ok(());
    }
    let status = if owner_for_type(connection, current.as_deref(), type_id.as_deref())?
        == owner_for_type(connection, project_id, type_id.as_deref())?
    {
        stored
    } else {
        let kind: Status = kind.parse()?;
        let shown = match stored {
            Some(id) => Some(id),
            None => {
                default_status_for_type(connection, current.as_deref(), type_id.as_deref(), kind)?
            }
        };
        carried_for_type(
            connection,
            shown.as_deref(),
            project_id,
            type_id.as_deref(),
            kind,
        )?
    };
    connection
        .prepare_cached("UPDATE tickets SET project_id = ?1, project_status_id = ?2 WHERE id = ?3")?
        .execute(params![project_id, status, ticket_id])?;
    Ok(())
}

/// Give a stranded ticket the status it would take on a move to its own Project. Its
/// kind stays.
pub(crate) fn reshow(connection: &Connection, ticket_id: &str) -> Result<(), Error> {
    let (project, type_id, kind, stored): (Option<String>, Option<String>, String, Option<String>) =
        connection
            .prepare_cached(
                "SELECT project_id, type_id, status, project_status_id FROM tickets WHERE id = ?1",
            )?
            .query_row([ticket_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
    let kind: Status = kind.parse()?;
    let status = carried_for_type(
        connection,
        stored.as_deref(),
        project.as_deref(),
        type_id.as_deref(),
        kind,
    )?;
    write(connection, ticket_id, kind, status.as_deref(), None, None)
}

/// What a caller's words name.
pub(crate) enum Named {
    Status { id: String, kind: Status },
    Kind(Status),
}

pub(crate) fn resolve_for_type(
    connection: &Connection,
    project: Option<&str>,
    type_id: Option<&str>,
    text: &str,
) -> Result<Named, Error> {
    resolve_in(&rows_for_type(connection, project, type_id)?, text)
}

pub(crate) fn resolve_in(own: &[Row], text: &str) -> Result<Named, Error> {
    if let Some(row) = find(own, text)? {
        return Ok(Named::Status {
            id: row.id.clone(),
            kind: row.kind,
        });
    }
    if let Some(kind) = Status::parse_loose(text) {
        return Ok(Named::Kind(kind));
    }
    let mut choices: Vec<String> = own.iter().map(|row| row.name.clone()).collect();
    for kind in Status::ALL.map(|kind| kind.to_string()) {
        if !choices
            .iter()
            .any(|choice| choice.to_lowercase() == kind.to_lowercase())
        {
            choices.push(kind);
        }
    }
    Err(Error::ProjectStatus(format!(
        "'{text}' is not a status; choose one of: {}",
        choices.join(", ")
    )))
}

pub(crate) fn named_in(own: &[Row], name: &str) -> Result<Option<String>, Error> {
    Ok(find(own, name)?.map(|row| row.id.clone()))
}

impl Row {
    fn reference(&self) -> ProjectStatusRef {
        ProjectStatusRef {
            id: self.id.clone(),
            name: self.name.clone(),
            color: self.color,
        }
    }
}

/// The status with this id or name. Two desktops can each add a status of one name; a
/// name that fits two picks neither.
fn find<'a>(rows: &'a [Row], text: &str) -> Result<Option<&'a Row>, Error> {
    let text = text.trim();
    if let Some(row) = rows.iter().find(|row| row.id == text) {
        return Ok(Some(row));
    }
    let lower = text.to_lowercase();
    let mut named = rows.iter().filter(|row| row.name.to_lowercase() == lower);
    let first = named.next();
    if let (Some(first), Some(second)) = (first, named.next()) {
        return Err(Error::ProjectStatus(format!(
            "two statuses are named '{}'; use an id: {} or {}",
            first.name, first.id, second.id
        )));
    }
    Ok(first)
}

fn required<'a>(rows: &'a [Row], text: &str, project_id: Option<&str>) -> Result<&'a Row, Error> {
    find(rows, text)?.ok_or_else(|| {
        let choices: Vec<_> = rows.iter().map(|row| row.name.as_str()).collect();
        let choices = choices.join(", ");
        let owner = if project_id.is_some() { "this Project" } else { "the Workspace" };
        // A kind with no definition uses its built-in status.
        if let Some(kind) = Status::parse_loose(text.trim())
            && rows.iter().all(|row| row.kind != kind)
        {
            return Error::ProjectStatus(format!(
                "'{kind}' is built in, so it isn't one of {owner}'s own statuses; choose one of: {choices}"
            ));
        }
        Error::ProjectStatus(format!(
            "'{text}' is not a status of {owner}; choose one of: {choices}"
        ))
    })
}

/// The trimmed name, if a status of `kind` other than `id` may have it.
fn valid_name(
    rows: &[Row],
    id: &str,
    name: &str,
    kind: Status,
    project_id: Option<&str>,
) -> Result<String, Error> {
    let refuse = |why: String| Err(Error::ProjectStatus(why));
    let name = ordered_names::trimmed("status", name, None).map_err(Error::ProjectStatus)?;
    if let Some(other) = Status::parse_loose(name).filter(|other| *other != kind) {
        return refuse(format!(
            "'{name}' names the kind {other}, so a status of kind {kind} cannot use it"
        ));
    }
    let lower = name.to_lowercase();
    if rows
        .iter()
        .any(|row| row.id != id && row.name.to_lowercase() == lower)
    {
        let owner = if project_id.is_some() {
            "this Project"
        } else {
            "the Workspace"
        };
        return refuse(format!("{owner} already has a status named '{name}'"));
    }
    Ok(name.to_owned())
}

fn edit_values(
    all: &[Row],
    row: &Row,
    edit: &ProjectStatusEdit,
    project_id: Option<&str>,
) -> Result<(Status, String), Error> {
    let kind = edit.kind.unwrap_or(row.kind);
    valid_kind(kind)?;
    // A status whose name another desktop also gave stays editable.
    let name = if edit.name.is_none() && kind == row.kind {
        row.name.clone()
    } else {
        valid_name(
            all,
            &row.id,
            edit.name.as_deref().unwrap_or(&row.name),
            kind,
            project_id,
        )?
    };
    Ok((kind, name))
}

fn valid_kind(kind: Status) -> Result<(), Error> {
    if kind == Status::Duplicate {
        return Err(Error::ProjectStatus(
            "Duplicate is built in; no status can have that kind".into(),
        ));
    }
    Ok(())
}

fn insert(
    connection: &Connection,
    project_id: Option<&str>,
    row: &Row,
    on_conflict: &str,
) -> Result<(), Error> {
    connection
        .prepare_cached(&format!(
            "INSERT INTO project_statuses
                 (id, project_id, name, kind, color, position, is_default)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) {on_conflict}"
        ))?
        .execute(params![
            row.id,
            project_id,
            row.name,
            row.kind.to_string(),
            row.color.as_str(),
            row.position,
            row.default
        ])?;
    Ok(())
}

/// The built-in statuses a Project uses until it has its own, with their colors. The
/// first four are the ones its first change gives it.
const BUILT_IN: [(Status, TicketTagColor); 5] = [
    (Status::Todo, TicketTagColor::Neutral),
    (Status::InProgress, TicketTagColor::Yellow),
    (Status::InReview, TicketTagColor::Purple),
    (Status::Done, TicketTagColor::Green),
    (Status::Canceled, TicketTagColor::Neutral),
];

pub(crate) fn builtin_steps() -> impl Iterator<Item = (Status, TicketTagColor)> {
    BUILT_IN.into_iter()
}

/// The ID of one of the four statuses a first change creates: the same on every
/// desktop, so that two that customize one Project apart make the same rows.
fn first_id(project_id: Option<&str>, kind: Status) -> String {
    let name = match project_id {
        Some(project_id) => format!("project_status:{project_id}:{kind}"),
        None => format!("workspace_status:{kind}"),
    };
    Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes()).to_string()
}

/// How a status that a first change made started out, as its file would say it: the
/// common ancestor of two desktops that each made it.
pub(crate) fn first_record(local: &SyncRecord) -> Option<SyncRecord> {
    let text = |value: &str| SyncValue::Text(value.to_owned());
    let (project, owner) = match local.fields.get("project") {
        Some(SyncValue::Text(project)) => (Some(project.as_str()), ("project", text(project))),
        None if local.fields.get(WORKSPACE_STATUS_OWNER) == Some(&SyncValue::Flag(true)) => {
            (None, (WORKSPACE_STATUS_OWNER, SyncValue::Flag(true)))
        }
        _ => return None,
    };
    let row = first_rows(project)
        .into_iter()
        .find(|row| row.id == local.id)?;
    Some(SyncRecord {
        kind: local.kind,
        id: row.id,
        fields: [
            ("name", text(&row.name)),
            ("status_kind", text(&row.kind.to_string())),
            ("color", text(row.color.as_str())),
            ("position", text(&row.position.to_string())),
            ("default", SyncValue::Flag(true)),
            ("trashed", SyncValue::Flag(false)),
        ]
        .into_iter()
        .chain([owner])
        .map(|(name, value)| (name.to_owned(), value))
        .collect(),
        parts: Vec::new(),
    })
}

/// The four statuses a Project's first change gives it.
fn first_rows(project_id: Option<&str>) -> Vec<Row> {
    (1..)
        .zip(BUILT_IN.into_iter().take(4))
        .map(|(index, (kind, color))| Row {
            id: first_id(project_id, kind),
            name: kind.to_string(),
            kind,
            color,
            position: index * GAP,
            default: true,
        })
        .collect()
}

/// The Project's statuses, creating them first if this is its first change.
fn own_rows(
    connection: &Connection,
    project_id: Option<&str>,
    agent: Option<&str>,
) -> Result<Vec<Row>, Error> {
    if let Some(project_id) = project_id {
        projects::ensure_active_id(connection, project_id)?;
        if project_source(connection, project_id)? != ProjectStatusSource::Private {
            source_choice::copy_for_edit(connection, project_id, agent)?;
        }
    }
    let existing = rows(connection, project_id)?;
    if !existing.is_empty() {
        return Ok(existing);
    }
    // Their IDs are fixed. Two desktops can between them have deleted all four, so bring
    // the rows back where they are still there.
    let first = first_rows(project_id);
    for row in &first {
        insert(
            connection,
            project_id,
            row,
            "ON CONFLICT(id) DO UPDATE SET name = excluded.name, kind = excluded.kind,
                 color = excluded.color, position = excluded.position,
                 is_default = excluded.is_default, trashed = 0",
        )?;
    }
    Ok(first)
}

fn require_private_edit(connection: &Connection, project: Option<&str>) -> Result<(), Error> {
    if let Some(project) = project
        && project_source(connection, project)? != ProjectStatusSource::Private
    {
        return Err(Error::ProjectStatus(
            "choose this Project's own statuses first".into(),
        ));
    }
    Ok(())
}

fn position_at(
    connection: &Connection,
    project_id: Option<&str>,
    moving: &str,
    place: StatusPlace<'_>,
) -> Result<i64, Error> {
    let mut others = rows(connection, project_id)?;
    others.retain(|row| row.id != moving);
    let (name, after) = match place {
        StatusPlace::Before(name) => (name, false),
        StatusPlace::After(name) => (name, true),
    };
    let target = &source_choice::required_after_copy(&others, name, project_id)?.id;
    let index = others
        .iter()
        .position(|row| &row.id == target)
        .unwrap_or_default()
        + usize::from(after);
    let order: Vec<_> = others
        .iter()
        .map(|row| (row.id.as_str(), row.position))
        .collect();
    ordered_names::position_at(&order, index, |id, position| {
        connection
            .prepare_cached("UPDATE project_statuses SET position = ?1 WHERE id = ?2")?
            .execute(params![position, id])?;
        Ok(())
    })
}

/// Write the ID that tickets naming only `kind` show now, before something changes which
/// status that is.
fn pin(connection: &Connection, project_id: Option<&str>, kind: Status) -> Result<(), Error> {
    if let Some(shown) = default_of(connection, project_id, kind)? {
        let mut values: Vec<Value> = vec![shown.into()];
        let scope = crate::status_columns::owner_filter_sql(
            connection,
            project_id,
            "tickets",
            &mut values,
        )?;
        values.push(kind.to_string().into());
        connection
            .prepare_cached(&format!(
                "UPDATE tickets SET project_status_id = ?
              WHERE {scope} AND status = ? AND project_status_id IS NULL",
            ))?
            .execute(params_from_iter(values))?;
    }
    Ok(())
}

/// Mark the status that is the default of `kind`, so that reordering cannot change it.
fn keep_default(
    connection: &Connection,
    project_id: Option<&str>,
    kind: Status,
) -> Result<(), Error> {
    if let Some(id) = default_of(connection, project_id, kind)? {
        connection.execute(
            "UPDATE project_statuses SET is_default = 1 WHERE id = ?1",
            [id],
        )?;
    }
    Ok(())
}

fn has_external_tickets(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM external_ownership WHERE authority = 'external')",
        )?
        .query_row([], |row| row.get(0))?)
}

fn has_ticket_follows(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_follows)")?
        .query_row([], |row| row.get(0))?)
}

/// Move one pre-loaded ticket between two statuses of its Project, with all that a status
/// change brings. A ticket in Trash moves too. Avoids re-reading the ticket row (and body)
/// unless external status guarding applies, and returns the newly written status history number.
fn move_loaded_ticket(
    scope: &WriteScope<'_>,
    (ticket_id, reference, current_kind): (&str, &str, Status),
    (from, from_kind): (Option<&str>, Status),
    (to, to_kind): (Option<&str>, Status),
    agent: Option<&str>,
    has_external: bool,
    has_follows: bool,
) -> Result<i64, Error> {
    if has_external && to_kind != current_kind {
        let ticket = scope.ticket_even_if_trashed(reference)?;
        source::guard_change(scope, &ticket, None, None, to_kind)?;
    }
    let review = (to_kind == Status::InReview && from_kind != to_kind)
        .then(|| inbox::ReviewNotificationBoundary::capture(scope))
        .transpose()?;
    write(scope, ticket_id, to_kind, to, None, None)?;
    let (from_value, to_value) = (from_kind.to_string(), to_kind.to_string());
    match review {
        Some(review) => review.record(scope, ticket_id, &from_value, agent, (from, to)),
        None => history::record_status_with_context(
            scope,
            ticket_id,
            (&from_value, &to_value),
            (agent, None),
            (from, to),
            false,
            has_follows,
        ),
    }
}

/// A Project keeps a status of the kinds Todo and Done.
fn keep_one(
    connection: &Connection,
    project_id: Option<&str>,
    all: &[Row],
    row: &Row,
) -> Result<(), Error> {
    if matches!(row.kind, Status::Todo | Status::Done)
        && !all
            .iter()
            .any(|other| other.id != row.id && other.kind == row.kind)
    {
        return Err(Error::ProjectStatus(format!(
            "{} needs one {} status.",
            match project_id {
                Some(project_id) => projects::find(connection, project_id)?.name,
                None => "The Workspace".into(),
            },
            row.kind
        )));
    }
    Ok(())
}

/// Whether tickets of a deleted `row` need no new status: the built-in Canceled is always
/// there, so the last Canceled status of a Project leaves them with it.
fn falls_back(all: &[Row], row: &Row) -> bool {
    row.kind == Status::Canceled
        && all
            .iter()
            .all(|other| other.id == row.id || other.kind != row.kind)
}

/// Where the app suggests that tickets go: a status of the same kind, the default first,
/// else the one before it in the order, else the one after it. None when they need none.
fn suggested(all: &[Row], row: &Row) -> Option<ProjectStatusRef> {
    if falls_back(all, row) {
        return None;
    }
    let index = all.iter().position(|other| other.id == row.id)?;
    let others = || all.iter().filter(|other| other.id != row.id);
    others()
        .filter(|other| other.kind == row.kind)
        .min_by_key(|other| !other.default)
        .or_else(|| all[..index].last())
        .or_else(|| others().next())
        .map(Row::reference)
}

fn showing_filter(
    connection: &Connection,
    project_id: Option<&str>,
    row: &Row,
    has_own: bool,
) -> Result<(String, Vec<Value>), Error> {
    let mut values: Vec<Value> = Vec::new();
    if !has_own {
        // A preview can name a starter before it is stored.
        let scope = match project_id {
            Some(pid) => {
                values.push(pid.to_owned().into());
                "t.project_id = ?".to_owned()
            }
            None => crate::status_columns::owner_filter_sql(connection, None, "t", &mut values)?,
        };
        values.push(row.kind.to_string().into());
        return Ok((format!("{scope} AND t.status = ?"), values));
    }
    let scope = crate::status_columns::owner_filter_sql(connection, project_id, "t", &mut values)?;
    let is_default = default_of(connection, project_id, row.kind)?.as_deref() == Some(&row.id);
    if is_default {
        values.push(row.id.clone().into());
        values.push(row.kind.to_string().into());
        Ok((
            format!(
                "{scope} AND (t.project_status_id = ? OR (t.project_status_id IS NULL AND t.status = ?))"
            ),
            values,
        ))
    } else {
        values.push(row.id.clone().into());
        Ok((format!("{scope} AND t.project_status_id = ?"), values))
    }
}

/// The `(id, reference, status)` of tickets showing an owned status, those in Trash included.
fn showing_tickets(
    connection: &Connection,
    project_id: Option<&str>,
    row: &Row,
    has_own: bool,
) -> Result<Vec<(String, String, String)>, Error> {
    let (filter, values) = showing_filter(connection, project_id, row, has_own)?;
    Ok(connection
        .prepare_cached(&format!(
            "SELECT t.id, t.reference, t.status FROM tickets t
              WHERE {filter} ORDER BY t.number"
        ))?
        .query_map(params_from_iter(values), |ticket| {
            Ok((ticket.get(0)?, ticket.get(1)?, ticket.get(2)?))
        })?
        .collect::<Result<_, _>>()?)
}

fn status_impact(
    connection: &Connection,
    project_id: Option<&str>,
    row: &Row,
    has_own: bool,
    target: Option<ProjectStatusRef>,
) -> Result<StatusChangePreview, Error> {
    let (filter, values) = showing_filter(connection, project_id, row, has_own)?;
    let mut statement = connection.prepare_cached(&format!(
        "SELECT p.id, p.name, COUNT(*), COALESCE(SUM(CASE WHEN t.trashed != 0 THEN 1 ELSE 0 END), 0)
           FROM tickets t
           LEFT JOIN projects p ON p.id = t.project_id
          WHERE {filter}
          GROUP BY p.id
          ORDER BY p.id"
    ))?;
    let mut rows = statement.query(params_from_iter(values))?;
    let mut tickets = 0u64;
    let mut trashed_tickets = 0u64;
    let mut projects = Vec::new();
    while let Some(row) = rows.next()? {
        let project: Option<String> = row.get(0)?;
        let name: Option<String> = row.get(1)?;
        let count: u64 = row.get(2)?;
        let trashed: u64 = row.get(3)?;
        tickets += count;
        trashed_tickets += trashed;
        if let Some((id, name)) = project.zip(name) {
            projects.push(StatusImpactProject {
                id,
                name,
                tickets: count,
                trashed_tickets: trashed,
            });
        }
    }
    Ok(StatusChangePreview {
        tickets,
        trashed_tickets,
        automations: automations::enabled_using_status(connection, &row.id)?.len() as u64,
        target,
        projects,
    })
}

/// Move a status to another kind, and every ticket showing it with it.
fn change_kind(
    scope: &WriteScope<'_>,
    project_id: Option<&str>,
    row: &Row,
    kind: Status,
) -> Result<(), Error> {
    let others = rows(scope, project_id)?;
    let another = |wanted: Status| {
        others
            .iter()
            .any(|other| other.id != row.id && other.kind == wanted)
    };
    keep_one(scope, project_id, &others, row)?;
    if default_of(scope, project_id, row.kind)?.as_deref() == Some(&row.id) {
        pin(scope, project_id, row.kind)?;
    }
    scope.execute(
        "UPDATE project_statuses SET kind = ?1, is_default = ?2 WHERE id = ?3",
        params![kind.to_string(), !another(kind), row.id],
    )?;
    let tickets = scope
        .prepare_cached(
            "SELECT id, reference, status FROM tickets WHERE project_status_id = ?1 ORDER BY number",
        )?
        .query_map([&row.id], |ticket| {
            Ok((
                ticket.get::<_, String>(0)?,
                ticket.get::<_, String>(1)?,
                ticket.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if !tickets.is_empty() {
        let has_external = has_external_tickets(scope)?;
        let has_follows = has_ticket_follows(scope)?;
        let own_actor = events::actor(scope)?;
        events::set_actor(scope, Some(Acting::StatusSetup))?;
        {
            let _origin_cache = crate::provenance::OriginContextGuard::enter(scope);
            for (ticket_id, reference, current_status) in tickets {
                move_loaded_ticket(
                    scope,
                    (&ticket_id, &reference, current_status.parse()?),
                    (Some(&row.id), row.kind),
                    (Some(&row.id), kind),
                    None,
                    has_external,
                    has_follows,
                )?;
            }
        }
        events::set_actor(scope, own_actor)?;
    }
    keep_default(scope, project_id, row.kind)?;
    keep_default(scope, project_id, kind)
}

fn list(connection: &Connection, project_id: Option<&str>) -> Result<ProjectStatuses, Error> {
    if let Some(project_id) = project_id {
        projects::exists(connection, project_id)?;
    }
    let owner = owner_of(connection, project_id)?;
    let statuses_in_scope = rows(connection, owner.as_deref())?;
    let defaults: Vec<(Status, &str)> = Status::ALL
        .into_iter()
        .filter_map(|kind| {
            statuses_in_scope
                .iter()
                .filter(|row| row.kind == kind)
                .min_by_key(|row| (!row.default, row.position, row.id.as_str()))
                .map(|row| (kind, row.id.as_str()))
        })
        .collect();
    let default_for = |kind: Status| defaults.iter().find(|(k, _)| *k == kind).map(|(_, id)| *id);
    let counts = if let Some(project_id) = project_id {
        connection
            .prepare_cached(
                "SELECT t.project_status_id, t.status, COUNT(*) FROM tickets t
                  WHERE t.project_id = ?1 AND t.trashed = 0 GROUP BY t.status, t.project_status_id",
            )?
            .query_map([project_id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    } else {
        let mut values: Vec<Value> = Vec::new();
        let scope = crate::status_columns::owner_filter_sql(connection, None, "t", &mut values)?;
        connection
            .prepare_cached(&format!(
                "SELECT t.project_status_id, t.status, COUNT(*) FROM tickets t
                  WHERE {scope} AND t.trashed = 0 GROUP BY t.status, t.project_status_id",
            ))?
            .query_map(params_from_iter(values), |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut by_id: std::collections::HashMap<(&str, u8), u64> = std::collections::HashMap::new();
    let mut by_kind: Vec<(Status, u64)> = Vec::new();
    for (stored_id, status, count) in &counts {
        let Ok(kind) = status.parse::<Status>() else {
            continue;
        };
        match stored_id.as_deref().or_else(|| default_for(kind)) {
            Some(id) => *by_id.entry((id, kind as u8)).or_default() += count,
            None => {
                if let Some((_, total)) = by_kind.iter_mut().find(|(k, _)| *k == kind) {
                    *total += count;
                } else {
                    by_kind.push((kind, *count));
                }
            }
        }
    }
    let mut statuses = Vec::new();
    for row in &statuses_in_scope {
        statuses.push(ProjectStatus {
            id: Some(row.id.clone()),
            name: row.name.clone(),
            kind: row.kind,
            color: row.color,
            default: default_for(row.kind) == Some(row.id.as_str()),
            tickets: by_id
                .get(&(row.id.as_str(), row.kind as u8))
                .copied()
                .unwrap_or(0),
        });
    }
    for (kind, color) in BUILT_IN {
        if default_for(kind).is_none() {
            let tickets = by_kind
                .iter()
                .find(|(k, _)| *k == kind)
                .map_or(0, |(_, total)| *total);
            statuses.push(ProjectStatus {
                id: None,
                name: kind.to_string(),
                kind,
                color,
                default: true,
                tickets,
            });
        }
    }
    Ok(ProjectStatuses {
        own: owner.as_deref() == project_id && !statuses_in_scope.is_empty(),
        statuses,
    })
}

impl Workspace {
    /// The status a ticket takes when it returns to an earlier one of `kind`: see
    /// [`carried`]. Empty when its Project has none of that kind.
    pub fn carried_project_status(
        &self,
        reference: &str,
        earlier: &str,
        kind: Status,
    ) -> Result<Option<String>, Error> {
        let project = self.show_ticket(reference)?.project_id;
        carried(&self.connection, Some(earlier), project.as_deref(), kind)
    }

    /// The statuses a Project uses, in order.
    pub fn project_statuses(&self, project_id: &str) -> Result<ProjectStatuses, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            list(connection, Some(project_id))
        })
    }

    /// The shared statuses, with counts across all tickets that use them.
    pub fn workspace_statuses(&self) -> Result<ProjectStatuses, Error> {
        crate::read_scope::run(&self.connection, |connection| list(connection, None))
    }

    /// Add a status at the end of the order, or beside another one.
    pub fn add_project_status(
        &mut self,
        project_id: &str,
        name: &str,
        kind: Status,
        color: TicketTagColor,
        place: Option<StatusPlace<'_>>,
    ) -> Result<ProjectStatuses, Error> {
        self.add_status(Some(project_id), name, kind, color, place)
    }

    /// Add a Workspace status at the end or beside another.
    pub fn add_workspace_status(
        &mut self,
        name: &str,
        kind: Status,
        color: TicketTagColor,
        place: Option<StatusPlace<'_>>,
    ) -> Result<ProjectStatuses, Error> {
        self.add_status(None, name, kind, color, place)
    }

    fn add_status(
        &mut self,
        project_id: Option<&str>,
        name: &str,
        kind: Status,
        color: TicketTagColor,
        place: Option<StatusPlace<'_>>,
    ) -> Result<ProjectStatuses, Error> {
        write_scope::run(&self.connection, |scope| {
            valid_kind(kind)?;
            let existing = own_rows(scope, project_id, None)?;
            let id = Uuid::new_v4().to_string();
            let name = valid_name(&existing, &id, name, kind, project_id)?;
            let position = match place {
                Some(place) => position_at(scope, project_id, &id, place)?,
                None => existing.iter().map(|row| row.position).max().unwrap_or(0) + GAP,
            };
            insert(
                scope,
                project_id,
                &Row {
                    default: existing.iter().all(|row| row.kind != kind),
                    id,
                    name,
                    kind,
                    color,
                    position,
                },
                "",
            )?;
            list(scope, project_id)
        })
    }

    /// Rename, color, or change the kind of a status, or make it its kind's default.
    pub fn edit_project_status(
        &mut self,
        project_id: &str,
        status: &str,
        edit: ProjectStatusEdit,
    ) -> Result<ProjectStatuses, Error> {
        self.edit_status(Some(project_id), status, edit)
    }

    /// Change a Workspace status.
    pub fn edit_workspace_status(
        &mut self,
        status: &str,
        edit: ProjectStatusEdit,
    ) -> Result<ProjectStatuses, Error> {
        self.edit_status(None, status, edit)
    }

    /// Recheck a kind change against the preview while holding the write lock.
    pub fn edit_workspace_status_if_unchanged(
        &mut self,
        status: &str,
        edit: ProjectStatusEdit,
        expected: Option<&StatusChangePreview>,
    ) -> Result<StatusChange<ProjectStatuses>, Error> {
        self.in_immediate_write(|workspace| {
            if edit.kind.is_some() {
                let current = workspace.preview_workspace_status_edit(status, &edit)?;
                if Some(&current) != expected {
                    return Ok(StatusChange::Changed(current));
                }
            }
            workspace
                .edit_workspace_status(status, edit)
                .map(StatusChange::Applied)
        })
    }

    fn edit_status(
        &mut self,
        project_id: Option<&str>,
        status: &str,
        edit: ProjectStatusEdit,
    ) -> Result<ProjectStatuses, Error> {
        write_scope::run(&self.connection, |scope| {
            let existing = own_rows(scope, project_id, None)?;
            let row = source_choice::required_after_copy(&existing, status, project_id)?;
            let (kind, name) = edit_values(&existing, row, &edit, project_id)?;
            if kind != row.kind {
                crate::workflows::outcomes::guard_review_steps(scope, None, &[&row.id])?;
            }
            scope.execute(
                "UPDATE project_statuses SET name = ?1, color = ?2 WHERE id = ?3",
                params![name, edit.color.unwrap_or(row.color).as_str(), row.id],
            )?;
            if kind != row.kind {
                change_kind(scope, project_id, row, kind)?;
            }
            if edit.default {
                if default_of(scope, project_id, kind)?.as_deref() != Some(&row.id) {
                    pin(scope, project_id, kind)?;
                }
                scope.execute(
                    "UPDATE project_statuses SET is_default = (id = ?1)
                      WHERE project_id IS ?2 AND kind = ?3 AND trashed = 0",
                    params![row.id, project_id, kind.to_string()],
                )?;
            }
            list(scope, project_id)
        })
    }

    /// How many tickets a deletion would move, and where to suggest they go.
    pub fn project_status_removal(
        &self,
        project_id: &str,
        status: &str,
    ) -> Result<ProjectStatusRemovalPreview, Error> {
        let preview = self.status_removal(Some(project_id), status, None)?;
        Ok(ProjectStatusRemovalPreview {
            tickets: preview.tickets,
            automations: preview.automations,
            suggested: preview.target,
        })
    }

    /// Preview deleting a Workspace status, including tickets in Trash.
    pub fn preview_workspace_status_delete(
        &self,
        status: &str,
        to: Option<&str>,
    ) -> Result<StatusChangePreview, Error> {
        self.status_removal(None, status, to)
    }

    fn status_removal(
        &self,
        project_id: Option<&str>,
        status: &str,
        to: Option<&str>,
    ) -> Result<StatusChangePreview, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            if let Some(project_id) = project_id {
                projects::find(connection, project_id)?;
                if project_source(connection, project_id)? != ProjectStatusSource::Private {
                    return source_choice::preview_copy_removal(connection, project_id, status);
                }
            }
            let mut all = rows(connection, project_id)?;
            let has_own = !all.is_empty();
            if !has_own {
                all = first_rows(project_id);
            }
            let row = required(&all, status, project_id)?;
            keep_one(connection, project_id, &all, row)?;
            let target = match to {
                Some(to) => {
                    let others: Vec<_> = all
                        .iter()
                        .filter(|other| other.id != row.id)
                        .cloned()
                        .collect();
                    Some(required(&others, to, project_id)?.reference())
                }
                None => suggested(&all, row),
            };
            status_impact(connection, project_id, row, has_own, target)
        })
    }

    /// Preview changing the kind of a Workspace status, including tickets in Trash.
    pub fn preview_workspace_status_edit(
        &self,
        status: &str,
        edit: &ProjectStatusEdit,
    ) -> Result<StatusChangePreview, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut all = rows(connection, None)?;
            let has_own = !all.is_empty();
            if !has_own {
                all = first_rows(None);
            }
            let row = required(&all, status, None)?;
            let (kind, name) = edit_values(&all, row, edit, None)?;
            let target = Some(ProjectStatusRef {
                id: row.id.clone(),
                name,
                color: edit.color.unwrap_or(row.color),
            });
            if kind == row.kind {
                return Ok(StatusChangePreview {
                    tickets: 0,
                    trashed_tickets: 0,
                    automations: 0,
                    target,
                    projects: Vec::new(),
                });
            }
            keep_one(connection, None, &all, row)?;
            status_impact(connection, None, row, has_own, target)
        })
    }

    /// Delete a status and move every ticket showing it to `to`, in one step. The status
    /// stays as a trashed row, so that history can still name it.
    pub fn delete_project_status(
        &mut self,
        project_id: &str,
        status: &str,
        to: Option<&str>,
        agent: Option<&str>,
    ) -> Result<RemovedProjectStatus, Error> {
        self.delete_status(Some(project_id), status, to, agent)
    }

    /// Delete a Workspace status and move its tickets in one step.
    pub fn delete_workspace_status(
        &mut self,
        status: &str,
        to: Option<&str>,
        agent: Option<&str>,
    ) -> Result<RemovedProjectStatus, Error> {
        self.delete_status(None, status, to, agent)
    }

    /// Confirm the target and all affected Projects again before moving tickets.
    pub fn delete_workspace_status_if_unchanged(
        &mut self,
        status: &str,
        to: Option<&str>,
        expected: &StatusChangePreview,
    ) -> Result<StatusChange<RemovedProjectStatus>, Error> {
        self.in_immediate_write(|workspace| {
            let current = workspace.preview_workspace_status_delete(status, to)?;
            if &current != expected {
                return Ok(StatusChange::Changed(current));
            }
            workspace
                .delete_workspace_status(status, to, None)
                .map(StatusChange::Applied)
        })
    }

    fn delete_status(
        &mut self,
        project_id: Option<&str>,
        status: &str,
        to: Option<&str>,
        agent: Option<&str>,
    ) -> Result<RemovedProjectStatus, Error> {
        write_scope::run(&self.connection, |scope| {
            let existing = own_rows(scope, project_id, agent)?;
            let row = source_choice::required_after_copy(&existing, status, project_id)?;
            crate::workflows::outcomes::guard_review_steps(scope, agent, &[&row.id])?;
            keep_one(scope, project_id, &existing, row)?;
            let others: Vec<_> = existing
                .iter()
                .filter(|other| other.id != row.id)
                .cloned()
                .collect();
            let target = to
                .map(|to| source_choice::required_after_copy(&others, to, project_id))
                .transpose()?;
            let moving = showing_tickets(scope, project_id, row, true)?;
            keep_default(scope, project_id, row.kind)?;
            let switched_off = automations::enabled_using_status(scope, &row.id)?;
            // Only the last Canceled status may go without a target.
            if target.is_none() && !moving.is_empty() && !falls_back(&existing, row) {
                return Err(Error::ProjectStatus(format!(
                    "{} has {} ticket{}; name the status they move to, for example '{}'",
                    row.name,
                    moving.len(),
                    if moving.len() == 1 { "" } else { "s" },
                    suggested(&existing, row).map_or_else(String::new, |status| status.name)
                )));
            }
            for automation in &switched_off {
                automations::switch_off(scope, automation)?;
            }
            // A ticket that names only its kind shows the default. Write this one down, so
            // that its move counts as a change, then delete, so that no other one shows it.
            if default_of(scope, project_id, row.kind)?.as_deref() == Some(row.id.as_str()) {
                pin(scope, project_id, row.kind)?;
            }
            scope.execute(
                "UPDATE project_statuses SET trashed = 1 WHERE id = ?1",
                [&row.id],
            )?;
            let outcomes_before = match target {
                Some(target) => {
                    let steps: Vec<_> = others.iter().map(|other| other.id.as_str()).collect();
                    crate::workflows::outcomes::retarget(scope, agent, &steps, &row.id, &target.id)?
                }
                None => Vec::new(),
            };
            let to = match target {
                Some(target) => (Some(target.id.as_str()), target.kind),
                None => (None, row.kind),
            };
            let mut tickets = Vec::with_capacity(moving.len());
            if !moving.is_empty() {
                let has_external = has_external_tickets(scope)?;
                let has_follows = has_ticket_follows(scope)?;
                let own_actor = events::actor(scope)?;
                events::set_actor(scope, Some(Acting::StatusSetup))?;
                {
                    let _origin_cache = crate::provenance::OriginContextGuard::enter(scope);
                    let from = (Some(row.id.as_str()), row.kind);
                    for (ticket_id, reference, current_status) in moving {
                        let history_number = move_loaded_ticket(
                            scope,
                            (&ticket_id, &reference, current_status.parse()?),
                            from,
                            to,
                            agent,
                            has_external,
                            has_follows,
                        )?;
                        tickets.push(RemovedStatusTicket {
                            reference,
                            history_number,
                        });
                    }
                }
                events::set_actor(scope, own_actor)?;
            }
            keep_default(scope, project_id, row.kind)?;
            Ok(RemovedProjectStatus {
                project_id: project_id.unwrap_or_default().to_owned(),
                status: row.reference(),
                target: target.map(Row::reference),
                tickets,
                previous_order: existing.iter().map(|row| row.id.clone()).collect(),
                switched_off,
                outcomes_before,
            })
        })
    }

    /// Restore a deleted status with its place and default mark, and move back each
    /// ticket whose status nobody changed since. Returns the references of the others.
    pub fn undo_project_status_removal(
        &mut self,
        removal: &RemovedProjectStatus,
    ) -> Result<Vec<String>, Error> {
        self.undo_status_removal(Some(&removal.project_id), removal)
    }

    /// Restore a deleted Workspace status using its removal receipt.
    pub fn undo_workspace_status_removal(
        &mut self,
        removal: &RemovedProjectStatus,
    ) -> Result<Vec<String>, Error> {
        if !removal.project_id.is_empty() {
            return Err(Error::ProjectStatus(
                "this removal belongs to a Project".into(),
            ));
        }
        self.undo_status_removal(None, removal)
    }

    fn undo_status_removal(
        &mut self,
        project_id: Option<&str>,
        removal: &RemovedProjectStatus,
    ) -> Result<Vec<String>, Error> {
        struct UndoCandidate {
            ticket_id: String,
            reference: String,
            status: String,
            project_status_id: Option<String>,
            latest_history_number: i64,
        }
        let id = removal.status.id.as_str();
        write_scope::run(&self.connection, |scope| {
            if let Some(target) = &removal.target {
                crate::workflows::outcomes::restore_targets(
                    scope,
                    &removal.outcomes_before,
                    id,
                    &target.id,
                )?;
            }
            if let Some(project_id) = project_id {
                projects::ensure_active_id(scope, project_id)?;
            }
            require_private_edit(scope, project_id)?;
            let (name, kind, default): (String, String, bool) = scope
                .query_row(
                    "SELECT name, kind, is_default FROM project_statuses
                      WHERE id = ?1 AND project_id IS ?2 AND trashed = 1",
                    params![id, project_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| {
                    Error::ProjectStatus("this status is no longer there to restore".into())
                })?;
            let kind: Status = kind.parse()?;
            let existing = rows(scope, project_id)?;
            let lower = name.to_lowercase();
            if existing.iter().any(|row| row.name.to_lowercase() == lower) {
                return Err(Error::ProjectStatus(format!(
                    "another status is now named '{name}'; rename it, then restore this one"
                )));
            }
            // After the closest status that came before it, else before the next one.
            let order = &removal.previous_order;
            let index = order.iter().position(|other| other == id).unwrap_or(0);
            let (before, after) = order.split_at(index);
            let there = |other: &&String| existing.iter().any(|row| row.id == **other);
            let place = before
                .iter()
                .rev()
                .find(there)
                .map(|other| StatusPlace::After(other))
                .or_else(|| {
                    after
                        .iter()
                        .find(there)
                        .map(|other| StatusPlace::Before(other))
                });
            if let Some(place) = place {
                let position = position_at(scope, project_id, id, place)?;
                scope.execute(
                    "UPDATE project_statuses SET position = ?1 WHERE id = ?2",
                    params![position, id],
                )?;
            }
            // What a ticket that names only the kind shows now.
            let unnamed = default_of(scope, project_id, kind)?;
            scope.execute(
                "UPDATE project_statuses SET trashed = 0, is_default = 0 WHERE id = ?1",
                [id],
            )?;
            let mut skipped = Vec::new();
            if !removal.tickets.is_empty() {
                // Batch-read all candidate receipts and their latest status-change numbers.
                let numbers: Vec<i64> = removal
                    .tickets
                    .iter()
                    .map(|ticket| ticket.history_number)
                    .collect();
                let numbers_json = serde_json::to_string(&numbers)?;
                let mut values: Vec<Value> = vec![numbers_json.into(), id.to_owned().into()];
                let scope_cond =
                    crate::status_columns::owner_filter_sql(scope, project_id, "t", &mut values)?;
                let mut candidates: std::collections::HashMap<i64, UndoCandidate> = scope
                    .prepare_cached(&format!(
                        "SELECT h.number, t.id, t.reference, t.status, t.project_status_id,
                                (SELECT COALESCE(MAX(h2.number), 0) FROM ticket_history h2
                                  WHERE h2.ticket_id = t.id AND h2.kind = 'status')
                           FROM json_each(?) j
                           JOIN ticket_history h ON h.number = j.value
                           JOIN tickets t ON t.id = h.ticket_id
                          WHERE h.from_status_id = ?
                            AND {scope_cond}
                            AND t.project_status_id IS h.to_status_id",
                    ))?
                    .query_map(params_from_iter(values), |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            UndoCandidate {
                                ticket_id: row.get(1)?,
                                reference: row.get(2)?,
                                status: row.get(3)?,
                                project_status_id: row.get(4)?,
                                latest_history_number: row.get(5)?,
                            },
                        ))
                    })?
                    .collect::<Result<_, _>>()?;
                let has_external = has_external_tickets(scope)?;
                let has_follows = has_ticket_follows(scope)?;
                let own_actor = events::actor(scope)?;
                events::set_actor(scope, Some(Acting::StatusSetup))?;
                {
                    let _origin_cache = crate::provenance::OriginContextGuard::enter(scope);
                    for ticket in &removal.tickets {
                        let Some(candidate) = candidates.remove(&ticket.history_number) else {
                            skipped.push(ticket.reference.clone());
                            continue;
                        };
                        if candidate.latest_history_number != ticket.history_number {
                            skipped.push(candidate.reference);
                            continue;
                        }
                        let current_kind: Status = candidate.status.parse()?;
                        match move_loaded_ticket(
                            scope,
                            (&candidate.ticket_id, &candidate.reference, current_kind),
                            (
                                candidate
                                    .project_status_id
                                    .as_deref()
                                    .or(unnamed.as_deref()),
                                current_kind,
                            ),
                            (Some(id), kind),
                            None,
                            has_external,
                            has_follows,
                        ) {
                            Ok(_) => {}
                            // Its source decides the status now.
                            Err(Error::ExternalStatus { .. }) => skipped.push(candidate.reference),
                            Err(error) => return Err(error),
                        }
                    }
                }
                events::set_actor(scope, own_actor)?;
            }
            if default {
                // Tickets naming only the kind stay where they are.
                pin(scope, project_id, kind)?;
                scope.execute(
                    "UPDATE project_statuses SET is_default = (id = ?1) WHERE project_id IS ?2 AND kind = ?3",
                    params![id, project_id, kind.to_string()],
                )?;
            }
            for automation in &removal.switched_off {
                automations::switch_on_again(scope, automation)?;
            }
            Ok(skipped)
        })
    }

    /// Put a status before or after another one.
    pub fn move_project_status(
        &mut self,
        project_id: &str,
        status: &str,
        place: StatusPlace<'_>,
    ) -> Result<ProjectStatuses, Error> {
        self.move_status(Some(project_id), status, place)
    }

    /// Put a Workspace status before or after another.
    pub fn move_workspace_status(
        &mut self,
        status: &str,
        place: StatusPlace<'_>,
    ) -> Result<ProjectStatuses, Error> {
        self.move_status(None, status, place)
    }

    fn move_status(
        &mut self,
        project_id: Option<&str>,
        status: &str,
        place: StatusPlace<'_>,
    ) -> Result<ProjectStatuses, Error> {
        write_scope::run(&self.connection, |scope| {
            let existing = own_rows(scope, project_id, None)?;
            let id = source_choice::required_after_copy(&existing, status, project_id)?
                .id
                .clone();
            let position = position_at(scope, project_id, &id, place)?;
            scope.execute(
                "UPDATE project_statuses SET position = ?1 WHERE id = ?2",
                params![position, id],
            )?;
            list(scope, project_id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_workspaces_give_one_project_the_same_first_statuses() {
        let ids = || {
            let dir = tempfile::tempdir().unwrap();
            let mut ws = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
            // Sync gives a Project the same ID on every desktop.
            ws.connection
                .execute(
                    "INSERT INTO projects (id, name, path) VALUES ('press-kit', 'Press kit', '')",
                    [],
                )
                .unwrap();
            let listed = ws
                .add_project_status(
                    "press-kit",
                    "Drafting",
                    Status::InProgress,
                    TicketTagColor::Teal,
                    None,
                )
                .unwrap();
            listed
                .statuses
                .into_iter()
                .filter(|status| status.name != "Drafting")
                .filter_map(|status| status.id)
                .collect::<Vec<_>>()
        };
        let first = ids();
        assert_eq!(first.len(), 4);
        assert_eq!(first, ids());
    }

    #[test]
    fn the_database_refuses_a_kind_and_status_that_disagree() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
        let project = ws
            .create_project("Press kit", dir.path().to_str().unwrap())
            .unwrap();
        ws.add_project_status(
            &project.id,
            "Drafting",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
        let ticket = ws
            .create_ticket_in_project("Film the reel", Some(&project.id))
            .unwrap();
        for sql in [
            "UPDATE tickets SET status = 'Done' WHERE id = ?1",
            "UPDATE tickets SET project_id = NULL WHERE id = ?1",
            "UPDATE tickets SET project_status_id = 'unknown' WHERE id = ?1",
        ] {
            let error = ws.connection.execute(sql, [&ticket.id]).unwrap_err();
            assert!(error.to_string().contains("must agree"), "{sql}: {error}");
        }
    }
}
