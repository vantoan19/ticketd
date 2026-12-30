//! The device code and counter that make Ticket references unique across the desktops
//! sharing a Workspace: `T-` + two uppercase letters + this device's counter (`T-KQ43`).
//! The reference is a stored label; a ticket's GUID stays its identity.
use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "device",
    "this installation's device code and counter",
    Unchanged,
)]);

use rusqlite::Connection;
use uuid::Uuid;

use crate::{Error, Workspace};

/// Orders references by device code, then by counter (`T-KQ9` before `T-KQ10`).
pub(crate) fn reference_order(reference: &str) -> (&str, i64) {
    let counter = reference.trim_start_matches(|c: char| !c.is_ascii_digit());
    (
        &reference[..reference.len() - counter.len()],
        counter.parse().unwrap_or(i64::MAX),
    )
}

fn random_code() -> String {
    // The first two bytes of a version 4 UUID are entirely random.
    Uuid::new_v4().as_bytes()[..2]
        .iter()
        .map(|byte| char::from(b'A' + byte % 26))
        .collect()
}

pub(crate) fn initial_code() -> String {
    // Automated tests fix the code so the references they assert are stable. Only the
    // crates' dev-dependencies turn this feature on, so no built application has it.
    if cfg!(feature = "test-device-code") {
        "KQ".to_owned()
    } else {
        random_code()
    }
}

/// Refreshes the single-row `device.code` on a brand-new Workspace cloned from the empty
/// template so each new production Workspace gets its own random code (and test builds always
/// get the fixed code even if the template file was built with a different feature set).
pub(crate) fn reset_initial_code(tx: &Connection) -> Result<(), Error> {
    tx.execute("UPDATE device SET code = ?1 WHERE id = 1", [initial_code()])?;
    Ok(())
}

pub(crate) fn migrate(tx: &Connection) -> Result<(), Error> {
    let code = initial_code();
    let has_column = |table: &str, column: &str| {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |row| row.get::<_, bool>(0),
        )
    };
    // A mention index keyed by the old numeric reference cannot hold a device reference.
    // Old numeric mentions are not carried over: no released Workspace has any.
    if has_column("numeric_mentions", "number")? {
        tx.execute_batch("DROP TABLE numeric_mentions; DROP TABLE activity_graph_numbers;")?;
        tx.execute_batch(crate::document_links::MENTION_INDEX_SCHEMA)?;
    }
    // Tests re-run this step on a current Workspace by rewinding its format version.
    if !has_column("tickets", "reference")? {
        tx.execute_batch(
            "CREATE TABLE device (id INTEGER PRIMARY KEY CHECK (id = 1), code TEXT NOT NULL, issued INTEGER NOT NULL);
            ALTER TABLE tickets ADD COLUMN reference TEXT NOT NULL DEFAULT '';",
        )?;
        tx.execute(
            "INSERT INTO device (id, code, issued) SELECT 1, ?1, COALESCE(MAX(number), 0) FROM tickets",
            [&code],
        )?;
        tx.execute(
            "UPDATE tickets SET reference = 'T-' || ?1 || number",
            [&code],
        )?;
        tx.execute_batch("CREATE UNIQUE INDEX tickets_reference ON tickets(reference);")?;
    }
    Ok(())
}

/// The reference for a ticket being created. Call inside the transaction that inserts it.
pub(crate) fn issue_reference(tx: &Connection) -> Result<String, Error> {
    Ok(tx
        .prepare_cached("UPDATE device SET issued = issued + 1 RETURNING 'T-' || code || issued")?
        .query_row([], |row| row.get(0))?)
}

/// Reserves `count` consecutive ticket references in one update. Call inside the transaction
/// that inserts them; rolls back if the batch fails.
pub(crate) fn issue_references(tx: &Connection, count: usize) -> Result<Vec<String>, Error> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let count_i64 =
        i64::try_from(count).map_err(|_| Error::InvalidBatch("too many creates".into()))?;
    let (code, end): (String, i64) = tx
        .prepare_cached("UPDATE device SET issued = issued + ?1 RETURNING code, issued")?
        .query_row([count_i64], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let start = end - count_i64 + 1;
    Ok((start..=end).map(|n| format!("T-{code}{n}")).collect())
}

/// Replace the device code with one this Workspace has never used. The counter carries on,
/// so a reference issued under an earlier code is never issued again.
pub(crate) fn renew_code(connection: &Connection) -> Result<String, Error> {
    loop {
        let code = random_code();
        let used: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM device WHERE code = ?1) OR EXISTS(SELECT 1 FROM tickets WHERE reference GLOB 'T-' || ?1 || '[0-9]*')",
            [&code],
            |row| row.get(0),
        )?;
        if !used {
            connection.execute("UPDATE device SET code = ?1", [&code])?;
            return Ok(code);
        }
    }
}

impl Workspace {
    /// The two-letter code in the references of tickets created on this device.
    pub fn device_code(&self) -> Result<String, Error> {
        Ok(self
            .connection
            .query_row("SELECT code FROM device", [], |row| row.get(0))?)
    }

    /// Give this Workspace a fresh device code, for a copy that now lives on another device
    /// or whose code another device already holds. Issued references do not change.
    pub fn renew_device_code(&mut self) -> Result<String, Error> {
        renew_code(&self.connection)
    }
}
