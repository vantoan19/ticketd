use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, Transaction};

use super::user_version;
use crate::Error;

pub(super) const CREATE_LEDGER: &str =
    "CREATE TABLE IF NOT EXISTS workspace_migrations (id TEXT NOT NULL PRIMARY KEY)";

pub(crate) struct Migration {
    pub(crate) id: &'static str,
    pub(crate) requires: &'static [&'static str],
    pub(crate) apply: fn(&Transaction<'_>) -> Result<(), Error>,
    pub(crate) tables: &'static [super::Table],
}

pub(super) fn applied(connection: &Connection) -> Result<BTreeSet<String>, Error> {
    let mut statement = connection.prepare_cached("SELECT id FROM workspace_migrations")?;
    Ok(statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn ordered<'a>(
    migrations: impl IntoIterator<Item = &'a Migration>,
) -> Result<Vec<&'a Migration>, Error> {
    let mut pending = BTreeMap::new();
    for migration in migrations {
        if pending.insert(migration.id, migration).is_some() {
            return Err(Error::Backup(format!(
                "duplicate workspace migration {}",
                migration.id
            )));
        }
    }
    let mut done = BTreeSet::new();
    let mut ordered = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let Some((&id, &migration)) = pending
            .iter()
            .find(|(_, migration)| migration.requires.iter().all(|id| done.contains(id)))
        else {
            return Err(Error::Backup(format!(
                "missing or cyclic workspace migration dependencies in {:?}",
                pending.keys().collect::<Vec<_>>()
            )));
        };
        pending.remove(id);
        done.insert(id);
        ordered.push(migration);
    }
    Ok(ordered)
}

pub(super) fn validate_applied(
    ordered: &[&Migration],
    applied: &BTreeSet<String>,
) -> Result<(), Error> {
    if let Some(id) = applied
        .iter()
        .find(|id| !ordered.iter().any(|step| step.id == **id))
    {
        return Err(Error::UnknownWorkspaceMigration(id.clone()));
    }
    for migration in ordered.iter().filter(|step| applied.contains(step.id)) {
        if let Some(dependency) = migration.requires.iter().find(|id| !applied.contains(**id)) {
            return Err(Error::Backup(format!(
                "workspace migration {} is recorded without its prerequisite {dependency}",
                migration.id
            )));
        }
    }
    Ok(())
}

pub(super) fn apply(
    transaction: &Transaction<'_>,
    ordered: &[&Migration],
    target: Option<&BTreeSet<String>>,
) -> Result<(), Error> {
    let applied = applied(transaction)?;
    validate_applied(ordered, &applied)?;
    if let Some(target) = target {
        validate_applied(ordered, target)?;
    }
    let before = user_version(transaction)?;
    for migration in ordered {
        if applied.contains(migration.id) || target.is_some_and(|ids| !ids.contains(migration.id)) {
            continue;
        }
        (migration.apply)(transaction)?;
        if user_version(transaction)? != before {
            return Err(Error::Backup(format!(
                "workspace migration {} changed user_version itself",
                migration.id
            )));
        }
        for table in migration.tables {
            crate::change_token::set_tracking(transaction, table)?;
        }
        transaction.execute(
            "INSERT INTO workspace_migrations (id) VALUES (?1)",
            [migration.id],
        )?;
    }
    Ok(())
}

/// Add the columns a table does not have yet, so a Workspace that already has one
/// still completes its migration.
pub(crate) fn add_missing_columns(
    tx: &rusqlite::Transaction<'_>,
    table: &str,
    columns: &[(&str, &str)],
) -> Result<(), crate::Error> {
    for (column, definition) in columns {
        let present: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |row| row.get(0),
        )?;
        if !present {
            tx.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    Ok(())
}
