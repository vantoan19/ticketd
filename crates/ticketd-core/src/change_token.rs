use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "workspace_changes",
    "the counter views poll to notice a change",
    Unchanged,
)]);

use std::{collections::HashSet, fmt::Write as _};

use crate::{Error, Workspace, format::ChangeToken};
use rusqlite::Connection;

/// Frozen exclusions for the numbered migrations that discover tables in SQLite.
fn is_untracked(table: &str) -> bool {
    table.starts_with("sqlite_")
        || table == "workspace_changes"
        || table == "request_outcomes"
        || table == "last_backup"
        || table == "document_opens"
        || table == "attachment_opens"
        // The event log is read by its own cursor and shown nowhere.
        || table == "workspace_events"
        // Chat tables change many times a second while a turn streams; Chat views
        // follow `chat_changes` instead.
        || table == "chats"
        || table.starts_with("chat_")
        // Full-text index tables are derived from the tables they index.
        || table.contains("_fts")
}

/// One counter, bumped by a trigger after every insert, update or delete of the
/// tables views show. Pollers compare it instead of refetching their data.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS workspace_changes (id INTEGER PRIMARY KEY CHECK (id = 1), token INTEGER NOT NULL);
         INSERT OR IGNORE INTO workspace_changes (id, token) VALUES (1, 0);",
    )?;
    let mut statement =
        connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    let tables = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    let mut trigger_statement = connection.prepare_cached(
        "SELECT name FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'workspace\\_change\\_%' ESCAPE '\\'",
    )?;
    let existing: HashSet<String> = trigger_statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    drop(trigger_statement);
    let mut ddl = String::new();
    for table in tables.iter().filter(|table| !is_untracked(table)) {
        for event in ["INSERT", "UPDATE", "DELETE"] {
            let trigger_name = format!("workspace_change_{table}_{event}");
            if !existing.contains(&trigger_name) {
                let _ = writeln!(
                    ddl,
                    "CREATE TRIGGER IF NOT EXISTS {trigger_name} AFTER {event} ON \"{table}\" BEGIN UPDATE workspace_changes SET token = token + 1 WHERE id = 1; END;"
                );
            }
        }
    }
    if !ddl.is_empty() {
        connection.execute_batch(&ddl)?;
    }
    Ok(())
}

/// Installs the trigger for one table. Reuse this from the numbered migrations
/// that shipped before named steps acquired their own tracking policy.
pub(crate) fn track(connection: &Connection, table: &str) -> Result<(), Error> {
    connection.execute_batch(&format!(
        "CREATE TRIGGER IF NOT EXISTS workspace_change_{table}_INSERT AFTER INSERT ON \"{table}\" BEGIN UPDATE workspace_changes SET token = token + 1 WHERE id = 1; END;\n\
         CREATE TRIGGER IF NOT EXISTS workspace_change_{table}_UPDATE AFTER UPDATE ON \"{table}\" BEGIN UPDATE workspace_changes SET token = token + 1 WHERE id = 1; END;\n\
         CREATE TRIGGER IF NOT EXISTS workspace_change_{table}_DELETE AFTER DELETE ON \"{table}\" BEGIN UPDATE workspace_changes SET token = token + 1 WHERE id = 1; END;"
    ))?;
    Ok(())
}

pub(crate) fn set_tracking(connection: &Connection, table: &Table) -> Result<(), Error> {
    let name = table.name;
    let installed: i64 = connection
        .prepare_cached(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name IN (?1, ?2, ?3)",
        )?
        .query_row(
            [
                format!("workspace_change_{name}_INSERT"),
                format!("workspace_change_{name}_UPDATE"),
                format!("workspace_change_{name}_DELETE"),
            ],
            |row| row.get(0),
        )?;
    if table.change_token == ChangeToken::Moves {
        if installed == 3 {
            return Ok(());
        }
        return track(connection, name);
    }
    if installed == 0 {
        return Ok(());
    }
    connection.execute_batch(&format!(
        "DROP TRIGGER IF EXISTS workspace_change_{name}_INSERT;\n\
         DROP TRIGGER IF EXISTS workspace_change_{name}_UPDATE;\n\
         DROP TRIGGER IF EXISTS workspace_change_{name}_DELETE;"
    ))?;
    Ok(())
}

impl Workspace {
    /// A number that changes whenever any ticket, Document, Activity, plan,
    /// relationship, inbox entry or other shown data changes, and otherwise stays put.
    /// A reminder moves it when it is delivered, not when it comes due.
    pub fn change_token(&self) -> Result<i64, Error> {
        Ok(self
            .connection
            .prepare_cached("SELECT token FROM workspace_changes WHERE id = 1")?
            .query_row([], |row| row.get(0))?)
    }
}
