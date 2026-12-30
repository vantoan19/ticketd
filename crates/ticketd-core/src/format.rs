//! The Workspace format: which shape of Workspace file a ticketd can read.
//!
//! The numbered ladder defines historic Workspace formats. The current format adds a
//! ledger of applied named migrations. Backup validation replays that recorded subset
//! over the numbered baseline. Migration bodies stay with the records they change.
//!
//! Only this module writes `PRAGMA user_version`, inside the transaction that applies
//! the migrations. A migration that changes it fails the run.
//!
//! The ladder is history: change the shape of an old step and every backup saved by
//! the code that shipped it stops validating. `format-ledger.txt` and the fixtures in
//! `tests/fixtures/format` exist to make such an edit show up in review.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use rusqlite::{Connection, Transaction, TransactionBehavior, params};

use crate::Error;

pub(crate) mod named;
mod table;
use table::ChangeToken::Moves;
pub(crate) use table::{ChangeToken, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "tickets",
    "number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at",
    Moves,
)
.legacy_export_order(29)]);

pub(crate) const LAST_NUMBERED_VERSION: i64 = 135;
/// Compatibility epoch for Workspaces that record named migrations.
pub const FORMAT_VERSION: i64 = 136;

/// One change to what a Workspace stores. The second argument is the format version
/// the run started from, `0` for a new Workspace.
pub(crate) type Step = fn(&Transaction<'_>, i64) -> Result<(), Error>;

struct OrderedMigrations {
    ordered: Vec<&'static named::Migration>,
    known: HashSet<&'static str>,
}

pub(crate) struct Schema {
    pub(crate) steps: &'static [(i64, Step)],
    pub(crate) storage: &'static [Storage],
    pub(crate) register_migration_functions: fn(&Connection) -> Result<(), Error>,
    ordered_migrations: OnceLock<OrderedMigrations>,
}

impl Schema {
    pub(crate) const fn new(
        steps: &'static [(i64, Step)],
        storage: &'static [Storage],
        register_migration_functions: fn(&Connection) -> Result<(), Error>,
    ) -> Self {
        Self {
            steps,
            storage,
            register_migration_functions,
            ordered_migrations: OnceLock::new(),
        }
    }

    fn ordered_migrations(&self) -> Result<&OrderedMigrations, Error> {
        if let Some(cached) = self.ordered_migrations.get() {
            return Ok(cached);
        }
        let ordered = named::ordered(table::migrations(self.storage))?;
        let known = ordered.iter().map(|step| step.id).collect();
        let cached = OrderedMigrations { ordered, known };
        Ok(self.ordered_migrations.get_or_init(|| cached))
    }

    pub(crate) fn exported_tables(&self) -> Result<Vec<(&'static str, &'static str)>, Error> {
        table::exported_tables(self.storage)
    }

    /// Takes a Workspace at format version `from` to the current one, or creates it when
    /// `from` is `0`. All or nothing: one immediate transaction, rolled back on any error.
    pub(crate) fn migrate(&self, connection: &mut Connection, from: i64) -> Result<(), Error> {
        // Many unrelated databases use `user_version`. Ticketd never wrote a negative one, so
        // the ladder would build over somebody else's file; leave it as it is.
        if from < 0 {
            return Err(Error::Backup(format!(
                "not a ticketd workspace: its format version is {from}"
            )));
        }
        let started = Instant::now();
        let steps = self
            .steps
            .iter()
            .filter(|(version, _)| (from + 1..=FORMAT_VERSION).contains(version))
            .count() as u64;
        tracing::info!(
            from_version = from,
            to_version = FORMAT_VERSION,
            "workspace format migration started"
        );
        let result = self.migrate_to(connection, from, FORMAT_VERSION, |_, _| Ok(()));
        let elapsed_ms = crate::elapsed_ms(started);
        match &result {
            Ok(()) => tracing::info!(
                from_version = from,
                to_version = FORMAT_VERSION,
                steps,
                elapsed_ms,
                "workspace format migration finished"
            ),
            Err(error) => tracing::warn!(
                from_version = from,
                to_version = FORMAT_VERSION,
                steps,
                elapsed_ms,
                error_kind = error.kind().code(),
                "workspace format migration failed"
            ),
        }
        result
    }

    pub(crate) fn needs_upgrade(
        &self,
        connection: &Connection,
        version: i64,
    ) -> Result<bool, Error> {
        self.needs_upgrade_with_applied(connection, version, None)
    }

    pub(crate) fn needs_upgrade_with_applied(
        &self,
        connection: &Connection,
        version: i64,
        applied: Option<&[String]>,
    ) -> Result<bool, Error> {
        if version > FORMAT_VERSION {
            return Err(Error::NewerSchema(version));
        }
        if version < FORMAT_VERSION {
            return Ok(true);
        }
        let fetched;
        let applied_ids: &[String] = match applied {
            Some(ids) => ids,
            None => {
                fetched = named::applied_vec(connection)?;
                &fetched
            }
        };
        named::validate_applied_ids(table::migrations(self.storage), applied_ids)
    }

    pub(crate) fn recorded_migrations(
        &self,
        connection: &Connection,
    ) -> Result<BTreeSet<String>, Error> {
        let cached = self.ordered_migrations()?;
        let applied = named::applied(connection)?;
        named::validate_applied_with_known(&cached.ordered, &cached.known, &applied)?;
        Ok(applied)
    }

    /// Runs the numbered steps and, for the current format, the named migrations.
    /// `after_step` observes the database after each numbered step for the historical ledger.
    fn migrate_to(
        &self,
        connection: &mut Connection,
        from: i64,
        target: i64,
        after_step: impl FnMut(i64, &Connection) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.run(self.steps, connection, from, target, after_step)
    }

    fn run(
        &self,
        ladder: &[(i64, Step)],
        connection: &mut Connection,
        from: i64,
        target: i64,
        after_step: impl FnMut(i64, &Connection) -> Result<(), Error>,
    ) -> Result<(), Error> {
        run_migrations(
            ladder,
            connection,
            (from, target),
            &self.ordered_migrations()?.ordered,
            None,
            after_step,
        )
    }
}

fn run_migrations(
    ladder: &[(i64, Step)],
    connection: &mut Connection,
    (from, target): (i64, i64),
    ordered: &[&named::Migration],
    selected: Option<&BTreeSet<String>>,
    mut after_step: impl FnMut(i64, &Connection) -> Result<(), Error>,
) -> Result<(), Error> {
    run_migrations_inner(
        ladder,
        connection,
        (from, target),
        ordered,
        selected,
        Some(&mut after_step),
        false,
    )
}

type AfterStep<'a> = &'a mut dyn FnMut(i64, &Connection) -> Result<(), Error>;

struct DeferredTriggers {
    tracked_tables: BTreeMap<String, i64>,
    sync_capture_migrate: bool,
    sync_unchanged_tickets: bool,
    sync_capture_extra_ddl: BTreeMap<String, String>,
}

fn begin_deferred_triggers(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "CREATE TEMP TABLE _ticketd_defer_flags (
             name TEXT PRIMARY KEY,
             value INTEGER NOT NULL
         );
         CREATE TEMP TABLE _ticketd_defer_tracked_tables (
             name TEXT PRIMARY KEY,
             rowid_val INTEGER NOT NULL
         );
         CREATE TEMP TABLE _ticketd_defer_sync_ddl (
             key TEXT PRIMARY KEY,
             sql TEXT NOT NULL
         );",
    )?;
    Ok(())
}

fn finish_deferred_triggers(tx: &Transaction<'_>) -> Result<(), Error> {
    let mut tracked_tables = BTreeMap::new();
    {
        let mut statement = tx.prepare(
            "SELECT name, rowid_val FROM temp._ticketd_defer_tracked_tables ORDER BY name",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            tracked_tables.insert(row.get(0)?, row.get(1)?);
        }
    }
    let sync_capture_migrate: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM temp._ticketd_defer_flags WHERE name = 'sync_capture_migrate')",
        [],
        |row| row.get(0),
    )?;
    let sync_unchanged_tickets: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM temp._ticketd_defer_flags WHERE name = 'sync_unchanged_tickets')",
        [],
        |row| row.get(0),
    )?;
    let mut sync_capture_extra_ddl = BTreeMap::new();
    {
        let mut statement =
            tx.prepare("SELECT key, sql FROM temp._ticketd_defer_sync_ddl ORDER BY key")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            sync_capture_extra_ddl.insert(row.get(0)?, row.get(1)?);
        }
    }
    tx.execute_batch(
        "DROP TABLE temp._ticketd_defer_flags;
         DROP TABLE temp._ticketd_defer_tracked_tables;
         DROP TABLE temp._ticketd_defer_sync_ddl;",
    )?;
    install_deferred_triggers(
        tx,
        DeferredTriggers {
            tracked_tables,
            sync_capture_migrate,
            sync_unchanged_tickets,
            sync_capture_extra_ddl,
        },
    )
}

/// Returns `true` when `connection` itself has an active fresh-migration deferral session.
pub(crate) fn defer_fresh_triggers_active_on(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE type = 'table' AND name = '_ticketd_defer_flags')",
        )?
        .query_row([], |row| row.get(0))?)
}

fn check_and_set_defer_flag(connection: &Connection, flag: &str) -> Result<Option<bool>, Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(None);
    }
    let ready: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM temp._ticketd_defer_flags WHERE name = ?1)",
        [flag],
        |row| row.get(0),
    )?;
    if !ready {
        connection.execute(
            "INSERT OR REPLACE INTO temp._ticketd_defer_flags (name, value) VALUES (?1, 1)",
            [flag],
        )?;
    }
    Ok(Some(ready))
}

pub(crate) fn defer_workspace_changes_ready(
    connection: &Connection,
) -> Result<Option<bool>, Error> {
    check_and_set_defer_flag(connection, "workspace_changes_ready")
}

pub(crate) fn defer_track_table(
    connection: &Connection,
    table: &str,
    rowid: i64,
) -> Result<(), Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(());
    }
    connection.execute(
        "INSERT OR REPLACE INTO temp._ticketd_defer_tracked_tables (name, rowid_val) VALUES (?1, ?2)",
        params![table, rowid],
    )?;
    Ok(())
}

pub(crate) fn defer_track_tables(
    connection: &Connection,
    tables: impl IntoIterator<Item = (String, i64)>,
) -> Result<(), Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(());
    }
    let mut statement = connection.prepare(
        "INSERT OR REPLACE INTO temp._ticketd_defer_tracked_tables (name, rowid_val) VALUES (?1, ?2)",
    )?;
    for (table, rowid) in tables {
        statement.execute(params![table, rowid])?;
    }
    Ok(())
}

pub(crate) fn defer_untrack_table(connection: &Connection, table: &str) -> Result<(), Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(());
    }
    connection.execute(
        "DELETE FROM temp._ticketd_defer_tracked_tables WHERE name = ?1",
        [table],
    )?;
    Ok(())
}

pub(crate) fn defer_sync_capture_tables_ready(
    connection: &Connection,
) -> Result<Option<bool>, Error> {
    check_and_set_defer_flag(connection, "sync_capture_tables_ready")
}

pub(crate) fn defer_sync_capture_migrate(connection: &Connection) -> Result<(), Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(());
    }
    connection.execute(
        "INSERT OR REPLACE INTO temp._ticketd_defer_flags (name, value) VALUES ('sync_capture_migrate', 1)",
        [],
    )?;
    Ok(())
}

pub(crate) fn defer_sync_unchanged_tickets(connection: &Connection) -> Result<bool, Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(false);
    }
    connection.execute(
        "INSERT OR REPLACE INTO temp._ticketd_defer_flags (name, value) VALUES ('sync_unchanged_tickets', 1)",
        [],
    )?;
    Ok(true)
}

pub(crate) fn defer_sync_capture_ddl(
    connection: &Connection,
    key: &str,
    sql: &str,
) -> Result<(), Error> {
    if !defer_fresh_triggers_active_on(connection)? {
        return Ok(());
    }
    connection.execute(
        "INSERT OR REPLACE INTO temp._ticketd_defer_sync_ddl (key, sql) VALUES (?1, ?2)",
        [key, sql],
    )?;
    Ok(())
}

fn install_deferred_triggers(
    tx: &Transaction<'_>,
    deferred: DeferredTriggers,
) -> Result<(), Error> {
    let mut existing_tables: HashMap<String, i64> = HashMap::new();
    {
        let mut statement =
            tx.prepare("SELECT name, rowid FROM sqlite_master WHERE type = 'table'")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            existing_tables.insert(row.get(0)?, row.get(1)?);
        }
    }
    let mut ddl = String::with_capacity(64 * 1024);
    crate::change_token::append_deferred_sql(&mut ddl, &deferred.tracked_tables, &existing_tables);
    crate::sync::capture::append_deferred_sql(
        tx,
        &mut ddl,
        &existing_tables,
        deferred.sync_capture_migrate,
        deferred.sync_unchanged_tickets,
        &deferred.sync_capture_extra_ddl,
    )?;
    if !ddl.is_empty() {
        tx.execute_batch(&ddl)?;
    }
    Ok(())
}

fn run_migrations_inner(
    ladder: &[(i64, Step)],
    connection: &mut Connection,
    (from, target): (i64, i64),
    ordered: &[&named::Migration],
    selected: Option<&BTreeSet<String>>,
    mut after_step: Option<AfterStep<'_>>,
    defer_triggers: bool,
) -> Result<(), Error> {
    // Schema51 rebuilds the parent attachment table without cascading into
    // reference/retention rows. Validate all foreign keys before committing.
    connection.pragma_update(None, "foreign_keys", "OFF")?;
    let defer = defer_triggers
        && from == 0
        && target == FORMAT_VERSION
        && selected.is_none()
        && after_step.is_none();
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if defer {
        begin_deferred_triggers(&transaction)?;
    }
    if from == 0 && after_step.is_none() {
        let mut last_version = None;
        for (version, step) in ladder
            .iter()
            .filter(|(version, _)| (from + 1..=target).contains(version))
        {
            step(&transaction, from)?;
            last_version = Some(*version);
        }
        if user_version(&transaction)? != 0 {
            return Err(Error::Backup(
                "a format step changed user_version itself; only the migration ladder writes it"
                    .into(),
            ));
        }
        if target != FORMAT_VERSION
            && let Some(version) = last_version
        {
            transaction.pragma_update(None, "user_version", version)?;
        }
    } else {
        let mut expected = from;
        for (version, step) in ladder
            .iter()
            .filter(|(version, _)| (from + 1..=target).contains(version))
        {
            step(&transaction, from)?;
            if user_version(&transaction)? != expected {
                return Err(Error::Backup(format!(
                    "format step {version} changed user_version itself; only the migration ladder writes it"
                )));
            }
            transaction.pragma_update(None, "user_version", version)?;
            expected = *version;
            if let Some(observer) = after_step.as_deref_mut() {
                observer(*version, &transaction)?;
            }
        }
    }
    if target == FORMAT_VERSION {
        if from < FORMAT_VERSION {
            transaction.execute_batch(named::CREATE_LEDGER)?;
            if !defer {
                // An earlier build of this branch numbered its epoch 135, before main's step 135
                // added this column; a Workspace it moved there skips that step.
                add_column_if_missing(&transaction, "chats", "codex_account", "TEXT")?;
            }
        }
        named::apply(&transaction, ordered, selected)?;
        if defer {
            finish_deferred_triggers(&transaction)?;
        }
        transaction.pragma_update(None, "user_version", FORMAT_VERSION)?;
    }
    let violations: i64 =
        transaction.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })?;
    if violations != 0 {
        return Err(Error::Attachment(
            "migration would invalidate existing references; preserved pre-migration backup".into(),
        ));
    }
    transaction.commit()?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

fn user_version(connection: &Connection) -> Result<i64, Error> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

impl Schema {
    /// Builds a new in-memory Workspace at `version` using its migrations.
    pub(crate) fn scratch(&self, version: i64) -> Result<Connection, Error> {
        self.scratch_with_migrations(version, None)
    }

    fn scratch_with_migrations(
        &self,
        version: i64,
        selected: Option<&BTreeSet<String>>,
    ) -> Result<Connection, Error> {
        let mut connection = Connection::open_in_memory()?;
        connection.execute_batch("PRAGMA temp_store = MEMORY;")?;
        (self.register_migration_functions)(&connection)?;
        let ordered = &self.ordered_migrations()?.ordered;
        run_migrations_inner(
            self.steps,
            &mut connection,
            (0, version),
            ordered,
            selected,
            None,
            true,
        )?;
        Ok(connection)
    }
}

/// Returns `true` when `connection` holds no schema objects yet (a brand-new empty file).
pub(crate) fn is_empty_database(connection: &Connection) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master)",
        [],
        |row| row.get(0),
    )?)
}

/// Whether initializing an empty Workspace built a fresh database for this caller or copied
/// a cached template whose per-workspace identity rows must be refreshed.
pub(crate) enum EmptyWorkspaceInit {
    Fresh,
    Cloned,
}

static TEMPLATE: OnceLock<Vec<u8>> = OnceLock::new();
static BUILT_OBJECTS: OnceLock<Mutex<HashMap<i64, Objects>>> = OnceLock::new();

fn write_bytes_in_place(path: &std::path::Path, bytes: &[u8], sync: bool) -> Result<(), Error> {
    use std::io::Write as _;
    // Write in place instead of replacing the file so callers that captured `FileIdentity`
    // before opening keep the same inode.
    let mut destination = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    destination.write_all(bytes)?;
    if sync {
        destination.sync_all()?;
    }
    Ok(())
}

fn serialize_connection(source: &Connection) -> Result<Vec<u8>, Error> {
    if let Ok(data) = source.serialize(rusqlite::MAIN_DB) {
        return Ok(data.to_vec());
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("template.sqlite3");
    {
        let mut destination = Connection::open(&path)?;
        destination.execute_batch(
            "PRAGMA synchronous = OFF;
             PRAGMA journal_mode = OFF;
             PRAGMA temp_store = MEMORY;",
        )?;
        let backup = rusqlite::backup::Backup::new(source, &mut destination)?;
        backup.step(-1)?;
        drop(backup);
        destination.execute_batch("PRAGMA journal_mode = DELETE;")?;
    }
    Ok(std::fs::read(&path)?)
}

impl Schema {
    /// Initializes a brand-new empty Workspace at `path` from the ladder-built empty template.
    ///
    /// On the first empty Workspace in a process (when the in-process template cache is cold and
    /// no shared test template is configured), `scratch(FORMAT_VERSION)` already has fresh random
    /// identity rows (`device.code`, `attachment_workspace.id`, `chat_workspace_generation`) and
    /// `workspace_changes.token == 0`, so its serialized image is written and synced directly and
    /// cached for subsequent clones. Subsequent clones return [`EmptyWorkspaceInit::Cloned`] so
    /// the caller refreshes per-workspace identity rows.
    ///
    /// The template comes from the numbered and named migrations (ADRs 0014 and 0051).
    pub(crate) fn clone_empty_workspace(
        &self,
        path: &std::path::Path,
    ) -> Result<EmptyWorkspaceInit, Error> {
        if let Some(bytes) = TEMPLATE.get() {
            write_bytes_in_place(path, bytes, false)?;
            return Ok(EmptyWorkspaceInit::Cloned);
        }
        #[cfg(any(test, feature = "test-template-db"))]
        if let Some(template_path) = self.shared_template_path()? {
            let bytes = std::fs::read(template_path)?;
            write_bytes_in_place(path, &bytes, false)?;
            let _ = TEMPLATE.set(bytes);
            return Ok(EmptyWorkspaceInit::Cloned);
        }
        let bytes = self.template_bytes_from_migrations()?;
        write_bytes_in_place(path, &bytes, true)?;
        let _ = TEMPLATE.set(bytes);
        Ok(EmptyWorkspaceInit::Fresh)
    }

    #[cfg(test)]
    fn clone_empty_workspace_from_file(
        template_path: &std::path::Path,
        path: &std::path::Path,
    ) -> Result<(), Error> {
        // Write in place instead of `fs::copy` (which uses APFS `clonefile` on macOS and replaces the
        // destination inode, breaking callers that captured `FileIdentity` before opening).
        let mut source = std::fs::File::open(template_path)?;
        let mut destination = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        std::io::copy(&mut source, &mut destination)?;
        drop(destination);
        Ok(())
    }

    /// Builds a single-file SQLite image of an empty Workspace at the current format.
    fn template_bytes_from_migrations(&self) -> Result<Vec<u8>, Error> {
        let source = self.scratch(FORMAT_VERSION)?;
        serialize_connection(&source)
    }
}

#[cfg(any(test, feature = "test-template-db"))]
const TEST_TEMPLATE_DB_ENV: &str = "TICKETD_TEST_TEMPLATE_DB";

#[cfg(any(test, feature = "test-template-db"))]
const SQLITE_HEADER_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Reads the 100-byte SQLite header to verify that `path` exists, is a SQLite 3 database, and
/// carries `PRAGMA user_version == FORMAT_VERSION` (big-endian i32 at offset 60).
#[cfg(any(test, feature = "test-template-db"))]
fn has_valid_template_header(path: &std::path::Path) -> Result<bool, Error> {
    use std::io::Read as _;
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let mut header = [0u8; 100];
    let mut read = 0;
    while read < header.len() {
        match file.read(&mut header[read..])? {
            0 => return Ok(false),
            n => read += n,
        }
    }
    if &header[..16] != SQLITE_HEADER_MAGIC {
        return Ok(false);
    }
    let version = i64::from(i32::from_be_bytes([
        header[60], header[61], header[62], header[63],
    ]));
    Ok(version == FORMAT_VERSION)
}

impl Schema {
    #[cfg(any(test, feature = "test-template-db"))]
    fn has_current_template(&self, path: &std::path::Path) -> Result<bool, Error> {
        if !has_valid_template_header(path)? {
            return Ok(false);
        }
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(matches!(
            self.needs_upgrade(&connection, FORMAT_VERSION),
            Ok(false)
        ))
    }

    /// Ensures `path` holds a complete, valid empty Workspace template for [`FORMAT_VERSION`],
    /// populating it once under an exclusive lock and installing it via atomic rename so concurrent
    /// test processes never observe a half-written file.
    #[cfg(any(test, feature = "test-template-db"))]
    fn ensure_shared_template_file(&self, path: &std::path::Path) -> Result<(), Error> {
        use fs2::FileExt;
        if self.has_current_template(path)? {
            return Ok(());
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let lock = crate::workspace_lock::lock_file(path)?;
        FileExt::lock_exclusive(&lock)?;
        if self.has_current_template(path)? {
            return Ok(());
        }
        let bytes = self.template_bytes_from_migrations()?;
        let mut staged_name = path.file_name().map_or_else(
            || std::ffi::OsString::from("template"),
            std::ffi::OsStr::to_os_string,
        );
        staged_name.push(format!(
            ".tmp-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let staged = path.with_file_name(staged_name);
        std::fs::write(&staged, &bytes)?;
        if let Err(error) = std::fs::rename(&staged, path) {
            let _ = std::fs::remove_file(&staged);
            if !self.has_current_template(path)? {
                return Err(error.into());
            }
        }
        Ok(())
    }

    /// Returns the shared cross-process test template path when `TICKETD_TEST_TEMPLATE_DB` is set
    /// (test-only feature; production builds never read this variable).
    #[cfg(any(test, feature = "test-template-db"))]
    fn shared_template_path(&self) -> Result<Option<&'static std::path::Path>, Error> {
        static SHARED: OnceLock<std::path::PathBuf> = OnceLock::new();
        if let Some(path) = SHARED.get() {
            return Ok(Some(path.as_path()));
        }
        let Some(raw) = std::env::var_os(TEST_TEMPLATE_DB_ENV).filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        let path = std::path::PathBuf::from(raw);
        self.ensure_shared_template_file(&path)?;
        Ok(Some(SHARED.get_or_init(|| path).as_path()))
    }

    /// Writes a new Workspace file at format version `version`, built by the real migrations
    /// and holding no rows. Tests seed it with SQL that is valid at that version and then
    /// open, back up or restore it.
    #[cfg(feature = "test-schema")]
    pub(crate) fn create_workspace_at_format_version(
        &self,
        path: impl AsRef<std::path::Path>,
        version: i64,
    ) -> Result<(), Error> {
        let mut connection = Connection::open(path.as_ref())?;
        (self.register_migration_functions)(&connection)?;
        self.migrate_to(&mut connection, 0, version, |_, _| Ok(()))
    }
}

/// The schema objects whose presence defines a format version, by name.
///
/// Types, defaults, constraints and ordinary indexes are not compared: a backup may have
/// extra objects and still hold everything that version needs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Objects {
    pub(crate) tables: BTreeSet<String>,
    /// `table.column`
    pub(crate) columns: BTreeSet<String>,
    pub(crate) triggers: BTreeSet<String>,
    pub(crate) views: BTreeSet<String>,
    /// Unique indexes made by `CREATE UNIQUE INDEX`; they enforce invariants such as
    /// one active Automation Run. The ones SQLite makes for `UNIQUE` and primary keys
    /// follow from the table itself.
    pub(crate) unique_indexes: BTreeSet<String>,
}

impl Objects {
    pub(crate) fn read(connection: &Connection) -> Result<Self, Error> {
        let names = |sql: &str| -> Result<BTreeSet<String>, Error> {
            let mut statement = connection.prepare(sql)?;
            Ok(statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<_, _>>()?)
        };
        // A full-text index keeps its content in tables named after it; they follow
        // from the virtual table.
        let tables = names(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'
               AND NOT EXISTS (
                 SELECT 1 FROM sqlite_master v WHERE v.type = 'table' AND v.sql LIKE 'CREATE VIRTUAL TABLE%'
                   AND sqlite_master.name IN (v.name || '_data', v.name || '_idx', v.name || '_content', v.name || '_docsize', v.name || '_config'))",
        )?;
        let columns = names(
            "SELECT m.name || '.' || c.name FROM sqlite_master m, pragma_table_xinfo(m.name) c
              WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
        )?
        .into_iter()
        .filter(|column| {
            column
                .split_once('.')
                .is_some_and(|(table, _)| tables.contains(table))
        })
        .collect();
        Ok(Self {
            tables,
            columns,
            triggers: names("SELECT name FROM sqlite_master WHERE type = 'trigger'")?,
            views: names("SELECT name FROM sqlite_master WHERE type = 'view'")?,
            unique_indexes: names(
                "SELECT i.name FROM sqlite_master m, pragma_index_list(m.name) i
                  WHERE m.type = 'table' AND i.\"unique\" = 1 AND i.origin = 'c'",
            )?,
        })
    }

    /// What `self` has that `actual` lacks, named for a person to read: a table, a
    /// `table.column` of a table that is present, a trigger, a view or a unique index.
    pub(crate) fn missing_from(&self, actual: &Self) -> Vec<String> {
        let mut missing: Vec<String> = self.tables.difference(&actual.tables).cloned().collect();
        missing.extend(
            self.columns
                .difference(&actual.columns)
                .filter(|column| {
                    column
                        .split_once('.')
                        .is_some_and(|(table, _)| actual.tables.contains(table))
                })
                .cloned(),
        );
        missing.extend(self.triggers.difference(&actual.triggers).cloned());
        missing.extend(self.views.difference(&actual.views).cloned());
        missing.extend(
            self.unique_indexes
                .difference(&actual.unique_indexes)
                .cloned(),
        );
        missing
    }
}

impl Schema {
    /// The schema objects at `version`, including all named migrations for the current format.
    ///
    /// The ladder is fixed for the life of the process, so each version is built once and kept:
    /// every backup check asks, and building one takes dozens of migration steps.
    pub(crate) fn objects_at(&self, version: i64) -> Result<Objects, Error> {
        let built = BUILT_OBJECTS.get_or_init(Default::default);
        // A cache entry is written whole, so a panic elsewhere cannot leave one half-built.
        if let Some(objects) = built
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&version)
        {
            return Ok(objects.clone());
        }
        // Built outside the lock: two checks that race both build it and store the same value.
        let objects = self.objects_from_template_or_ladder(version)?;
        built
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(version, objects.clone());
        Ok(objects)
    }

    pub(crate) fn objects_for_backup(
        &self,
        version: i64,
        applied: Option<&BTreeSet<String>>,
    ) -> Result<Objects, Error> {
        if let Some(applied) = applied
            && applied.len() < self.ordered_migrations()?.ordered.len()
        {
            return Objects::read(&self.scratch_with_migrations(version, Some(applied))?);
        }
        self.objects_at(version)
    }

    fn objects_from_template_or_ladder(&self, version: i64) -> Result<Objects, Error> {
        #[cfg(any(test, feature = "test-template-db"))]
        if version == FORMAT_VERSION
            && let Some(template_path) = self.shared_template_path()?
        {
            let connection = Connection::open_with_flags(
                template_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            return Objects::read(&connection);
        }
        if version == FORMAT_VERSION
            && let Some(bytes) = TEMPLATE.get()
        {
            let mut connection = Connection::open_in_memory()?;
            connection.deserialize_bytes(rusqlite::MAIN_DB, bytes.as_slice())?;
            return Objects::read(&connection);
        }
        let source = self.scratch(version)?;
        let objects = Objects::read(&source)?;
        if version == FORMAT_VERSION
            && TEMPLATE.get().is_none()
            && let Ok(bytes) = serialize_connection(&source)
        {
            let _ = TEMPLATE.set(bytes);
        }
        Ok(objects)
    }
}

fn has_column(tx: &Connection, table: &str, column: &str) -> Result<bool, Error> {
    Ok(tx
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)")?
        .query_row([table, column], |row| row.get(0))?)
}

pub(crate) fn add_column_if_missing(
    tx: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), Error> {
    if !has_column(tx, table, column)? {
        tx.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
