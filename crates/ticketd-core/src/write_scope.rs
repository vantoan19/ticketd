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
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Savepoint, Transaction, TransactionBehavior};

use serde::{Serialize, de::DeserializeOwned};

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

pub(crate) fn begin_savepoint(connection: &mut Connection) -> rusqlite::Result<Savepoint<'_>> {
    connection.savepoint()
}

#[derive(Clone, Copy)]
pub(crate) struct ChatWriteBudget {
    pub(crate) deadline: Instant,
    pub(crate) wait: Duration,
}

impl ChatWriteBudget {
    fn remaining(self) -> Result<Duration, Error> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| {
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    Some("Chat input exceeded the Workspace write deadline".into()),
                )
                .into()
            })
    }
}

/// Chat records and their change entries commit together. Retry only a busy
/// begin, before the operation has run.
pub(crate) fn run_chat<T>(
    connection: &Connection,
    retry_before_write: bool,
    budget: Option<ChatWriteBudget>,
    operation: impl FnOnce(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    let transaction = if let Some(budget) = budget {
        connection.busy_timeout(budget.wait.min(budget.remaining()?))?;
        let transaction = begin_immediate(connection)?;
        // A contender can release the lock just as the busy wait expires.
        budget.remaining()?;
        transaction
    } else {
        match begin_immediate(connection).map_err(Error::from) {
            Err(error) if retry_before_write && error.kind() == FailureKind::WorkspaceLocked => {
                std::thread::sleep(Duration::from_millis(25));
                begin_immediate(connection)?
            }
            result => result?,
        }
    };
    let result = operation(&transaction)?;
    transaction.commit()?;
    Ok(result)
}

pub(crate) fn request_outcome(
    connection: &Connection,
    request_id: &str,
) -> Result<Option<(String, String)>, Error> {
    Ok(connection
        .query_row(
            "SELECT request, outcome FROM request_outcomes WHERE id = ?1",
            [request_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Replay the original saved result when the request text matches exactly.
pub(crate) fn replay_outcome<T: DeserializeOwned>(
    connection: &Connection,
    request_id: &str,
    request: &str,
) -> Result<Option<T>, Error> {
    let Some((previous, outcome)) = request_outcome(connection, request_id)? else {
        return Ok(None);
    };
    if previous != request {
        return Err(Error::RequestConflict(request_id.to_owned()));
    }
    Ok(Some(serde_json::from_str(&outcome)?))
}

pub(crate) fn save_outcome<T: Serialize + ?Sized>(
    connection: &Connection,
    request_id: &str,
    request: &str,
    outcome: &T,
) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO request_outcomes (id, request, outcome) VALUES (?1, ?2, ?3)",
        rusqlite::params![request_id, request, serde_json::to_string(outcome)?],
    )?;
    Ok(())
}

// Every scope uses one savepoint name. Scopes nest strictly, and `RELEASE` and
// `ROLLBACK TO` act on the innermost savepoint of a name, which is the scope's own.
const OPEN: &str = "SAVEPOINT write_scope";
const RELEASE: &str = "RELEASE write_scope";
const ROLL_BACK: &str = "ROLLBACK TO write_scope; RELEASE write_scope";

/// Rewind the innermost scope while leaving it open for a recovery write.
pub(crate) fn rewind_savepoint(connection: &Connection) -> Result<(), Error> {
    Ok(connection.execute_batch("ROLLBACK TO write_scope")?)
}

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

fn finish<T>(
    connection: &Connection,
    result: Result<T, Error>,
    commit: &str,
    rollback: &str,
) -> Result<T, Error> {
    let result = result.and_then(|value| {
        connection.execute_batch(commit)?;
        Ok(value)
    });
    if result.is_err() {
        let _ = connection.execute_batch(rollback);
    }
    result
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
    finish(connection, result, RELEASE, ROLL_BACK)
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

/// Runs an internal savepoint whose caller manages its own event ordering.
pub(crate) fn run_savepoint<T>(
    connection: &Connection,
    operation: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    connection.execute_batch(OPEN)?;
    finish(connection, operation(), RELEASE, ROLL_BACK)
}

impl Workspace {
    pub(crate) fn in_savepoint<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.connection.execute_batch(OPEN)?;
        let result = operation(self);
        finish(&self.connection, result, RELEASE, ROLL_BACK)
    }

    /// Keeps domain writes and their replay receipt in one atomic transaction.
    /// Nested write scopes still fold events at their own boundaries.
    pub(crate) fn in_immediate_write<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.connection.execute_batch("BEGIN IMMEDIATE")?;
        let result = operation(self);
        finish(&self.connection, result, "COMMIT", "ROLLBACK")
    }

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
