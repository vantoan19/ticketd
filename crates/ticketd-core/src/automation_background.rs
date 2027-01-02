//! What keeps Automations going on this device: how many runs execute at once,
//! whether any Automation is on (the desktop stays in the tray while one is), and
//! switching one off together with its active runs. None of it synchronizes.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "automation_settings",
    "device-local: how many runs execute at once",
    Unchanged,
)]);

use rusqlite::Connection;

use crate::automation_endings::{Cause, end_each};

use crate::{Error, Workspace};

/// The most runs the setting allows. Each one is an agent process on this computer.
pub const MOST_AUTOMATION_RUNS_AT_ONCE: usize = 10;
/// How many runs execute at once until the person says otherwise.
pub const DEFAULT_AUTOMATION_RUNS_AT_ONCE: usize = 2;

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS automation_settings (id INTEGER PRIMARY KEY CHECK(id = 1), runs_at_once INTEGER NOT NULL CHECK(runs_at_once > 0));
         INSERT OR IGNORE INTO automation_settings VALUES (1, {DEFAULT_AUTOMATION_RUNS_AT_ONCE});",
    ))?;
    Ok(())
}

/// Ends an Automation's Queued and Running runs for `cause`. Returns the Chats of
/// the agents that were working.
pub(crate) fn end_active_runs(
    connection: &Connection,
    automation_id: &str,
    cause: Cause,
) -> Result<Vec<String>, Error> {
    let ids = {
        let mut statement = connection.prepare(
            "SELECT id FROM automation_runs WHERE automation_id = ?1 AND status IN ('queued', 'running')",
        )?;
        statement
            .query_map([automation_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(end_each(connection, &ids, cause)?.1)
}

/// The Queued and Running runs of Automations that are deleted.
fn active_runs_of_deleted(connection: &Connection) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT r.id FROM automation_runs r JOIN automations a ON a.id = r.automation_id WHERE a.trashed = 1 AND r.status IN ('queued', 'running')",
    )?;
    Ok(statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

impl Workspace {
    /// How many Automation runs execute at once on this device. The rest wait in
    /// the queue.
    pub fn automation_runs_at_once(&self) -> Result<usize, Error> {
        Ok(self
            .connection
            .prepare_cached("SELECT runs_at_once FROM automation_settings WHERE id = 1")?
            .query_row([], |row| row.get(0))?)
    }

    /// Applies from the next run that starts; runs already going are left alone.
    pub fn set_automation_runs_at_once(&mut self, runs: usize) -> Result<(), Error> {
        if !(1..=MOST_AUTOMATION_RUNS_AT_ONCE).contains(&runs) {
            return Err(Error::AutomationRun(format!(
                "runs at once must be between 1 and {MOST_AUTOMATION_RUNS_AT_ONCE}"
            )));
        }
        self.connection.execute(
            "UPDATE automation_settings SET runs_at_once = ?1 WHERE id = 1",
            [runs],
        )?;
        Ok(())
    }

    /// Whether any Automation is switched on for this device.
    pub fn any_automation_on(&self) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM automation_device_state)
                     OR EXISTS(SELECT 1 FROM step_starts)",
            )?
            .query_row([], |row| row.get(0))?)
    }

    /// Whether the runner has anything to do on this device: an Automation is on, or
    /// a run is Queued or Running (one a restored backup left Running, say).
    pub fn automations_need_the_runner(&self) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM automation_device_state)
             OR EXISTS(SELECT 1 FROM step_starts)
             OR EXISTS(SELECT 1 FROM workflow_steps
                       WHERE json_extract(who, '$.starts') = 'by_itself')
             OR EXISTS(SELECT 1 FROM automation_runs WHERE status IN ('queued', 'running'))
             OR EXISTS(SELECT 1 FROM automation_runs WHERE step_id IS NOT NULL
                       AND status = 'needs_attention' AND attention_cleared = 0)",
            )?
            .query_row([], |row| row.get(0))?)
    }

    /// Switches an Automation off for this device and ends its Queued and Running
    /// runs as Needs attention, failing the step each was on: the outcome an
    /// executor reports later is refused. Returns the Chats of the agents that were
    /// working, for the host to interrupt.
    pub fn stop_and_turn_off_automation(&mut self, id: &str) -> Result<Vec<String>, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            transaction.execute(
                "DELETE FROM automation_device_state WHERE automation_id = ?1",
                [id],
            )?;
            let chats = end_active_runs(transaction, id, Cause::TurnedOff)?;
            Ok(chats)
        })
    }

    /// Ends the Queued and Running runs of Automations that are deleted, as deleting
    /// them here does: an Automation deleted on another desktop and brought here by
    /// Workspace sync has runs that will no longer run. Returns the Chats of the
    /// agents that were working, for the host to interrupt.
    pub fn end_runs_of_deleted_automations(&mut self) -> Result<Vec<String>, Error> {
        // Read first: the runner looks every few seconds, and finds nothing nearly always.
        if active_runs_of_deleted(&self.connection)?.is_empty() {
            return Ok(Vec::new());
        }
        crate::write_scope::run(&self.connection, |transaction| {
            let ids = active_runs_of_deleted(transaction)?;
            let (_, chats) = end_each(transaction, &ids, Cause::Deleted)?;
            Ok(chats)
        })
    }
}
