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

use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Deref,
    time::{Duration, Instant},
};

use rusqlite::{Connection, OptionalExtension, Savepoint, Transaction, TransactionBehavior};

use serde::{Serialize, de::DeserializeOwned};

use crate::{Attachment, Error, FailureKind, Workspace, events};

#[derive(Default)]
struct DeferredRestores {
    /// One frame per open `write_scope` savepoint on this connection.
    frames: Vec<Vec<Attachment>>,
    /// Restores promoted out of an inner `write_scope` while an enclosing raw
    /// transaction (such as `Workspace::write`'s `BEGIN IMMEDIATE`) is still open.
    outer_pending: Vec<Attachment>,
}

thread_local! {
    static DEFERRED_RESTORES: RefCell<HashMap<usize, DeferredRestores>> =
        RefCell::new(HashMap::new());
}

fn conn_key(connection: &Connection) -> usize {
    std::ptr::from_ref(connection) as usize
}

fn push_unique(list: &mut Vec<Attachment>, file: Attachment) {
    if !list.iter().any(|existing| existing.id == file.id) {
        list.push(file);
    }
}

fn push_frame(connection: &Connection) {
    let key = conn_key(connection);
    DEFERRED_RESTORES.with(|cell| {
        cell.borrow_mut()
            .entry(key)
            .or_default()
            .frames
            .push(Vec::new());
    });
}

fn pop_frame_by_key(key: usize) {
    DEFERRED_RESTORES.with(|cell| {
        if let Ok(mut map) = cell.try_borrow_mut()
            && let Some(entry) = map.get_mut(&key)
        {
            entry.frames.pop();
            if entry.frames.is_empty() && entry.outer_pending.is_empty() {
                map.remove(&key);
            }
        }
    });
}

fn discard_deferred_restores_by_key(key: usize) {
    DEFERRED_RESTORES.with(|cell| {
        if let Ok(mut map) = cell.try_borrow_mut() {
            map.remove(&key);
        }
    });
}

/// Releases or rolls back one savepoint's deferred-restore frame, including on unwind.
struct SavepointGuard {
    key: usize,
    active: bool,
}

fn push_savepoint_frame(connection: &Connection) -> SavepointGuard {
    push_frame(connection);
    SavepointGuard {
        key: conn_key(connection),
        active: true,
    }
}

impl SavepointGuard {
    fn release(mut self, connection: &Connection) -> Result<(), Error> {
        self.active = false;
        let pending = take_frame_for_release(connection);
        if !pending.is_empty() {
            crate::attachment_cleanup::execute_deferred_restores(connection, pending)?;
        }
        Ok(())
    }

    fn rollback(mut self) {
        self.active = false;
        pop_frame_by_key(self.key);
    }
}

impl Drop for SavepointGuard {
    fn drop(&mut self) {
        if self.active {
            pop_frame_by_key(self.key);
        }
    }
}

/// Tracks deferred attachment restores across an outermost transaction, discarding
/// pending moves if execution unwinds without committing.
struct OuterTransactionGuard {
    key: usize,
    active: bool,
}

fn begin_outer_transaction(connection: &Connection) -> OuterTransactionGuard {
    discard_deferred_restores(connection);
    OuterTransactionGuard {
        key: conn_key(connection),
        active: true,
    }
}

impl OuterTransactionGuard {
    fn finish_commit(mut self, connection: &Connection) -> Result<(), Error> {
        self.active = false;
        flush_deferred_restores(connection)
    }

    fn finish_rollback(mut self) {
        self.active = false;
        discard_deferred_restores_by_key(self.key);
    }
}

impl Drop for OuterTransactionGuard {
    fn drop(&mut self) {
        if self.active {
            discard_deferred_restores_by_key(self.key);
        }
    }
}

fn take_frame_for_release(connection: &Connection) -> Vec<Attachment> {
    let key = conn_key(connection);
    DEFERRED_RESTORES.with(|cell| {
        let mut map = cell.borrow_mut();
        let Some(entry) = map.get_mut(&key) else {
            return Vec::new();
        };
        let popped = entry.frames.pop().unwrap_or_default();
        if let Some(parent) = entry.frames.last_mut() {
            for file in popped {
                push_unique(parent, file);
            }
            return Vec::new();
        }
        if !connection.is_autocommit() {
            for file in popped {
                push_unique(&mut entry.outer_pending, file);
            }
            if entry.frames.is_empty() && entry.outer_pending.is_empty() {
                map.remove(&key);
            }
            return Vec::new();
        }
        let mut ready = std::mem::take(&mut entry.outer_pending);
        for file in popped {
            push_unique(&mut ready, file);
        }
        map.remove(&key);
        ready
    })
}

/// Records a quarantined attachment restore to execute on the filesystem only
/// after the outermost SQLite transaction commits.
pub(crate) fn defer_attachment_restore(
    connection: &Connection,
    file: Attachment,
) -> Result<(), Error> {
    if connection.is_autocommit() {
        return crate::attachment_cleanup::execute_deferred_restores(connection, vec![file]);
    }
    let key = conn_key(connection);
    DEFERRED_RESTORES.with(|cell| {
        let mut map = cell.borrow_mut();
        let entry = map.entry(key).or_default();
        if let Some(frame) = entry.frames.last_mut() {
            push_unique(frame, file);
        } else {
            push_unique(&mut entry.outer_pending, file);
        }
    });
    Ok(())
}

/// Runs any attachment file restores promoted from inner write scopes after an
/// enclosing transaction (such as `Workspace::write`) commits.
fn flush_deferred_restores(connection: &Connection) -> Result<(), Error> {
    let key = conn_key(connection);
    let pending = DEFERRED_RESTORES.with(|cell| {
        let mut map = cell.borrow_mut();
        let Some(entry) = map.get_mut(&key) else {
            return Vec::new();
        };
        let pending = std::mem::take(&mut entry.outer_pending);
        if entry.frames.is_empty() {
            map.remove(&key);
        }
        pending
    });
    if pending.is_empty() {
        return Ok(());
    }
    crate::attachment_cleanup::execute_deferred_restores(connection, pending)
}

/// Discards deferred attachment restores when an enclosing transaction rolls back
/// or exits without committing.
pub(crate) fn discard_deferred_restores(connection: &Connection) {
    discard_deferred_restores_by_key(conn_key(connection));
}

fn clear_top_frame(connection: &Connection) {
    let key = conn_key(connection);
    DEFERRED_RESTORES.with(|cell| {
        if let Ok(mut map) = cell.try_borrow_mut()
            && let Some(entry) = map.get_mut(&key)
            && let Some(frame) = entry.frames.last_mut()
        {
            frame.clear();
        }
    });
}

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
    fn set_busy_timeout(self, connection: &Connection) -> Result<(), Error> {
        Ok(connection.busy_timeout(self.wait.min(self.remaining()?))?)
    }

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
        budget.set_busy_timeout(connection)?;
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
    let tx_guard = begin_outer_transaction(&transaction);
    let result = operation(&transaction);
    match result {
        Ok(value) => {
            if let Err(error) = transaction.commit() {
                tx_guard.finish_rollback();
                return Err(error.into());
            }
            tx_guard.finish_commit(connection)?;
            Ok(value)
        }
        Err(error) => {
            drop(transaction);
            tx_guard.finish_rollback();
            Err(error)
        }
    }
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
    connection.execute_batch("ROLLBACK TO write_scope")?;
    clear_top_frame(connection);
    Ok(())
}

/// A savepoint that has been opened and locked.
struct Open {
    /// The Workspace event head when the scope opened: events after it are this write's.
    head: i64,
    frame: SavepointGuard,
}

fn enter(connection: &Connection) -> Result<Open, Error> {
    // rusqlite's savepoint guard borrows the connection mutably, which would keep a write
    // from calling other writes; a named savepoint nests however deeply they do.
    connection.execute_batch(OPEN)?;
    let frame = push_savepoint_frame(connection);
    match lock(connection).and_then(|()| events::head(connection)) {
        Ok(head) => Ok(Open { head, frame }),
        Err(error) => {
            roll_back(connection, frame);
            Err(error)
        }
    }
}

fn roll_back(connection: &Connection, frame: SavepointGuard) {
    // The error that sent the write here is the one worth reporting.
    let _ = connection.execute_batch(ROLL_BACK);
    frame.rollback();
}

fn finish_savepoint<T>(
    connection: &Connection,
    frame: SavepointGuard,
    result: Result<T, Error>,
) -> Result<T, Error> {
    match result {
        Ok(value) => {
            if let Err(error) = connection.execute_batch(RELEASE) {
                roll_back(connection, frame);
                return Err(error.into());
            }
            frame.release(connection)?;
            Ok(value)
        }
        Err(error) => {
            roll_back(connection, frame);
            Err(error)
        }
    }
}

fn leave<T>(connection: &Connection, open: Open, result: Result<T, Error>) -> Result<T, Error> {
    // A write may create a ticket and then fill it in; it counts as one creation. Folding
    // requires at least a `ticket.created` plus one follow-up event after `open.head`.
    let result = result.and_then(|value| {
        let head = events::head(connection)?;
        if head > open.head {
            crate::workflow_runs::note_born(connection, open.head)?;
            crate::workflow_runs::follow_blockers(connection, open.head)?;
        }
        if head >= open.head.saturating_add(2) {
            events::fold_into_creation(connection, open.head)?;
        }
        Ok(value)
    });
    finish_savepoint(connection, open.frame, result)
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
    let frame = push_savepoint_frame(connection);
    finish_savepoint(connection, frame, operation())
}

impl Workspace {
    pub(crate) fn in_savepoint<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.connection.execute_batch(OPEN)?;
        let frame = push_savepoint_frame(&self.connection);
        let result = operation(self);
        finish_savepoint(&self.connection, frame, result)
    }

    /// Runs `operation` to learn what it answers, and takes back everything it wrote.
    pub(crate) fn in_trial<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.connection.execute_batch(OPEN)?;
        let frame = push_savepoint_frame(&self.connection);
        let result = operation(self);
        roll_back(&self.connection, frame);
        result
    }

    /// Keeps domain writes and their replay receipt in one atomic transaction.
    /// Nested write scopes still fold events at their own boundaries.
    pub(crate) fn in_immediate_write<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let budget = self.chat_write_budget;
        if let Some(budget) = budget {
            budget.set_busy_timeout(&self.connection)?;
        }
        self.connection.execute_batch("BEGIN IMMEDIATE")?;
        let tx_guard = begin_outer_transaction(&self.connection);
        let result = (|| {
            // SQLite can acquire the write lock as the busy wait expires.
            if let Some(budget) = budget {
                budget.remaining()?;
            }
            operation(self)
        })();
        match result {
            Ok(value) => {
                if let Err(error) = self.connection.execute_batch("COMMIT") {
                    let _ = self.connection.execute_batch("ROLLBACK");
                    tx_guard.finish_rollback();
                    return Err(error.into());
                }
                tx_guard.finish_commit(&self.connection)?;
                Ok(value)
            }
            Err(error) => {
                let _ = self.connection.execute_batch("ROLLBACK");
                tx_guard.finish_rollback();
                Err(error)
            }
        }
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
