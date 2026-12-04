//! The independent, device-local store for accepted Chat observations.

use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use fs2::FileExt;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;

use super::{ChatObservationBatch, observation_batch};
use crate::{
    Error, FailureKind, Workspace, backup,
    session::{FileIdentity, file_identity},
};

const JOURNAL_WAIT: Duration = Duration::from_millis(250);
const CUTOFF_WAIT: Duration = Duration::from_secs(45);
const CUTOFF_CHECK: Duration = Duration::from_millis(100);
const MAX_PENDING_BATCHES: usize = 4096;
const LIMIT_REACHED: &str = "Chat history waiting to save reached its local limit. Wait for the Workspace to become writable, then retry storage.";
const WORKSPACE_REPLACED: &str =
    "The Workspace was replaced. Pending Chat history stays with the Workspace that accepted it.";
const WORKSPACE_APPEARED: &str = "The Workspace appeared while starting the backup. Retry the backup to include its accepted Chat history.";

fn journal_path(path: &Path) -> PathBuf {
    sibling(path, ".chat-journal.sqlite3")
}

fn owner_path(path: &Path) -> PathBuf {
    sibling(path, ".chat-journal.owner")
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn workspace_path(workspace: &Workspace) -> Result<PathBuf, Error> {
    let path = workspace
        .connection
        .path()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| journal_error("The Workspace does not have a journal path."))?;
    backup::resolve(Path::new(path))
}

fn journal_error(detail: impl Into<String>) -> Error {
    Error::ChatJournal(detail.into())
}

fn unavailable(error: Error) -> Error {
    match error {
        Error::ChatJournal(_) | Error::ChatJournalBackupRecovery { .. } => error,
        source => Error::ChatJournalUnavailable {
            source: Box::new(source),
        },
    }
}

fn open_sqlite(path: &Path, flags: OpenFlags) -> Result<Connection, Error> {
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(JOURNAL_WAIT)?;
    Ok(connection)
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE chat_workspace_generation (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            generation TEXT NOT NULL
        );
        CREATE TABLE chat_observation_receipts (
            batch_id TEXT PRIMARY KEY NOT NULL,
            change_position INTEGER NOT NULL
        );",
    )?;
    connection.execute(
        "INSERT INTO chat_workspace_generation VALUES (1, ?1)",
        [Uuid::new_v4().to_string()],
    )?;
    Ok(())
}

pub(crate) fn renew_generation(connection: &Connection) -> Result<(), Error> {
    if backup::table_exists(connection, "chat_workspace_generation")? {
        connection.execute(
            "UPDATE chat_workspace_generation SET generation = ?1 WHERE id = 1",
            [Uuid::new_v4().to_string()],
        )?;
    }
    Ok(())
}

fn workspace_generation(connection: &Connection) -> Result<String, Error> {
    Ok(connection.query_row(
        "SELECT generation FROM chat_workspace_generation WHERE id = 1",
        [],
        |row| row.get(0),
    )?)
}

fn generation_for(file: &FileIdentity, generation: &str) -> Result<String, Error> {
    Ok(serde_json::to_string(&(file, generation))?)
}

fn needs_rollback(error: &Error) -> bool {
    matches!(
        error,
        Error::Database(rusqlite::Error::SqliteFailure(failure, _))
            if failure.extended_code == rusqlite::ffi::SQLITE_READONLY_ROLLBACK
    )
}

fn read_cutoff(
    journal: &Path,
    flags: OpenFlags,
    key: &str,
) -> Result<Option<(String, u64)>, Error> {
    let mut connection = open_sqlite(journal, flags)?;
    let snapshot = connection.transaction()?;
    // Version and schema are published together, before any admission.
    let uninitialized: bool = snapshot.query_row(
        "SELECT (SELECT user_version FROM pragma_user_version) = 0
             AND NOT EXISTS (SELECT 1 FROM sqlite_schema)",
        [],
        |row| row.get(0),
    )?;
    let state = if uninitialized {
        None
    } else {
        snapshot
            .query_row(
                "SELECT journal_id, accepted FROM chat_pending_state WHERE generation = ?1",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
    };
    snapshot.commit()?;
    Ok(state)
}

/// The accepted position at one complete backup or replacement request.
pub struct ChatJournalCutoff {
    path: PathBuf,
    file: Option<FileIdentity>,
    generation: Option<String>,
    journal: Option<String>,
    accepted: u64,
}

/// A cutoff confirmed before acquiring the locks needed to save or replace a Workspace.
pub struct SettledChatJournalCutoff(ChatJournalCutoff);

impl SettledChatJournalCutoff {
    /// Checks the opened snapshot source against the captured Workspace.
    pub fn verify_workspace(&self, workspace: &Workspace) -> Result<(), Error> {
        self.0.verify_workspace(workspace)
    }

    /// A CLI backup may initialize an absent Workspace, but must snapshot the
    /// particular file it created. The accepted cutoff remains zero.
    pub(crate) fn prepare_backup_source(&mut self) -> Result<(), Error> {
        if self.0.file.is_none() {
            let path = &self.0.path;
            let _lock = crate::session::lock_exclusive(path, crate::OPEN_WORKSPACES_WAIT)?;
            if file_identity(path)?.is_some() {
                return Err(journal_error(WORKSPACE_APPEARED));
            }
            crate::restore::recover(path)?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o644);
            }
            options.open(path).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    journal_error(WORKSPACE_APPEARED)
                } else {
                    error.into()
                }
            })?;
            self.0.file =
                Some(file_identity(path)?.ok_or_else(|| journal_error(WORKSPACE_REPLACED))?);
        }
        Ok(())
    }

    pub(crate) fn verify_path(&self, path: &Path) -> Result<(), Error> {
        self.0.verify_path(path)
    }
}

impl ChatJournalCutoff {
    /// Captures the accepted position without checking out or locking a Workspace session.
    pub fn capture(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::capture_at(path.as_ref()).map_err(unavailable)
    }

    fn capture_at(path: &Path) -> Result<Self, Error> {
        let path = backup::resolve(path)?;
        let file = file_identity(&path)?;
        let mut cutoff = Self {
            path,
            file,
            generation: None,
            journal: None,
            accepted: 0,
        };
        let journal = journal_path(&cutoff.path);
        if let Some(file) = &cutoff.file
            && journal.try_exists()?
        {
            let database = open_sqlite(&cutoff.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            if !backup::table_exists(&database, "chat_workspace_generation")? {
                return Ok(cutoff);
            }
            let generation = workspace_generation(&database)?;
            let key = generation_for(file, &generation)?;
            let state = match read_cutoff(&journal, OpenFlags::SQLITE_OPEN_READ_ONLY, &key) {
                Err(error) if needs_rollback(&error) => {
                    // Only SQLite's rollback needs a writable sidecar. Read the
                    // restored cutoff in a fresh snapshot, without creating files.
                    read_cutoff(&journal, OpenFlags::SQLITE_OPEN_READ_WRITE, &key).map_err(
                        |source| Error::ChatJournalBackupRecovery {
                            source: Box::new(source),
                        },
                    )?
                }
                result => result?,
            };
            if let Some((id, accepted)) = state {
                cutoff.journal = Some(id);
                cutoff.accepted = accepted;
            }
            cutoff.generation = Some(generation);
            cutoff.verify_path(&cutoff.path)?;
        }
        Ok(cutoff)
    }

    pub fn accepted(&self) -> u64 {
        self.accepted
    }

    /// Reports whether the captured prefix committed. Later admissions do not move it.
    pub fn settled(&self) -> Result<bool, Error> {
        self.settled_prefix().map_err(unavailable)
    }

    /// Waits only for the captured prefix. The caller must leave Workspace access available.
    pub fn wait_for_settlement(
        self,
        waiting: impl FnOnce(),
    ) -> Result<SettledChatJournalCutoff, Error> {
        let started = Instant::now();
        let mut waiting = Some(waiting);
        let result = self.wait_for_prefix(started, || {
            if let Some(waiting) = waiting.take() {
                tracing::info!(
                    accepted_position = self.accepted,
                    "backup waiting for accepted Chat history"
                );
                waiting();
            }
        });
        if waiting.is_none() {
            tracing::info!(
                accepted_position = self.accepted,
                wait_ms = started.elapsed().as_millis(),
                error_kind = result.as_ref().err().map(|error| error.kind().code()),
                "backup finished waiting for Chat history"
            );
        }
        result.map(|()| SettledChatJournalCutoff(self))
    }

    fn wait_for_prefix(&self, started: Instant, mut waiting: impl FnMut()) -> Result<(), Error> {
        loop {
            self.verify_file(&self.path)?;
            match self.settled() {
                Ok(true) => return Ok(()),
                Ok(false) if !self.owner_running().map_err(unavailable)? => {
                    // The owner may have committed the prefix before releasing its lease.
                    if self.settled()? {
                        return Ok(());
                    }
                    return Err(journal_error(
                        "The Chat history needed for this backup is waiting to save. Open ticketd to finish saving it, then retry.",
                    ));
                }
                Ok(false) => {}
                Err(error) if error.kind() == FailureKind::WorkspaceLocked => {}
                Err(error) => return Err(error),
            }
            if started.elapsed() >= CUTOFF_WAIT {
                return Err(journal_error(
                    "The Chat history needed for this backup is still waiting to save. Wait for the Workspace to become writable, then retry.",
                ));
            }
            waiting();
            std::thread::sleep(CUTOFF_CHECK);
        }
    }

    fn owner_running(&self) -> Result<bool, Error> {
        let owner = match OpenOptions::new()
            .read(true)
            .write(true)
            .open(owner_path(&self.path))
        {
            Ok(owner) => owner,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        match FileExt::try_lock_exclusive(&owner) {
            Ok(()) => Ok(false),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                Ok(true)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn settled_prefix(&self) -> Result<bool, Error> {
        let Some(journal) = &self.journal else {
            return Ok(true);
        };
        let connection = open_sqlite(&journal_path(&self.path), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let settled: u64 = connection.query_row(
            "SELECT settled FROM chat_pending_state WHERE journal_id = ?1",
            [journal],
            |row| row.get(0),
        )?;
        Ok(settled >= self.accepted)
    }

    /// Checks the captured Workspace against the opened snapshot source.
    pub fn verify_workspace(&self, workspace: &Workspace) -> Result<(), Error> {
        self.verify_file(&workspace_path(workspace)?)?;
        if let Some(generation) = &self.generation
            && workspace_generation(&workspace.connection)? != *generation
        {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        Ok(())
    }

    /// Checks the captured Workspace path under an already-held replacement lock.
    pub fn verify_path(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        let path = backup::resolve(path.as_ref())?;
        self.verify_file(&path)?;
        if let Some(generation) = &self.generation {
            let database = open_sqlite(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            if workspace_generation(&database)? != *generation {
                return Err(journal_error(WORKSPACE_REPLACED));
            }
        }
        Ok(())
    }

    fn verify_file(&self, path: &Path) -> Result<(), Error> {
        if path != self.path || file_identity(path)? != self.file {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        Ok(())
    }
}

/// An accepted batch, with the identity and Workspace required for safe replay.
pub struct JournaledChatBatch {
    position: u64,
    batch: ChatObservationBatch,
    id: String,
    workspace: JournalWorkspace,
}

impl JournaledChatBatch {
    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn batch(&self) -> &ChatObservationBatch {
        &self.batch
    }
}

/// One on-disk Workspace generation at its canonical local path.
#[derive(Clone)]
struct JournalWorkspace {
    path: PathBuf,
    file: FileIdentity,
    generation: String,
}

impl JournalWorkspace {
    fn from_workspace(workspace: &Workspace) -> Result<Self, Error> {
        let path = workspace_path(workspace)?;
        let file = file_identity(&path)?.ok_or_else(|| journal_error(WORKSPACE_REPLACED))?;
        let generation = workspace_generation(&workspace.connection)?;
        Ok(Self {
            path,
            file,
            generation,
        })
    }

    fn still_at_path(&self) -> Result<bool, Error> {
        Ok(file_identity(&self.path)?.as_ref() == Some(&self.file))
    }
}

impl Workspace {
    /// Records the batch, the Chat changes and the replay receipt in one transaction.
    pub fn apply_journaled_chat_batch(&mut self, entry: &JournaledChatBatch) -> Result<i64, Error> {
        if workspace_path(self)? != entry.workspace.path || !entry.workspace.still_at_path()? {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        self.with_chat_busy_timeout(Duration::from_millis(100), |workspace| {
            workspace.chat_write(|connection| {
                if workspace_generation(connection)? != entry.workspace.generation {
                    return Err(journal_error(WORKSPACE_REPLACED));
                }
                let previous = connection
                    .query_row(
                        "SELECT change_position FROM chat_observation_receipts WHERE batch_id = ?1",
                        [&entry.id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(previous) = previous {
                    return Ok(previous);
                }
                let position = observation_batch::apply(connection, &entry.batch)?;
                connection.execute(
                    "INSERT INTO chat_observation_receipts VALUES (?1, ?2)",
                    params![entry.id, position],
                )?;
                Ok(position)
            })
        })
    }

    /// Whether an opened Workspace is still the one bound to the Chat journal owner.
    pub fn matches_chat_journal(&self, journal: &ChatJournal) -> Result<bool, Error> {
        Ok(workspace_path(self)? == journal.workspace.path
            && journal.workspace.still_at_path()?
            && workspace_generation(&self.connection)? == journal.workspace.generation)
    }
}

/// The sole owner of a Workspace path's durable Chat journal.
pub struct ChatJournal {
    connection: Connection,
    _owner: File,
    workspace: JournalWorkspace,
    key: String,
    max_bytes: usize,
}

impl ChatJournal {
    pub fn open(workspace: &Workspace, max_bytes: usize) -> Result<Self, Error> {
        Self::open_for(workspace, max_bytes).map_err(unavailable)
    }

    fn open_for(workspace: &Workspace, max_bytes: usize) -> Result<Self, Error> {
        let workspace = JournalWorkspace::from_workspace(workspace)?;
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(owner_path(&workspace.path))?;
        FileExt::try_lock_exclusive(&owner).map_err(|error| {
            if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
                journal_error("Another ticketd process owns this Workspace's Chat journal. Close it and retry.")
            } else {
                error.into()
            }
        })?;
        let path = journal_path(&workspace.path);
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&path)?;
        let mut connection = open_sqlite(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection
            .pragma_update_and_check(None, "journal_mode", "DELETE", |row| {
                row.get::<_, String>(0)
            })
            .and_then(|mode| {
                if mode.eq_ignore_ascii_case("delete") {
                    Ok(())
                } else {
                    Err(rusqlite::Error::InvalidQuery)
                }
            })?;
        connection.pragma_update(None, "synchronous", "EXTRA")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => {
                let transaction = connection.transaction()?;
                transaction.execute_batch(
                    "CREATE TABLE chat_pending_state (
                        generation TEXT PRIMARY KEY NOT NULL,
                        journal_id TEXT UNIQUE NOT NULL,
                        accepted INTEGER NOT NULL DEFAULT 0,
                        settled INTEGER NOT NULL DEFAULT 0 CHECK (settled <= accepted)
                    );
                    CREATE TABLE chat_pending_observations (
                        position INTEGER PRIMARY KEY AUTOINCREMENT,
                        generation TEXT NOT NULL REFERENCES chat_pending_state(generation),
                        batch_id TEXT UNIQUE NOT NULL,
                        payload BLOB NOT NULL
                    );
                    CREATE INDEX chat_pending_generation ON chat_pending_observations(generation, position);
                    PRAGMA user_version = 1;",
                )?;
                transaction.commit()?;
            }
            1 => {}
            _ => {
                return Err(journal_error(
                    "This version of ticketd cannot read the local Chat journal. Open it with the version that wrote it.",
                ));
            }
        }
        let key = generation_for(&workspace.file, &workspace.generation)?;
        Ok(Self {
            connection,
            _owner: owner,
            workspace,
            key,
            max_bytes,
        })
    }

    /// A supported restore always stages a different database file before installation.
    pub fn workspace_still_at_path(&self) -> Result<bool, Error> {
        self.workspace.still_at_path()
    }

    /// Associates this owner with a replacement at the same path. Existing pending data
    /// remains addressable only by the original generation.
    pub fn rebind(&mut self, workspace: &Workspace) -> Result<(), Error> {
        let next = JournalWorkspace::from_workspace(workspace)?;
        if next.path != self.workspace.path {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        self.key = generation_for(&next.file, &next.generation)?;
        self.workspace = next;
        Ok(())
    }

    /// Requires a new local SQLite write before the host can recover admission.
    pub fn check_writable(&mut self) -> Result<(), Error> {
        self.check_admission().map_err(unavailable)
    }

    fn check_admission(&mut self) -> Result<(), Error> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::ensure_room(&transaction, &self.key, self.max_bytes, 1)?;
        Self::ensure_generation(&transaction, &self.key)?;
        // The optional table lets older journal owners still read this format.
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS chat_pending_write_probe (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                bit INTEGER NOT NULL CHECK (bit IN (0, 1))
            );
            INSERT INTO chat_pending_write_probe VALUES (1, 0)
            ON CONFLICT (id) DO UPDATE SET bit = 1 - bit;",
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn accept(&mut self, batch: ChatObservationBatch) -> Result<u64, Error> {
        self.append(batch).map_err(unavailable)
    }

    fn append(&mut self, batch: ChatObservationBatch) -> Result<u64, Error> {
        let payload = serde_json::to_vec(&batch)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::ensure_room(&transaction, &self.key, self.max_bytes, payload.len())?;
        Self::ensure_generation(&transaction, &self.key)?;
        let position: u64 = transaction.query_row(
            "INSERT INTO chat_pending_observations (generation, batch_id, payload)
             VALUES (?1, ?2, ?3) RETURNING position",
            params![self.key, Uuid::new_v4().to_string(), payload],
            |row| row.get(0),
        )?;
        transaction.execute(
            "UPDATE chat_pending_state SET accepted = ?2 WHERE generation = ?1",
            params![self.key, position],
        )?;
        transaction.commit()?;
        Ok(position)
    }

    fn ensure_room(
        connection: &Connection,
        key: &str,
        max_bytes: usize,
        incoming: usize,
    ) -> Result<(), Error> {
        // Older generations retain their accepted tails independently of the current budget.
        let (count, bytes): (usize, usize) = connection.query_row(
            "SELECT count(*), coalesce(sum(length(payload)), 0) FROM chat_pending_observations
             WHERE generation = ?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if count >= MAX_PENDING_BATCHES || incoming > max_bytes.saturating_sub(bytes) {
            return Err(journal_error(LIMIT_REACHED));
        }
        Ok(())
    }

    fn ensure_generation(connection: &Connection, key: &str) -> Result<(), Error> {
        connection.execute(
            "INSERT INTO chat_pending_state (generation, journal_id) VALUES (?1, ?2)
             ON CONFLICT (generation) DO NOTHING",
            params![key, Uuid::new_v4().to_string()],
        )?;
        Ok(())
    }

    pub fn first(&self) -> Result<Option<JournaledChatBatch>, Error> {
        self.first_pending().map_err(unavailable)
    }

    fn first_pending(&self) -> Result<Option<JournaledChatBatch>, Error> {
        let pending = self
            .connection
            .query_row(
                "SELECT position, batch_id, payload FROM chat_pending_observations
             WHERE generation = ?1 ORDER BY position LIMIT 1",
                [&self.key],
                |row| {
                    Ok((
                        row.get::<_, u64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()?;
        pending
            .map(|(position, id, payload)| {
                Ok(JournaledChatBatch {
                    position,
                    id,
                    batch: serde_json::from_slice(&payload)?,
                    workspace: self.workspace.clone(),
                })
            })
            .transpose()
    }

    pub fn confirm(&mut self, position: u64) -> Result<(), Error> {
        self.retire(position).map_err(unavailable)
    }

    fn retire(&mut self, position: u64) -> Result<(), Error> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = transaction.execute(
            "DELETE FROM chat_pending_observations WHERE generation = ?1 AND position = ?2
             AND position = (SELECT min(position) FROM chat_pending_observations WHERE generation = ?1)",
            params![self.key, position],
        )?;
        if removed != 1 {
            return Err(journal_error("Chat history was confirmed out of order."));
        }
        transaction.execute(
            "UPDATE chat_pending_state SET settled = ?2 WHERE generation = ?1",
            params![self.key, position],
        )?;
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChatObservation, NewChat};

    #[test]
    fn backup_reads_the_empty_prefix_during_journal_initialization() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        Workspace::open(&path).unwrap();
        let mut journal = Connection::open(journal_path(&path)).unwrap();
        let initializing = journal
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        initializing
            .execute_batch(
                "CREATE TABLE partial_initialization (id INTEGER); PRAGMA user_version = 1;",
            )
            .unwrap();

        let destination = dir.path().join("backup.sqlite3");
        Workspace::backup_file(&path, &destination).unwrap();
        assert!(destination.is_file());

        // Once the schema version is visible, a missing state table is damage.
        initializing.commit().unwrap();
        let destination = dir.path().join("damaged.sqlite3");
        assert!(matches!(
            Workspace::backup_file(&path, &destination),
            Err(Error::ChatJournalUnavailable { .. })
        ));
        assert!(!destination.exists());
    }

    #[test]
    fn backup_recovers_a_hot_rollback_before_reading_the_accepted_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let position = journal
            .accept(ChatObservationBatch::new(
                chat.id,
                vec![ChatObservation::Notice {
                    notice_id: "before-crash".into(),
                    text: "Saved before the rollback".into(),
                    from_harness: true,
                }],
            ))
            .unwrap();
        workspace
            .apply_journaled_chat_batch(&journal.first().unwrap().unwrap())
            .unwrap();
        journal.confirm(position).unwrap();
        drop(journal);
        drop(workspace);

        let sidecar = journal_path(&path);
        let rollback = sibling(&sidecar, "-journal");
        let mut connection = Connection::open(&sidecar).unwrap();
        connection
            .execute_batch(
                "PRAGMA cache_size = 2;
                 CREATE TABLE write_probe (bytes BLOB);
                 WITH RECURSIVE pages(n) AS (
                     VALUES (1) UNION ALL SELECT n + 1 FROM pages WHERE n < 32
                 )
                 INSERT INTO write_probe SELECT zeroblob(4096) FROM pages;",
            )
            .unwrap();
        let transaction = connection.transaction().unwrap();
        transaction
            .execute("UPDATE chat_pending_state SET accepted = accepted + 1", [])
            .unwrap();
        transaction
            .execute("UPDATE write_probe SET bytes = randomblob(4096)", [])
            .unwrap();
        // Copy the files after dirty pages spill. Restoring these copies after
        // closing the connection leaves the same hot journal as an abrupt exit.
        let interrupted_database = std::fs::read(&sidecar).unwrap();
        let interrupted_rollback = std::fs::read(&rollback).unwrap();
        drop(transaction);
        drop(connection);
        std::fs::write(&sidecar, interrupted_database).unwrap();
        std::fs::write(&rollback, interrupted_rollback).unwrap();
        let reader =
            Connection::open_with_flags(&sidecar, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let error: Error = reader
            .query_row("SELECT accepted FROM chat_pending_state", [], |row| {
                row.get::<_, u64>(0)
            })
            .unwrap_err()
            .into();
        assert!(needs_rollback(&error));
        drop(reader);

        let cutoff = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(cutoff.accepted(), position);
        assert!(cutoff.settled().unwrap());
        assert!(!rollback.exists());
        let destination = dir.path().join("backup.sqlite3");
        Workspace::backup_file(&path, &destination).unwrap();
        assert!(destination.is_file());
    }

    #[test]
    fn recovery_probe_commits_a_write_without_moving_the_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let position = journal
            .accept(ChatObservationBatch::new(
                chat.id,
                vec![ChatObservation::Notice {
                    notice_id: "saved-before-probing".into(),
                    text: "Accepted prefix".into(),
                    from_harness: true,
                }],
            ))
            .unwrap();
        let reader = Connection::open(journal_path(&path)).unwrap();
        let data_version = || {
            reader
                .pragma_query_value(None, "data_version", |row| row.get::<_, i64>(0))
                .unwrap()
        };
        journal.check_writable().unwrap();
        let before = data_version();
        journal.check_writable().unwrap();
        assert_ne!(data_version(), before, "a second probe must still write");
        let cutoff = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(cutoff.accepted(), position);
        assert!(!cutoff.settled().unwrap());
        let batch = journal.first().unwrap().unwrap();
        assert_eq!(batch.position(), position);
        workspace.apply_journaled_chat_batch(&batch).unwrap();
        journal.confirm(position).unwrap();
        assert!(cutoff.settled().unwrap());
    }
}
