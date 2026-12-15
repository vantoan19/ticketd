//! The write scope: the one place that orders a Workspace write.
//!
//! A write that touches a ticket does the same things in the same order:
//!
//! 1. open a savepoint and take the write lock, so everything after reads what it will write;
//! 2. resolve the Ticket reference and check the ticket is editable (not in Trash);
//! 3. apply the operation's own rule;
//! 4. record history;
//! 5. fold the Workspace events of tickets the write created into one `ticket.created`;
//! 6. read the result back.
//!
//! [`run`] and [`Workspace::in_write_scope`] own steps 1 and 5 and the commit or rollback
//! around them. The Ticket change module answers step 2, and each operation owns its domain rule.
//! A scope nests: a write that calls other writes (a batch, a ticket created from a
//! Document) runs them inside its own scope, and the outermost one has the last word on
//! the events.

use std::ops::Deref;
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::{Error, FailureKind, Workspace, events};

/// A locked, open transaction in which a write reads and changes the Workspace. It derefs
/// to the connection for the operation's own queries.
pub(crate) struct WriteScope<'a> {
    connection: &'a Connection,
}

impl Deref for WriteScope<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.connection
    }
}

impl<'a> WriteScope<'a> {
    /// The scope of a write already in progress on `connection`.
    pub(crate) fn of(connection: &'a Connection) -> Self {
        Self { connection }
    }
}

/// Take the write lock before reading any invariant the write depends on. A savepoint
/// that is not yet inside a write transaction only begins one deferred; touching a table
/// without changing a row upgrades it to the write lock.
pub(crate) fn lock(connection: &Connection) -> Result<(), Error> {
    connection
        .prepare_cached("UPDATE tickets SET number = number WHERE 0")?
        .execute([])?;
    Ok(())
}

/// Opens an immediate transaction without consulting the Workspace schema.
pub(crate) fn begin_immediate(connection: &Connection) -> rusqlite::Result<Transaction<'_>> {
    Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
}

/// Chat records and their change entries commit together. Retry only a busy
/// begin, before the operation has run.
pub(crate) fn run_chat<T>(
    connection: &Connection,
    retry_before_write: bool,
    operation: impl FnOnce(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    let transaction = match begin_immediate(connection).map_err(Error::from) {
        Err(error) if retry_before_write && error.kind() == FailureKind::WorkspaceLocked => {
            std::thread::sleep(Duration::from_millis(25));
            begin_immediate(connection)?
        }
        result => result?,
    };
    let result = operation(&transaction)?;
    transaction.commit()?;
    Ok(result)
}

// Every scope uses one savepoint name. Scopes nest strictly, and `RELEASE` and
// `ROLLBACK TO` act on the innermost savepoint of a name, which is the scope's own.
const OPEN: &str = "SAVEPOINT write_scope";
const RELEASE: &str = "RELEASE write_scope";
const ROLL_BACK: &str = "ROLLBACK TO write_scope; RELEASE write_scope";

/// A savepoint that has been opened and locked.
struct Open {
    /// The Workspace event head when the scope opened: events after it are this write's.
    head: i64,
}

fn enter(connection: &Connection) -> Result<Open, Error> {
    // rusqlite's savepoint guard borrows the connection mutably, which would keep a write
    // from calling other writes; a named savepoint nests however deeply they do.
    connection.execute_batch(OPEN)?;
    match lock(connection).and_then(|()| events::head(connection)) {
        Ok(head) => Ok(Open { head }),
        Err(error) => {
            roll_back(connection);
            Err(error)
        }
    }
}

fn roll_back(connection: &Connection) {
    // The error that sent the write here is the one worth reporting.
    let _ = connection.execute_batch(ROLL_BACK);
}

fn leave<T>(connection: &Connection, open: Open, result: Result<T, Error>) -> Result<T, Error> {
    // A write may create a ticket and then fill it in; it counts as one creation. A write
    // that logged no event has nothing to fold.
    let result = result.and_then(|value| {
        if events::head(connection)? != open.head {
            events::fold_into_creation(connection, open.head)?;
        }
        Ok(value)
    });
    match result {
        Ok(value) => {
            if let Err(error) = connection.execute_batch(RELEASE) {
                roll_back(connection);
                return Err(error.into());
            }
            Ok(value)
        }
        Err(error) => {
            roll_back(connection);
            Err(error)
        }
    }
}

/// Run `operation` in a write scope on `connection`: committed (released into the
/// enclosing transaction, if any) when it returns `Ok`, rolled back when it returns `Err`.
pub(crate) fn run<T>(
    connection: &Connection,
    operation: impl FnOnce(&WriteScope<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    let open = enter(connection)?;
    let result = operation(&WriteScope::of(connection));
    leave(connection, open, result)
}

impl Workspace {
    pub(crate) fn with_chat_busy_timeout<T>(
        &mut self,
        timeout: Duration,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.connection.busy_timeout(timeout)?;
        let result = operation(self);
        let restored = self
            .connection
            .busy_timeout(crate::session::WORKSPACE_BUSY_TIMEOUT);
        let result = result?;
        restored?;
        Ok(result)
    }

    /// Like [`run`], for a write that calls other Workspace writes and so needs the whole
    /// Workspace rather than the connection.
    pub(crate) fn in_write_scope<T>(
        &mut self,
        operation: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let open = enter(&self.connection)?;
        let result = operation(self);
        leave(&self.connection, open, result)
    }
}
