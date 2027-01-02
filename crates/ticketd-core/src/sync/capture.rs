//! Change capture: every write to synced content marks its owning record dirty
//! in the writing transaction, whichever process made the write.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "sync_capture",
        "device-local Workspace sync state",
        Unchanged,
    ),
    Table::omitted("sync_dirty", "device-local Workspace sync state", Unchanged),
]);

use rusqlite::{Connection, params, types::FromSql};
use serde::{Deserialize, Serialize};

use crate::{Error, Workspace};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The kinds of record that are synced as a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    TicketTagLayout,
    TicketTagAppearance,
    AttachmentTags,
    Artifact,
    Ticket,
    Document,
    Board,
    Note,
    WorkspaceInstructions,
    Plan,
    PlanReview,
    Project,
    ProjectStatus,
    Workflow,
    TicketType,
    Attachment,
    Automation,
    AutomationAgent,
    AgentMemory,
    TicketField,
    TicketFieldOption,
    ProjectField,
    RecordOrigin,
    Discussion,
    TodayTodo,
    TodayTick,
    ReviewDecision,
}

impl RecordKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::TicketTagLayout => "ticket_tag_layout",
            Self::TicketTagAppearance => "ticket_tag_appearance",
            Self::AttachmentTags => "attachment_tags",
            Self::Artifact => "artifact",
            Self::Document => "document",
            Self::Board => "board",
            Self::Note => "note",
            Self::WorkspaceInstructions => "workspace_instructions",
            Self::Plan => "plan",
            Self::Project => "project",
            Self::ProjectStatus => "project_status",
            Self::TicketType => "ticket_type",
            Self::Workflow => "workflow",
            Self::Attachment => "attachment",
            Self::Automation => "automation",
            Self::AutomationAgent => "automation_agent",
            Self::AgentMemory => "agent_memory",
            Self::TicketField => "ticket_field",
            Self::TicketFieldOption => "ticket_field_option",
            Self::ProjectField => "project_field",
            Self::RecordOrigin => "record_origin",
            Self::Discussion => "discussion",
            Self::TodayTodo => "today_todo",
            Self::TodayTick => "today_tick",
            Self::ReviewDecision => "review_decision",
            Self::PlanReview => "plan_review",
        }
    }
}

impl FromSql for RecordKind {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match value.as_str()? {
            "ticket" => Ok(Self::Ticket),
            "ticket_tag_layout" => Ok(Self::TicketTagLayout),
            "ticket_tag_appearance" => Ok(Self::TicketTagAppearance),
            "attachment_tags" => Ok(Self::AttachmentTags),
            "artifact" => Ok(Self::Artifact),
            "document" => Ok(Self::Document),
            "board" => Ok(Self::Board),
            "note" => Ok(Self::Note),
            "workspace_instructions" => Ok(Self::WorkspaceInstructions),
            "plan" => Ok(Self::Plan),
            "project" => Ok(Self::Project),
            "attachment" => Ok(Self::Attachment),
            "automation" => Ok(Self::Automation),
            "automation_agent" => Ok(Self::AutomationAgent),
            "agent_memory" => Ok(Self::AgentMemory),
            "project_status" => Ok(Self::ProjectStatus),
            "ticket_type" => Ok(Self::TicketType),
            "workflow" => Ok(Self::Workflow),
            "ticket_field" => Ok(Self::TicketField),
            "ticket_field_option" => Ok(Self::TicketFieldOption),
            "project_field" => Ok(Self::ProjectField),
            "record_origin" => Ok(Self::RecordOrigin),
            "discussion" => Ok(Self::Discussion),
            "today_todo" => Ok(Self::TodayTodo),
            "today_tick" => Ok(Self::TodayTick),
            "review_decision" => Ok(Self::ReviewDecision),
            "plan_review" => Ok(Self::PlanReview),
            _ => Err(rusqlite::types::FromSqlError::InvalidType),
        }
    }
}

/// A record changed locally since it was last uploaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirtyRecord {
    pub kind: RecordKind,
    /// The record's GUID.
    pub id: String,
    /// Moves every time the record is marked again; `clear_dirty` checks it.
    pub mark: i64,
}

use RecordKind::{
    Attachment, Automation, AutomationAgent, Board, Discussion, Document, Note, Plan, Project,
    Ticket, WorkspaceInstructions,
};

/// Each table holding synced content, the record that owns a row, and the
/// column holding that record's GUID. A relationship belongs to one record only:
/// `blocked_by` to the blocked ticket, `parent` to the child, a tag to its record.
///
/// Left out on purpose: device-local tables (inbox, checkouts, upload queues,
/// credentials, whether an Automation is on), indexes derived from bodies, the
/// bare `tags` vocabulary, and what a tracker refresh rewrites (`source_sync`,
/// `source_conversation`).
const CAPTURED: [(&str, RecordKind, &str); 36] = [
    ("tickets", Ticket, "id"),
    ("activities", Ticket, "ticket_id"),
    ("evidence", Ticket, "ticket_id"),
    ("ticket_tags", Ticket, "ticket_id"),
    ("dependencies", Ticket, "dependent_id"),
    ("ticket_parents", Ticket, "child_id"),
    ("contextual_relationships", Ticket, "source_id"),
    ("ticket_follows", Ticket, "ticket_id"),
    ("ticket_reminders", Ticket, "ticket_id"),
    ("ticket_attachments", Ticket, "ticket_id"),
    ("ticket_documents", Ticket, "ticket_id"),
    ("duplicate_tickets", Ticket, "source_id"),
    ("external_identities", Ticket, "ticket_id"),
    ("external_ownership", Ticket, "ticket_id"),
    ("documents", Document, "id"),
    ("workspace_instructions", WorkspaceInstructions, "id"),
    ("document_tags", Document, "document_id"),
    ("document_pins", Document, "document_id"),
    ("boards", Board, "id"),
    ("notes", Note, "id"),
    ("note_tags", Note, "note_id"),
    ("note_links", Note, "note_id"),
    ("plans", Plan, "id"),
    ("plan_documents", Plan, "plan_id"),
    ("plan_updates", Plan, "plan_id"),
    ("plan_evidence", Plan, "plan_id"),
    ("plan_events", Plan, "plan_id"),
    ("plan_attachments", Plan, "plan_id"),
    ("projects", Project, "id"),
    ("attachments", Attachment, "id"),
    ("automations", Automation, "id"),
    ("automation_agents", AutomationAgent, "id"),
    ("discussions", Discussion, "id"),
    ("discussion_entries", Discussion, "discussion_id"),
    ("discussion_file_anchors", Discussion, "discussion_id"),
    ("discussion_outcomes", Discussion, "discussion_id"),
];

/// Safe to run again after a later migration rebuilds a captured table.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    if let Some(already_ready) = crate::format::defer_sync_capture_tables_ready(connection)? {
        if !already_ready {
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS sync_dirty (kind TEXT NOT NULL, id TEXT NOT NULL, mark INTEGER NOT NULL, PRIMARY KEY(kind, id));
                 CREATE TABLE IF NOT EXISTS sync_capture (id INTEGER PRIMARY KEY CHECK (id = 1), applying INTEGER NOT NULL, marks INTEGER NOT NULL, origin TEXT);
                 INSERT OR IGNORE INTO sync_capture (id, applying, marks) VALUES (1, 0, 0);",
            )?;
        }
        crate::format::defer_sync_capture_migrate(connection)?;
        return Ok(());
    }
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_dirty (kind TEXT NOT NULL, id TEXT NOT NULL, mark INTEGER NOT NULL, PRIMARY KEY(kind, id));
         CREATE TABLE IF NOT EXISTS sync_capture (id INTEGER PRIMARY KEY CHECK (id = 1), applying INTEGER NOT NULL, marks INTEGER NOT NULL, origin TEXT);
         INSERT OR IGNORE INTO sync_capture (id, applying, marks) VALUES (1, 0, 0);",
    )?;
    let mut existing_tables = std::collections::HashSet::new();
    let mut existing_triggers = std::collections::HashSet::new();
    {
        let mut statement = connection
            .prepare("SELECT type, name FROM sqlite_master WHERE type IN ('table', 'trigger')")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            let name: String = row.get(1)?;
            if kind == "table" {
                existing_tables.insert(name);
            } else {
                existing_triggers.insert(name);
            }
        }
    }
    let mut sql = String::new();
    for (table, kind, owner) in CAPTURED {
        // A table of a later format version gets its triggers when that version
        // runs this again.
        if !existing_tables.contains(table) {
            continue;
        }
        if existing_triggers.contains(&format!("sync_capture_{table}_insert"))
            && existing_triggers.contains(&format!("sync_capture_{table}_update"))
            && existing_triggers.contains(&format!("sync_capture_{table}_delete"))
        {
            continue;
        }
        append_capture_table_sql(&mut sql, table, kind, owner);
    }
    if !sql.is_empty() {
        connection.execute_batch(&sql)?;
    }
    Ok(())
}

fn append_capture_table_sql(sql: &mut String, table: &str, kind: RecordKind, owner: &str) {
    use std::fmt::Write;
    let kind = kind.as_str();
    // An upsert, not INSERT OR REPLACE: a conflict clause on the statement that
    // fired the trigger (INSERT OR IGNORE INTO ticket_tags) would override it.
    let (old, new) = (mark(kind, "OLD", owner), mark(kind, "NEW", owner));
    // Delivering a due reminder is this device's inbox state, not a change to the reminder.
    let update = if table == "ticket_reminders" {
        "UPDATE OF due_at"
    } else {
        "UPDATE"
    };
    // Legacy review cycles use a ticket GUID plus a local history number.
    let (new_filter, old_filter) = if table == "inbox_review_decisions" {
        (" AND length(NEW.id) = 36", " AND length(OLD.id) = 36")
    } else {
        ("", "")
    };
    let _ = writeln!(
        sql,
        "CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_insert AFTER INSERT ON \"{table}\"
             WHEN (SELECT applying FROM sync_capture) = 0{new_filter} BEGIN {new} END;
         CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_update AFTER {update} ON \"{table}\"
             WHEN (SELECT applying FROM sync_capture) = 0{new_filter} BEGIN {old}{new} END;
         CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_delete AFTER DELETE ON \"{table}\"
             WHEN (SELECT applying FROM sync_capture) = 0{old_filter} BEGIN {old} END;"
    );
}

fn append_capture_table_insert_delete_sql(
    sql: &mut String,
    table: &str,
    kind: RecordKind,
    owner: &str,
) {
    use std::fmt::Write;
    let kind = kind.as_str();
    let (old, new) = (mark(kind, "OLD", owner), mark(kind, "NEW", owner));
    let _ = writeln!(
        sql,
        "CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_insert AFTER INSERT ON \"{table}\"
             WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {new} END;
         CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_delete AFTER DELETE ON \"{table}\"
             WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {old} END;"
    );
}

/// The triggers that mark the record owning a row of `table` dirty. A named migration that
/// adds a synced table calls this for it.
pub(crate) fn capture_table(
    connection: &Connection,
    table: &str,
    kind: RecordKind,
    owner: &str,
) -> Result<(), Error> {
    let mut sql = String::new();
    append_capture_table_sql(&mut sql, table, kind, owner);
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, table, &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

/// Acceptances name their Artifact only through the version, and are only ever added.
pub(crate) fn capture_artifact_acceptances(connection: &Connection) -> Result<(), Error> {
    let kind = RecordKind::Artifact.as_str();
    let sql = format!(
        "CREATE TRIGGER sync_capture_artifact_acceptances_insert AFTER INSERT ON artifact_acceptances
         WHEN (SELECT applying FROM sync_capture) = 0
         BEGIN
           UPDATE sync_capture SET marks = marks + 1;
           INSERT INTO sync_dirty (kind, id, mark) VALUES ('{kind}',
             (SELECT artifact_id FROM artifact_versions WHERE id = NEW.version_id),
             (SELECT marks FROM sync_capture))
           ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
         END;"
    );
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, "artifact_acceptances", &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

/// Statements that mark the record owning `row` (`NEW` or `OLD`) dirty.
fn mark(kind: &str, row: &str, owner: &str) -> String {
    format!(
        "UPDATE sync_capture SET marks = marks + 1;
         INSERT INTO sync_dirty (kind, id, mark) VALUES ('{kind}', {row}.{owner}, (SELECT marks FROM sync_capture))
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;"
    )
}

/// Memories are never deleted: a forgotten one stays as a record without its text.
pub(crate) fn migrate_agent_memory_capture(connection: &Connection) -> Result<(), Error> {
    let kind = RecordKind::AgentMemory.as_str();
    let (old, new) = (mark(kind, "OLD", "id"), mark(kind, "NEW", "id"));
    let sql = format!(
        "CREATE TRIGGER IF NOT EXISTS sync_capture_agent_memories_insert AFTER INSERT ON agent_memories
         WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {new} END;
         CREATE TRIGGER IF NOT EXISTS sync_capture_agent_memories_update AFTER UPDATE ON agent_memories
         WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {old}{new} END;"
    );
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, "agent_memories", &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

/// Statuses are never deleted: a deleted one stays as a trashed row.
pub(crate) fn migrate_project_status_capture(connection: &Connection) -> Result<(), Error> {
    let kind = RecordKind::ProjectStatus.as_str();
    let (old, new) = (mark(kind, "OLD", "id"), mark(kind, "NEW", "id"));
    let sql = format!(
        "CREATE TRIGGER IF NOT EXISTS sync_capture_project_statuses_insert AFTER INSERT ON project_statuses
         WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {new} END;
         CREATE TRIGGER IF NOT EXISTS sync_capture_project_statuses_update AFTER UPDATE ON project_statuses
         WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {old}{new} END;"
    );
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, "project_statuses", &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

/// Type definitions travel separately. Only the explicit choice on a ticket travels.
pub(crate) fn migrate_workflow_capture(connection: &Connection) -> Result<(), Error> {
    if !crate::format::defer_fresh_triggers_active_on(connection)? {
        super::engine::adopt_workflow_type_choices(connection)?;
    }
    migrate_unchanged_tickets(connection)?;
    capture_ticket_types(connection)
}

pub(crate) fn capture_ticket_types(connection: &Connection) -> Result<(), Error> {
    let mut sql = String::new();
    append_capture_table_sql(&mut sql, "ticket_types", RecordKind::TicketType, "id");
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, "ticket_types", &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

pub(crate) fn migrate_plan_review_capture(connection: &Connection) -> Result<(), Error> {
    capture_tables(
        connection,
        &[("plan_review_facts", RecordKind::PlanReview, "id")],
    )
}

/// Workflows travel separately; start choices belong to their status files.
pub(crate) fn migrate_workflow_setup_capture(
    transaction: &rusqlite::Transaction<'_>,
) -> Result<(), Error> {
    if !crate::format::defer_fresh_triggers_active_on(transaction)? {
        super::engine::adopt_workflow_setup(transaction)?;
    }
    capture_tables(
        transaction,
        &[
            ("workflows", RecordKind::Workflow, "id"),
            ("workflow_steps", RecordKind::ProjectStatus, "status_id"),
        ],
    )
}

pub(crate) fn migrate_workflow_outcome_capture(connection: &Connection) -> Result<(), Error> {
    if !crate::format::defer_fresh_triggers_active_on(connection)? {
        super::engine::adopt_workflow_outcomes(connection)?;
    }
    capture_tables(
        connection,
        &[("workflow_outcomes", RecordKind::ProjectStatus, "status_id")],
    )
}

pub(crate) fn migrate_workflow_chat_capture(connection: &Connection) -> Result<(), Error> {
    if !crate::format::defer_fresh_triggers_active_on(connection)? {
        super::engine::adopt_workflow_chat_fields(connection)?;
    }
    Ok(())
}

/// Fields are never deleted, only trashed. A value has no file of its own: it travels in
/// its ticket's.
pub(crate) fn migrate_field_capture(connection: &Connection) -> Result<(), Error> {
    capture_tables(
        connection,
        &[
            ("ticket_fields", RecordKind::TicketField, "id"),
            ("project_fields", RecordKind::ProjectField, "id"),
            ("ticket_field_values", RecordKind::Ticket, "ticket_id"),
        ],
    )
}

pub(crate) fn migrate_field_option_capture(connection: &Connection) -> Result<(), Error> {
    let options = ("ticket_field_options", RecordKind::TicketFieldOption, "id");
    capture_tables(connection, &[options])
}

fn capture_tables(
    connection: &Connection,
    tables: &[(&str, RecordKind, &str)],
) -> Result<(), Error> {
    let defer = crate::format::defer_fresh_triggers_active_on(connection)?;
    for &(table, record, column) in tables {
        let kind = record.as_str();
        let (old, new) = (mark(kind, "OLD", column), mark(kind, "NEW", column));
        let sql = format!(
            "CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_insert AFTER INSERT ON {table}
             WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {new} END;
             CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_update AFTER UPDATE ON {table}
             WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {new} END;
             CREATE TRIGGER IF NOT EXISTS sync_capture_{table}_delete AFTER DELETE ON {table}
             WHEN (SELECT applying FROM sync_capture) = 0 BEGIN {old} END;"
        );
        if defer {
            crate::format::defer_sync_capture_ddl(connection, table, &sql)?;
        } else {
            connection.execute_batch(&sql)?;
        }
    }
    Ok(())
}

pub(crate) fn migrate_record_origin_capture(connection: &Connection) -> Result<(), Error> {
    let mark = mark(RecordKind::RecordOrigin.as_str(), "NEW", "id");
    let sql = format!(
        "CREATE TRIGGER sync_capture_record_origins_insert AFTER INSERT ON record_origins
         WHEN (SELECT applying FROM sync_capture) = 0
          AND EXISTS (SELECT 1 FROM portable_record_origins WHERE id = NEW.id)
         BEGIN {mark} END;"
    );
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, "record_origins", &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

/// Format version 84: an update that leaves a ticket row as it was no longer marks the
/// ticket for upload. Saving an unchanged ticket writes its title, body and status again,
/// and every such save used to upload it.
///
/// The guard names the columns the table has now. A later step that adds a column to
/// `tickets` makes this trigger again, or a change to that column alone is not uploaded;
/// a test checks it.
pub(crate) fn migrate_unchanged_tickets(connection: &Connection) -> Result<(), Error> {
    if crate::format::defer_sync_unchanged_tickets(connection)? {
        return Ok(());
    }
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info('tickets')")?;
    let changed = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .filter(|column| !matches!(column, Ok(column) if column == "type_id"))
        .map(|column| column.map(|column| format!("OLD.\"{column}\" IS NOT NEW.\"{column}\"")))
        .collect::<Result<Vec<_>, _>>()?
        .join(" OR ");
    drop(statement);
    let kind = Ticket.as_str();
    let (old, new) = (mark(kind, "OLD", "id"), mark(kind, "NEW", "id"));
    connection.execute_batch(&format!(
        "DROP TRIGGER IF EXISTS sync_capture_tickets_update;
         CREATE TRIGGER sync_capture_tickets_update AFTER UPDATE ON tickets
         WHEN (SELECT applying FROM sync_capture) = 0 AND ({changed}) BEGIN {old}{new} END;"
    ))?;
    Ok(())
}

/// Capture portable state changes without syncing local refresh metadata.
pub(crate) fn migrate_source_observation_capture(connection: &Connection) -> Result<(), Error> {
    let marks = mark(Ticket.as_str(), "NEW", "ticket_id");
    let sql = format!(
        "CREATE TRIGGER IF NOT EXISTS sync_capture_source_observation AFTER UPDATE ON source_sync
         WHEN (SELECT applying FROM sync_capture) = 0 AND (
             OLD.state_category IS NOT NEW.state_category OR OLD.state_name IS NOT NEW.state_name
             OR OLD.external_updated_at IS NOT NEW.external_updated_at
         ) BEGIN {marks} END;"
    );
    if crate::format::defer_fresh_triggers_active_on(connection)? {
        crate::format::defer_sync_capture_ddl(connection, "source_observation", &sql)?;
        return Ok(());
    }
    connection.execute_batch(&sql)?;
    Ok(())
}

pub(crate) fn append_deferred_sql(
    connection: &Connection,
    ddl: &mut String,
    existing_tables: &std::collections::HashMap<String, i64>,
    run_migrate: bool,
    run_unchanged_tickets: bool,
    extra_ddl: &std::collections::BTreeMap<String, String>,
) -> Result<(), Error> {
    if run_migrate {
        for (table, kind, owner) in CAPTURED {
            if !existing_tables.contains_key(table) {
                continue;
            }
            if table == "tickets" && run_unchanged_tickets {
                append_capture_table_insert_delete_sql(ddl, table, kind, owner);
            } else {
                append_capture_table_sql(ddl, table, kind, owner);
            }
        }
    }
    if run_unchanged_tickets {
        let mut statement = connection.prepare("SELECT name FROM pragma_table_info('tickets')")?;
        let changed = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .filter(|column| !matches!(column, Ok(column) if column == "type_id"))
            .map(|column| column.map(|column| format!("OLD.\"{column}\" IS NOT NEW.\"{column}\"")))
            .collect::<Result<Vec<_>, _>>()?
            .join(" OR ");
        drop(statement);
        let kind = Ticket.as_str();
        let (old, new) = (mark(kind, "OLD", "id"), mark(kind, "NEW", "id"));
        use std::fmt::Write as _;
        if !run_migrate {
            let _ = writeln!(ddl, "DROP TRIGGER IF EXISTS sync_capture_tickets_update;");
        }
        let _ = writeln!(
            ddl,
            "CREATE TRIGGER sync_capture_tickets_update AFTER UPDATE ON tickets
             WHEN (SELECT applying FROM sync_capture) = 0 AND ({changed}) BEGIN {old}{new} END;"
        );
    }
    for (key, sql) in extra_ddl {
        if run_migrate && CAPTURED.iter().any(|(table, _, _)| *table == key.as_str()) {
            continue;
        }
        ddl.push_str(sql);
        if !sql.ends_with('\n') {
            ddl.push('\n');
        }
    }
    Ok(())
}

impl Workspace {
    /// Records changed locally and not yet cleared, oldest change first.
    pub fn dirty_records(&self) -> Result<Vec<DirtyRecord>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT kind, id, mark FROM sync_dirty ORDER BY mark")?;
        Ok(statement
            .query_map([], |row| {
                Ok(DirtyRecord {
                    kind: row.get(0)?,
                    id: row.get(1)?,
                    mark: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// The mark of the newest local change ever captured in this Workspace.
    /// It only grows, also when marks are cleared, so a host can tell with one
    /// small read that something changed since it last looked.
    pub fn change_mark(&self) -> Result<i64, Error> {
        Ok(self
            .connection
            .query_row("SELECT marks FROM sync_capture", [], |row| row.get(0))?)
    }

    /// Clear a mark once its record is uploaded. Returns false, leaving the
    /// record dirty, when it changed again after `record` was read.
    pub fn clear_dirty(&mut self, record: &DirtyRecord) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached("DELETE FROM sync_dirty WHERE kind = ?1 AND id = ?2 AND mark = ?3")?
            .execute(params![record.kind.as_str(), record.id, record.mark])?
            == 1)
    }

    /// Run `apply` as one transaction whose writes are not captured, for
    /// applying incoming files. `device` names the desktop the incoming change
    /// was made on, for version history. Capture is switched off inside the
    /// transaction only, so it is back on however `apply` ends, and a write
    /// another process makes meanwhile is still captured.
    pub fn applying_incoming<T>(
        &mut self,
        device: Option<&str>,
        apply: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.in_savepoint(|workspace| {
            let before: (i64, Option<String>) = workspace.connection.query_row(
                "SELECT applying, origin FROM sync_capture",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            workspace.connection.execute(
                "UPDATE sync_capture SET applying = 1, origin = ?1",
                [device],
            )?;
            let logged = crate::events::head(&workspace.connection)?;
            let applied = apply(workspace)?;
            crate::events::fold_into_creation(&workspace.connection, logged)?;
            workspace.connection.execute(
                "UPDATE sync_capture SET applying = ?1, origin = ?2",
                params![before.0, before.1],
            )?;
            Ok(applied)
        })
    }
}

/// Mark a record the way a captured write would, for a change the engine made
/// while capture was off that still has to be uploaded.
pub(crate) fn mark_dirty(connection: &Connection, kind: RecordKind, id: &str) -> Result<(), Error> {
    connection.execute("UPDATE sync_capture SET marks = marks + 1", [])?;
    connection.execute(
        "INSERT INTO sync_dirty (kind, id, mark) VALUES (?1, ?2, (SELECT marks FROM sync_capture))
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark",
        params![kind.as_str(), id],
    )?;
    Ok(())
}

/// Mark a batch of records with a single capture mark inside the caller's transaction.
pub(crate) fn mark_dirty_many(
    connection: &Connection,
    items: &[(RecordKind, &str)],
) -> Result<(), Error> {
    if items.is_empty() {
        return Ok(());
    }
    let mark: i64 = connection
        .prepare_cached("UPDATE sync_capture SET marks = marks + 1 RETURNING marks")?
        .query_row([], |row| row.get(0))?;
    let mut statement = connection.prepare_cached(
        "INSERT INTO sync_dirty (kind, id, mark) VALUES (?1, ?2, ?3)
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark",
    )?;
    for (kind, id) in items {
        statement.execute(params![kind.as_str(), id, mark])?;
    }
    Ok(())
}
