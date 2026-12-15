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
//! around them; [`WriteScope`] answers step 2. An operation states only steps 3, 4 and 6.
//! A scope nests: a write that calls other writes (a batch, a ticket created from a
//! Document) runs them inside its own scope, and the outermost one has the last word on
//! the events.

use std::{cell::RefCell, collections::HashMap, ops::Deref};

use rusqlite::Connection;

use crate::{Attachment, Error, Ticket, Workspace, events, relationships, ticket_from_row};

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
pub(crate) struct SavepointGuard {
    key: usize,
    active: bool,
}

pub(crate) fn push_savepoint_frame(connection: &Connection) -> SavepointGuard {
    push_frame(connection);
    SavepointGuard {
        key: conn_key(connection),
        active: true,
    }
}

impl SavepointGuard {
    pub(crate) fn release(mut self, connection: &Connection) -> Result<(), Error> {
        self.active = false;
        let pending = take_frame_for_release(connection);
        if !pending.is_empty() {
            crate::attachment_cleanup::execute_deferred_restores(connection, pending)?;
        }
        Ok(())
    }

    pub(crate) fn rollback(mut self) {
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
pub(crate) struct OuterTransactionGuard {
    key: usize,
    active: bool,
}

pub(crate) fn begin_outer_transaction(connection: &Connection) -> OuterTransactionGuard {
    discard_deferred_restores(connection);
    OuterTransactionGuard {
        key: conn_key(connection),
        active: true,
    }
}

impl OuterTransactionGuard {
    pub(crate) fn finish_commit(mut self, connection: &Connection) -> Result<(), Error> {
        self.active = false;
        flush_deferred_restores(connection)
    }

    pub(crate) fn finish_rollback(mut self) {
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
pub(crate) fn flush_deferred_restores(connection: &Connection) -> Result<(), Error> {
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

    /// The id of the ticket to change. The ticket must exist and not be in Trash.
    pub(crate) fn editable(&self, reference: &str) -> Result<String, Error> {
        let id = relationships::id(self.connection, reference)?;
        ensure_editable(self.connection, &id)?;
        Ok(id)
    }

    /// The ticket to change, without its relationships. It must exist and not be in Trash.
    pub(crate) fn editable_ticket(&self, reference: &str) -> Result<Ticket, Error> {
        let ticket = self.ticket_even_if_trashed(reference)?;
        ensure_editable(self.connection, &ticket.id)?;
        Ok(ticket)
    }

    /// The id of a ticket that may be in Trash. Only a write that the Workspace allows on
    /// a ticket in Trash asks for this: restoring it, or detaching it from a visible
    /// ticket.
    pub(crate) fn even_if_trashed(&self, reference: &str) -> Result<String, Error> {
        relationships::id(self.connection, reference)
    }

    /// The ticket, without its relationships, whether or not it is in Trash. For a rule that
    /// must be answered before the ticket is checked for editability.
    pub(crate) fn ticket_even_if_trashed(&self, reference: &str) -> Result<Ticket, Error> {
        use rusqlite::OptionalExtension;
        self.connection
            .query_row(
                "SELECT id, reference, title, status, body, project_id, plan_id, trashed, number AS local_number FROM tickets WHERE reference = ?1",
                [reference],
                ticket_from_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(reference.to_owned()))
    }

    /// Refuse a ticket in Trash, for an id already resolved.
    pub(crate) fn ensure_editable(&self, id: &str) -> Result<(), Error> {
        ensure_editable(self.connection, id)
    }

    /// Detaching two tickets from each other is allowed while either one is visible:
    /// refuse only when both are in Trash, naming the second.
    pub(crate) fn ensure_either_editable(&self, first: &str, second: &str) -> Result<(), Error> {
        let first_trashed: bool = self.connection.query_row(
            "SELECT trashed FROM tickets WHERE id = ?1",
            [first],
            |row| row.get(0),
        )?;
        ensure_editable(self.connection, if first_trashed { second } else { first })
    }
}

/// Refuse a ticket in Trash. Every ticket mutation checks this inside its write scope.
pub(crate) fn ensure_editable(connection: &Connection, id: &str) -> Result<(), Error> {
    let (trashed, reference): (bool, String) = connection.query_row(
        "SELECT trashed, reference FROM tickets WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if trashed {
        return Err(Error::Trashed(reference));
    }
    Ok(())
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

// Every scope uses one savepoint name. Scopes nest strictly, and `RELEASE` and
// `ROLLBACK TO` act on the innermost savepoint of a name, which is the scope's own.
const OPEN: &str = "SAVEPOINT write_scope";
const RELEASE: &str = "RELEASE write_scope";
const ROLL_BACK: &str = "ROLLBACK TO write_scope; RELEASE write_scope";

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
                roll_back(connection, open.frame);
                return Err(error.into());
            }
            open.frame.release(connection)?;
            Ok(value)
        }
        Err(error) => {
            roll_back(connection, open.frame);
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
