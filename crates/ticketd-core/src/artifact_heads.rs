//! Which version of an Artifact is current.
//!
//! Current is never synced. Every desktop derives it from the versions it holds, so two
//! desktops with the same versions agree whatever order they learned them in.

use rusqlite::{Connection, params};

use crate::{
    Error,
    format::{Storage, named::Migration},
    sync::{RecordKind, capture},
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.sync",
        requires: &["artifacts.versions"],
        apply: |tx| {
            capture::capture_table(tx, "artifacts", RecordKind::Artifact, "id")?;
            capture::capture_table(tx, "artifact_versions", RecordKind::Artifact, "artifact_id")
        },
        tables: &[],
    }],
};

/// The versions no other version follows, in a stable order.
fn leaves(connection: &Connection, artifact_id: &str) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT v.id FROM artifact_versions v WHERE v.artifact_id = ?1 AND NOT EXISTS (
             SELECT 1 FROM artifact_versions c
             WHERE c.artifact_id = ?1 AND c.predecessor_id = v.id)
         ORDER BY v.id",
    )?;
    Ok(statement
        .query_map([artifact_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Move current to where the versions now held put it.
pub(crate) fn settle(connection: &Connection, artifact_id: &str) -> Result<(), Error> {
    if let [head] = leaves(connection, artifact_id)?.as_slice() {
        connection.execute(
            "UPDATE artifacts SET current_version_id = ?2
             WHERE id = ?1 AND current_version_id <> ?2",
            params![artifact_id, head],
        )?;
    }
    Ok(())
}
