use std::collections::BTreeMap;

use rusqlite::{Connection, params};
use uuid::Uuid;

use crate::{
    Error,
    backup::table_exists,
    format::{ChangeToken::Unchanged, Storage, Table, named::Migration},
};

const CONNECTOR_MIGRATION: &str = "keys.connector-sign-ins";
const SOURCE_REFERENCES_VERSION: i64 = 95;

pub(crate) type References = BTreeMap<String, Uuid>;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[Table::omitted(
        "source_secret_references",
        "device-local references to source credentials in the operating system keychain",
        Unchanged,
    )],
    migrations: &[Migration {
        id: CONNECTOR_MIGRATION,
        requires: &[],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS connector_sign_ins (
                     connector TEXT NOT NULL, address TEXT NOT NULL, field TEXT NOT NULL,
                     reference TEXT UNIQUE, plain TEXT, PRIMARY KEY (connector, field),
                     CHECK ((reference IS NULL) <> (plain IS NULL))
                 );
                 CREATE TABLE IF NOT EXISTS keychain_leftovers (reference TEXT PRIMARY KEY NOT NULL);",
            )?;
            Ok(())
        },
        tables: &[
            Table::omitted(
                "connector_sign_ins",
                "device-local connector sign-in fields and keychain references",
                Unchanged,
            ),
            Table::omitted(
                "keychain_leftovers",
                "device-local keychain entries pending cleanup",
                Unchanged,
            ),
        ],
    }],
};

// The legacy migration keeps its original table and service identifiers.
pub(crate) fn migrate_source_references(db: &Connection) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE source_secret_references (
             connection_id TEXT NOT NULL REFERENCES source_connections(id) ON DELETE CASCADE,
             field TEXT NOT NULL,
             reference TEXT NOT NULL UNIQUE,
             PRIMARY KEY(connection_id, field)
         )",
    )?;
    Ok(())
}

pub(super) fn source_references(db: &Connection, id: &str) -> Result<References, Error> {
    let mut fields = db.prepare_cached(
        "SELECT field, reference FROM source_secret_references WHERE connection_id = ?1",
    )?;
    let rows = fields.query_map([id], |row| Ok((row.get(0)?, reference(row, 1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(super) fn save_source_references(
    db: &Connection,
    id: &str,
    references: &References,
) -> Result<(), Error> {
    let mut upsert = db.prepare_cached(
        "INSERT INTO source_secret_references (connection_id, field, reference)
         VALUES (?1, ?2, ?3) ON CONFLICT(connection_id, field)
         DO UPDATE SET reference = excluded.reference",
    )?;
    for (field, reference) in references {
        upsert.execute(params![id, field, reference.to_string()])?;
    }
    Ok(())
}

fn reference(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Uuid> {
    let reference: String = row.get(column)?;
    Uuid::parse_str(&reference).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

pub(super) fn mark(
    db: &Connection,
    references: impl IntoIterator<Item = Uuid>,
) -> Result<(), Error> {
    let mut insert = db.prepare_cached(
        "INSERT INTO keychain_leftovers (reference) VALUES (?1) ON CONFLICT DO NOTHING",
    )?;
    for reference in references {
        insert.execute([reference.to_string()])?;
    }
    Ok(())
}

pub(super) fn clear(
    db: &Connection,
    references: impl IntoIterator<Item = Uuid>,
) -> Result<(), Error> {
    let mut delete = db.prepare_cached("DELETE FROM keychain_leftovers WHERE reference = ?1")?;
    for reference in references {
        delete.execute([reference.to_string()])?;
    }
    Ok(())
}

pub(super) fn has_pending(db: &Connection) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM keychain_leftovers)",
        [],
        |row| row.get(0),
    )?)
}

pub(super) fn pending(db: &Connection) -> Result<Vec<Uuid>, Error> {
    let mut statement =
        db.prepare("SELECT reference FROM keychain_leftovers ORDER BY reference")?;
    let rows = statement.query_map([], |row| reference(row, 0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(super) fn is_referenced(db: &Connection, reference: Uuid) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM source_secret_references WHERE reference = ?1
             UNION ALL SELECT 1 FROM connector_sign_ins WHERE reference = ?1
         )",
        [reference.to_string()],
        |row| row.get(0),
    )?)
}

pub(crate) fn forget_backup_rows(db: &Connection) -> Result<(), Error> {
    for table in [
        "source_secret_references",
        "connector_sign_ins",
        "keychain_leftovers",
    ] {
        if table_exists(db, table)? {
            db.execute(&format!("DELETE FROM {table}"), [])?;
        }
    }
    Ok(())
}

// A pre-migration Workspace may lack these tables. Missing tables in an
// installed key store are damage, and their absence must not look like sign out.
pub(crate) fn validate_current(db: &Connection, version: i64) -> Result<(), Error> {
    let validate = || -> Result<(), Error> {
        let sources = table_exists(db, "source_secret_references")?;
        let connectors = table_exists(db, "connector_sign_ins")?;
        let leftovers = table_exists(db, "keychain_leftovers")?;
        if version >= SOURCE_REFERENCES_VERSION && !sources {
            return Err(Error::Backup("source key references are missing".into()));
        }
        if connectors != leftovers {
            return Err(Error::Backup(
                "the connector key store is incomplete".into(),
            ));
        }
        if !connectors && version >= crate::format::FORMAT_VERSION {
            // A broken ledger is independently recoverable if the key tables
            // are all readable. Consult it only when proving they never existed.
            let applied = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM workspace_migrations WHERE id = ?1)",
                [CONNECTOR_MIGRATION],
                |row| row.get::<_, bool>(0),
            )?;
            if applied {
                return Err(Error::Backup(
                    "the installed connector key store is missing".into(),
                ));
            }
        }
        if sources {
            let mut statement =
                db.prepare("SELECT connection_id, field, reference FROM source_secret_references")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let _: (String, String, Uuid) = (row.get(0)?, row.get(1)?, reference(row, 2)?);
            }
        }
        if connectors {
            let mut statement = db.prepare(
                "SELECT connector, address, field, reference, plain FROM connector_sign_ins",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let _: (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
                let key: Option<String> = row.get(3)?;
                let plain: Option<String> = row.get(4)?;
                match (key, plain) {
                    (Some(_), None) => {
                        reference(row, 3)?;
                    }
                    (None, Some(_)) => {}
                    _ => {
                        return Err(Error::Backup(
                            "a connector sign-in record is invalid".into(),
                        ));
                    }
                }
            }
            let mut statement = db.prepare("SELECT reference FROM keychain_leftovers")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                reference(row, 0)?;
            }
        }
        Ok(())
    };
    validate().map_err(|error| {
        // The database error can include record data. Use its stable category.
        let reason = match error {
            Error::Backup(reason) => reason,
            other => other.kind().code().to_owned(),
        };
        Error::Backup(format!(
            "Could not read the saved keys in the current Workspace ({reason}). Repair it or restore to a new Workspace path and sign in again"
        ))
    })
}

// Source settings and their references are retained together by retain_connections.
// Keep the remaining key metadata even on a device without a single source.
pub(crate) fn retain(restored: &mut Connection, current: &Connection) -> Result<(), Error> {
    if !table_exists(current, "keychain_leftovers")? {
        return Ok(());
    }
    let has_keys: bool = current.query_row(
        "SELECT EXISTS(SELECT 1 FROM connector_sign_ins UNION ALL SELECT 1 FROM keychain_leftovers)",
        [],
        |row| row.get(0),
    )?;
    if !has_keys {
        return Ok(());
    }
    if !table_exists(restored, "keychain_leftovers")? {
        let version = restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
        crate::workspace_storage::SCHEMA.migrate(restored, version)?;
    }
    for (query, insert, columns) in [
        (
            "SELECT reference FROM keychain_leftovers",
            "INSERT INTO keychain_leftovers VALUES (?1)",
            1,
        ),
        (
            "SELECT connector, address, field, reference, plain FROM connector_sign_ins",
            "INSERT INTO connector_sign_ins VALUES (?1, ?2, ?3, ?4, ?5)",
            5,
        ),
    ] {
        let mut statement = current.prepare(query)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let values = (0..columns)
                .map(|index| row.get::<_, rusqlite::types::Value>(index))
                .collect::<Result<Vec<_>, _>>()?;
            restored.execute(insert, rusqlite::params_from_iter(values))?;
        }
    }
    Ok(())
}
