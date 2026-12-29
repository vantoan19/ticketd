//! Orders a first transport write with changes to its saved authority.

use std::{
    fs::{File, OpenOptions},
    path::Path,
    time::{Duration, Instant},
};

use rusqlite::Connection;

use crate::Error;

fn lock(db: &Connection) -> Result<File, Error> {
    let path = db
        .path()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| Error::NotFound("the Workspace path for connector dispatch".into()))?;
    let mut path = crate::workspace_lock::resolve(Path::new(path))?.into_os_string();
    path.push(".dispatch.lock");
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?)
}

/// Validate and commit before invoking the synchronous effect. The lease
/// continues to order permission changes while the SQLite writer is free.
pub(crate) fn with_current<T>(
    db: &Connection,
    validate: impl FnOnce(&Connection) -> Result<bool, Error>,
    effect: impl FnOnce() -> T,
) -> Result<Option<T>, Error> {
    let tx = crate::write_scope::begin_immediate(db)?;
    if !validate(&tx)? {
        return Ok(None);
    }
    let lease = lock(&tx)?;
    fs2::FileExt::try_lock_shared(&lease)?;
    tx.commit()?;
    let result = effect();
    drop(lease);
    Ok(Some(result))
}

/// Must follow acquisition of SQLite's writer in an authority mutation. Once
/// the preceding dispatch is finished, no new dispatcher can enter until this
/// transaction commits, so the exclusive lease can immediately be released.
pub(crate) fn before_authority_change(db: &Connection) -> Result<(), Error> {
    if db.is_autocommit() {
        return Err(Error::Chat(
            "Connector authority must be changed in a write transaction.".into(),
        ));
    }
    if db.path().is_none_or(str::is_empty) {
        return Ok(());
    }
    let lock = lock(db)?;
    let until = Instant::now() + Duration::from_millis(100);
    loop {
        match fs2::FileExt::try_lock_exclusive(&lock) {
            Ok(()) => return Ok(()),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                if Instant::now() >= until {
                    return Err(rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                        Some("A connector is dispatching. Try again.".into()),
                    )
                    .into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Ordinary ticket edits never take the file lock. A ticket with an in-flight
/// publication participates because its latest exact input authorizes sending.
pub(crate) fn before_ticket_change(db: &Connection, ticket: &str) -> Result<(), Error> {
    let in_flight: bool = db
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM publication_attempts
                WHERE ticket_id = ?1 AND status = 'in_flight')",
        )?
        .query_row([ticket], |row| row.get(0))?;
    if in_flight {
        before_authority_change(db)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;

    #[test]
    fn dispatch_releases_workspace_writer_and_orders_authority_changes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("workspace.db");
        let _workspace = Workspace::open(&path).unwrap();
        let dispatcher = Connection::open(&path).unwrap();
        let contender = Connection::open(&path).unwrap();
        contender.busy_timeout(Duration::ZERO).unwrap();

        let published = with_current(
            &dispatcher,
            |_| Ok(true),
            || {
                let tx = crate::write_scope::begin_immediate(&contender).unwrap();
                // An unrelated transaction may begin while the transport writes.
                let lease = lock(&tx).unwrap();
                let error = fs2::FileExt::try_lock_exclusive(&lease).unwrap_err();
                assert_eq!(
                    error.raw_os_error(),
                    fs2::lock_contended_error().raw_os_error()
                );
                tx.rollback().unwrap();
                1
            },
        )
        .unwrap();
        assert_eq!(published, Some(1));

        let tx = crate::write_scope::begin_immediate(&contender).unwrap();
        before_authority_change(&tx).unwrap();
        tx.commit().unwrap();
    }

    #[test]
    fn connector_read_orders_block_and_allows_unrelated_workspace_writes() {
        use crate::{
            FailureKind,
            connector_calls::{ReviewedConnectorTool, ToolChoice},
            connector_setup::ToolKind,
        };

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("workspace.db");
        let mut dispatcher = Workspace::open(&path).unwrap();
        let mut contender = Workspace::open(&path).unwrap();
        contender.connection.busy_timeout(Duration::ZERO).unwrap();
        let setting = dispatcher
            .review_connector_tools(
                "test",
                &[ReviewedConnectorTool::new(
                    "test",
                    "read_record",
                    "Read a record",
                    ToolKind::Read,
                    &serde_json::json!({"type": "object"}),
                )],
            )
            .unwrap()
            .remove(0);
        let keys = std::slice::from_ref(&setting.key);
        contender
            .choose_connector_tools(keys, true, ToolChoice::Allow)
            .unwrap();

        let outcome = dispatcher
            .dispatch_connector_read(&setting.key, "test-chat", None, || {
                contender.create_ticket("Unrelated local ticket").unwrap();
                let blocked = contender
                    .choose_connector_tools(keys, true, ToolChoice::Block)
                    .unwrap_err();
                assert_eq!(blocked.kind(), FailureKind::WorkspaceLocked);
                "sent once"
            })
            .unwrap();
        assert_eq!(outcome, Some("sent once"));

        contender
            .choose_connector_tools(keys, true, ToolChoice::Block)
            .unwrap();
        let outcome = dispatcher
            .dispatch_connector_read(&setting.key, "test-chat", None, || {
                panic!("tool bytes escaped after Block")
            })
            .unwrap();
        assert_eq!(outcome, None::<()>);
    }

    #[test]
    fn dispatch_never_invokes_the_effect_after_a_failed_commit() {
        let temp = tempfile::tempdir().unwrap();
        let db = Connection::open(temp.path().join("workspace.db")).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE parent(id INTEGER PRIMARY KEY);
             CREATE TABLE child(parent INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);",
        )
        .unwrap();
        let mut sent = false;
        assert!(
            with_current(
                &db,
                |db| {
                    db.execute("INSERT INTO child VALUES (1)", [])?;
                    Ok(true)
                },
                || sent = true
            )
            .is_err()
        );
        assert!(!sent);
    }
}
