//! What happens at a step, in one line: a step's own words, as a Workflow has its own.
use rusqlite::{Connection, Transaction, params};

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Error, SyncKind, SyncRecord};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "workflows.step-about",
        requires: &["plan-reviews.facts"],
        apply: migrate,
        tables: &[Table::exported(
            "workflow_steps",
            "status_id, start, who, says, always_asks, about",
            Moves,
        )],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    crate::format::add_column_if_missing(
        connection,
        "workflow_steps",
        "about",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    adopt(connection)
}

/// A read-ahead build kept the entry in the sync copy without a column for it,
/// and its unchanged remote heads will not be downloaded again.
fn adopt(connection: &Connection) -> Result<(), Error> {
    let mut files = connection.prepare(
        "SELECT COALESCE(f.wanted, f.content) FROM sync_files f
          WHERE f.kind = 'project_status'
            AND EXISTS(SELECT 1 FROM project_statuses s WHERE s.id = f.id)
            AND instr(COALESCE(f.wanted, f.content), char(10) || 'about: ') > 0",
    )?;
    let files = files
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if files.is_empty() {
        return Ok(());
    }
    let applying: bool =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    for file in files {
        let Ok(record) = SyncRecord::parse(&file) else {
            continue;
        };
        if record.kind == SyncKind::ProjectStatus
            && let Some(about) = crate::sync_files::text(&record.fields, "about")
        {
            store(connection, &record.id, about)?;
        }
    }
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    Ok(())
}

pub(crate) fn store(connection: &Connection, step: &str, about: &str) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO workflow_steps (status_id, about) VALUES (?1, ?2)
         ON CONFLICT(status_id) DO UPDATE SET about = excluded.about",
        params![step, about],
    )?;
    Ok(())
}
