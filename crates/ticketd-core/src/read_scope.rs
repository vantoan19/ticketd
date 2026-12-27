//! The read scope: the one place that runs a Workspace read, beside the write scope.
//!
//! A read of several statements runs them in one deferred transaction. It sees one
//! snapshot, and it takes SQLite's shared lock once instead of once per statement, which
//! is most of what a statement costs outside a transaction. It never takes the write lock,
//! so it does not wait behind a writer that has not yet started to commit.
//!
//! An outermost read scope enables SQLite `PRAGMA query_only = ON`, clears it cleanly on commit,
//! and installs a drop guard to roll back and restore `PRAGMA query_only = OFF` on error or unwind.
//! A read inside a transaction already under way (a write reading back its result, or
//! reads combined with [`Workspace::read`]) is part of that transaction's snapshot and
//! runs as it is.

use rusqlite::{Connection, Transaction};

use crate::{Error, Workspace};

/// Opens a snapshot for reads that keep a SQLite handle open across queries.
pub(crate) fn begin_snapshot(connection: &Connection) -> rusqlite::Result<Transaction<'_>> {
    connection.unchecked_transaction()
}

/// Owns rollback and `PRAGMA query_only = OFF` restoration if an outermost read scope
/// exits via error or panic unwind before [`ReadScopeGuard::finish`] commits and clears it.
struct ReadScopeGuard<'a> {
    connection: &'a Connection,
    active: bool,
}

impl<'a> ReadScopeGuard<'a> {
    fn new(connection: &'a Connection) -> Self {
        Self {
            connection,
            active: true,
        }
    }

    fn finish(mut self) -> Result<(), Error> {
        self.connection.execute_batch("COMMIT")?;
        self.connection.execute_batch("PRAGMA query_only = OFF")?;
        self.active = false;
        Ok(())
    }
}

impl Drop for ReadScopeGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        if !self.connection.is_autocommit() {
            let _ = self.connection.execute_batch("ROLLBACK");
        }
        let _ = self.connection.execute_batch("PRAGMA query_only = OFF");
    }
}

/// Run `read` in a read scope on `connection`.
pub(crate) fn run<T>(
    connection: &Connection,
    read: impl FnOnce(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    if !connection.is_autocommit() {
        return read(connection);
    }
    connection.execute_batch("PRAGMA query_only = ON")?;
    let guard = ReadScopeGuard::new(connection);
    connection.execute_batch("BEGIN DEFERRED")?;
    let value = read(connection)?;
    guard.finish()?;
    Ok(value)
}

impl Workspace {
    /// Run several reads in one snapshot: each read inside sees the Workspace as it was
    /// when the first one began.
    pub fn read<T>(&self, read: impl FnOnce(&Workspace) -> Result<T, Error>) -> Result<T, Error> {
        run(&self.connection, |_| read(self))
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use rusqlite::Connection;

    use crate::Error;

    #[test]
    fn read_scope_refuses_writes_and_restores_writability_after_return_error_and_unwind() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
                 CREATE TABLE tickets (number INTEGER);",
            )
            .unwrap();

        let err = super::run(&connection, |conn| {
            conn.execute("INSERT INTO items (id, label) VALUES (1, 'bad')", [])
                .map_err(Error::from)
        })
        .unwrap_err();
        assert!(matches!(err, Error::Database(_)), "unexpected error: {err}");
        assert!(
            err.to_string().to_lowercase().contains("readonly"),
            "unexpected error: {err}"
        );
        assert!(connection.is_autocommit());
        connection
            .execute("INSERT INTO items (id, label) VALUES (1, 'after-err')", [])
            .unwrap();

        let write_scope_err = super::run(&connection, |conn| {
            crate::write_scope::run(conn, |tx| {
                tx.execute(
                    "INSERT INTO items (id, label) VALUES (99, 'write-scope-bad')",
                    [],
                )?;
                Ok(())
            })
        })
        .unwrap_err();
        assert!(
            matches!(write_scope_err, Error::Database(_)),
            "unexpected error: {write_scope_err}"
        );
        assert!(
            write_scope_err
                .to_string()
                .to_lowercase()
                .contains("readonly"),
            "unexpected error: {write_scope_err}"
        );
        assert!(connection.is_autocommit());
        connection
            .execute(
                "INSERT INTO items (id, label) VALUES (4, 'after-write-scope')",
                [],
            )
            .unwrap();

        let count: i64 = super::run(&connection, |conn| {
            // Nested read scopes share the outer snapshot and query_only state.
            super::run(conn, |inner| {
                let err = inner
                    .execute("INSERT INTO items (id, label) VALUES (2, 'nested-bad')", [])
                    .unwrap_err();
                assert!(err.to_string().to_lowercase().contains("readonly"));
                Ok(inner.query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))?)
            })
        })
        .unwrap();
        assert_eq!(count, 2);
        connection
            .execute("INSERT INTO items (id, label) VALUES (2, 'after-ok')", [])
            .unwrap();

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            let _ = super::run(&connection, |conn| -> Result<(), Error> {
                let _ = conn.execute(
                    "INSERT INTO items (id, label) VALUES (3, 'before-panic')",
                    [],
                );
                panic!("simulated panic inside read_scope");
            });
        }));
        assert!(panicked.is_err());
        assert!(connection.is_autocommit());
        connection
            .execute(
                "INSERT INTO items (id, label) VALUES (3, 'after-panic')",
                [],
            )
            .unwrap();

        let total: i64 = connection
            .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(total, 4);
    }

    #[test]
    fn nested_read_scope_inside_write_transaction_keeps_connection_writable() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT NOT NULL)")
            .unwrap();
        connection.execute_batch("BEGIN IMMEDIATE").unwrap();
        connection
            .execute("INSERT INTO items (id, label) VALUES (1, 'first')", [])
            .unwrap();

        let count: i64 = super::run(&connection, |conn| {
            Ok(conn.query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))?)
        })
        .unwrap();
        assert_eq!(count, 1);

        connection
            .execute("INSERT INTO items (id, label) VALUES (2, 'second')", [])
            .unwrap();
        connection.execute_batch("COMMIT").unwrap();

        let total: i64 = connection
            .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(total, 2);
    }
}
