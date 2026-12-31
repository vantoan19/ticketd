//! The independent, device-local store for accepted Chat observations.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "chat_observation_receipts",
        "device-local receipts for replaying accepted Chat observations",
        Unchanged,
    ),
    Table::omitted(
        "chat_workspace_generation",
        "device-local identity for the independent Chat journal",
        Unchanged,
    ),
]);

use std::{
    borrow::Borrow,
    collections::HashMap,
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use fs2::FileExt;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;

use super::{ChatObservationBatch, observation_batch};
use crate::workspace_lock;
use crate::{
    Error, FailureKind, Workspace, backup,
    session::{FileIdentity, file_identity},
};

const JOURNAL_WAIT: Duration = Duration::from_millis(250);
/// Backup and settlement checks read the `DELETE` + `synchronous = EXTRA` sidecar outside
/// the hot Chat actor loop, so they can wait past a slow commit on loaded disks.
const BACKUP_JOURNAL_WAIT: Duration = Duration::from_secs(2);
const CUTOFF_WAIT: Duration = Duration::from_secs(45);
const CUTOFF_CHECK: Duration = Duration::from_millis(100);
const MAX_PENDING_BATCHES: usize = 4096;
const LIMIT_REACHED: &str = "Chat history waiting to save reached its local limit. Wait for the Workspace to become writable, then retry storage.";
const WORKSPACE_REPLACED: &str =
    "The Workspace was replaced. Pending Chat history stays with the Workspace that accepted it.";
const JOURNAL_REPLACED: &str = "The local Chat journal or its owner file was replaced. Pending Chat history stays with the original Workspace. Restart ticketd to open the replacement.";
const WORKSPACE_APPEARED: &str = "The Workspace appeared while starting the backup. Retry the backup to include its accepted Chat history.";
const LEGACY_STATE_TABLE: &str = "chat_pending_state";
const STATE_TABLE: &str = "chat_pending_journals";
const LEGACY_JOURNAL_PENDING: &str = "The local Chat journal contains pending history that must be saved before it can be upgraded. Keep the original Workspace and journal together. If the build that recorded the history still recognizes the Workspace on its original mount, let it finish saving there before retrying.";
const UPGRADED_LEGACY_BTRFS_TAIL: &str = "The upgraded local Chat journal contains pending history whose original Btrfs file identity cannot be verified. Keep the Workspace and journal together. ticketd cannot safely replay these entries.";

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
    workspace_lock::resolve(Path::new(path))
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
    open_sqlite_within(path, flags, JOURNAL_WAIT)
}

fn open_sqlite_within(path: &Path, flags: OpenFlags, wait: Duration) -> Result<Connection, Error> {
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(wait)?;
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

pub(crate) fn workspace_generation(connection: &Connection) -> Result<String, Error> {
    Ok(connection
        .prepare_cached("SELECT generation FROM chat_workspace_generation WHERE id = 1")?
        .query_row([], |row| row.get(0))?)
}

fn read_workspace_generation(path: &Path) -> Result<Option<String>, Error> {
    let database = open_sqlite(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if backup::table_exists(&database, "chat_workspace_generation")? {
        Ok(Some(workspace_generation(&database)?))
    } else {
        Ok(None)
    }
}

struct JournalKey {
    value: String,
    btrfs: bool,
}

#[cfg(any(target_os = "linux", test))]
#[derive(serde::Serialize)]
struct BtrfsJournalKey<'a> {
    filesystem_id: u64,
    inode: u64,
    created: Option<std::time::SystemTime>,
    workspace_generation: &'a str,
}

impl JournalKey {
    fn for_workspace(_path: &Path, file: &FileIdentity, generation: &str) -> Result<Self, Error> {
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::{Mode, OFlags};
            use std::os::unix::fs::MetadataExt;

            // Closing an ordinary descriptor can drop this process's SQLite
            // POSIX locks. A path descriptor is only used to read metadata.
            let handle = File::from(
                rustix::fs::open(_path, OFlags::PATH | OFlags::CLOEXEC, Mode::empty())
                    .map_err(std::io::Error::from)?,
            );
            let metadata = handle.metadata()?;
            if FileIdentity::from_unix_metadata(&metadata) != *file {
                return Err(journal_error(WORKSPACE_REPLACED));
            }
            let fs = rustix::fs::fstatfs(&handle).map_err(std::io::Error::from)?;
            if fs.f_type as u32 == 0x9123_683e {
                // Btrfs assigns an anonymous st_dev when loading the subvolume.
                // Its filesystem ID includes the on-disk subvolume ID instead.
                let fs_id = rustix::fs::fstatvfs(&handle)
                    .map_err(std::io::Error::from)?
                    .f_fsid;
                return Self::btrfs(fs_id, metadata.ino(), metadata.created().ok(), generation);
            }
        }
        Ok(Self {
            value: serde_json::to_string(&(file, generation))?,
            btrfs: false,
        })
    }

    #[cfg(any(target_os = "linux", test))]
    fn btrfs(
        filesystem_id: u64,
        inode: u64,
        created: Option<std::time::SystemTime>,
        generation: &str,
    ) -> Result<Self, Error> {
        Ok(Self {
            value: serde_json::to_string(&BtrfsJournalKey {
                filesystem_id,
                inode,
                created,
                workspace_generation: generation,
            })?,
            btrfs: true,
        })
    }

    fn verify_legacy(&self, connection: &Connection, table: &str) -> Result<(), Error> {
        // A v1 key cannot distinguish a remount from a different Btrfs subvolume
        // holding a copy of the same inode and generation. Never guess which
        // file owns that tail, even when the anonymous device numbers agree.
        if self.btrfs
            && connection.query_row(
                &format!(
                    "SELECT EXISTS(
                        SELECT 1 FROM {table} WHERE settled < accepted
                        AND json_extract(generation, '$[0].physical.Unix.inode') = json_extract(?1, '$.inode')
                        AND json_extract(generation, '$[1]') = json_extract(?1, '$.workspace_generation')
                        AND (json_extract(generation, '$[0].created') IS NULL
                             OR json_extract(?1, '$.created') IS NULL
                             OR json_extract(generation, '$[0].created') = json_extract(?1, '$.created'))
                    )"
                ),
                [&self.value],
                |row| row.get(0),
            )?
        {
            return Err(journal_error(if table == LEGACY_STATE_TABLE {
                LEGACY_JOURNAL_PENDING
            } else {
                UPGRADED_LEGACY_BTRFS_TAIL
            }));
        }
        Ok(())
    }
}

fn state_table(connection: &Connection) -> Result<Option<&'static str>, Error> {
    let (version, empty): (i64, bool) = connection.query_row(
        "SELECT (SELECT user_version FROM pragma_user_version),
                NOT EXISTS (SELECT 1 FROM sqlite_schema)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    match version {
        0 if empty => Ok(None),
        1 => Ok(Some(LEGACY_STATE_TABLE)),
        2 => Ok(Some(STATE_TABLE)),
        _ => Err(journal_error(
            "This version of ticketd cannot read the local Chat journal. Open it with the version that wrote it.",
        )),
    }
}

fn needs_rollback(error: &Error) -> bool {
    matches!(
        error,
        Error::Database(rusqlite::Error::SqliteFailure(failure, _))
            if failure.extended_code == rusqlite::ffi::SQLITE_READONLY_ROLLBACK
    )
}

fn read_backup_journal<T>(
    journal: &Path,
    read: impl Fn(&Connection) -> Result<T, Error>,
) -> Result<T, Error> {
    let read_snapshot = |flags| {
        let mut connection = open_sqlite_within(journal, flags, BACKUP_JOURNAL_WAIT)?;
        let snapshot = connection.transaction()?;
        let result = read(&snapshot)?;
        snapshot.commit()?;
        Ok(result)
    };
    match read_snapshot(OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Err(error) if needs_rollback(&error) => {
            // Only SQLite's rollback needs a writable sidecar. Retry the same
            // read in a fresh snapshot without creating a database.
            read_snapshot(OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|source| match source {
                Error::ChatJournal(_) => source,
                source => Error::ChatJournalBackupRecovery {
                    source: Box::new(source),
                },
            })
        }
        result => result,
    }
}

fn read_cutoff(journal: &Path, key: &JournalKey) -> Result<Option<(String, u64)>, Error> {
    read_backup_journal(journal, |snapshot| {
        // Version and schema are published together, before any admission.
        let Some(table) = state_table(snapshot)? else {
            return Ok(None);
        };
        key.verify_legacy(snapshot, table)?;
        Ok(snapshot
            .query_row(
                &format!("SELECT journal_id, accepted FROM {table} WHERE generation = ?1"),
                [&key.value],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    })
}

struct JournalSnapshotFence(Connection);

impl Drop for JournalSnapshotFence {
    fn drop(&mut self) {
        let _ = self.0.execute_batch("ROLLBACK");
    }
}

fn open_fenced_pending_snapshot(
    journal: &Path,
) -> Result<(JournalSnapshotFence, Vec<String>), Error> {
    #[derive(serde::Deserialize)]
    struct PendingChat {
        chat_id: String,
    }

    let read_once = |flags| -> Result<(JournalSnapshotFence, Vec<String>), Error> {
        let connection = open_sqlite(journal, flags)?;
        connection.execute_batch("BEGIN DEFERRED")?;
        let fence = JournalSnapshotFence(connection);
        if state_table(&fence.0)?.is_none() {
            return Ok((fence, Vec::new()));
        }
        let mut ids = {
            let mut statement = fence
                .0
                .prepare("SELECT payload FROM chat_pending_observations")?;
            statement
                .query_map([], |row| row.get::<_, Vec<u8>>(0))?
                .map(|payload| Ok(serde_json::from_slice::<PendingChat>(&payload?)?.chat_id))
                .collect::<Result<Vec<_>, Error>>()?
        };
        ids.sort();
        ids.dedup();
        Ok((fence, ids))
    };

    match read_once(OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Err(error) if needs_rollback(&error) => read_once(OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|source| match source {
                Error::ChatJournal(_) => source,
                source => Error::ChatJournalBackupRecovery {
                    source: Box::new(source),
                },
            }),
        result => result,
    }
}

pub(crate) enum UpkeepJournalError {
    Journal(Error),
    Workspace(Error),
}

/// Runs `action` with the Chats whose history this device's journal accepted
/// but has not saved, while holding a SQLite snapshot lock on the sidecar so
/// concurrent journal admission cannot admit a deleted Chat undetected.
///
/// Reads every generation so a Workspace never forgets a Chat that an older
/// owner of the same file may still replay into it.
pub(crate) fn with_pending_chat_ids<T>(
    workspace: &mut Workspace,
    action: impl FnOnce(&mut Workspace, &[String]) -> Result<T, Error>,
) -> Result<T, UpkeepJournalError> {
    let journal = match workspace.connection.path().filter(|path| !path.is_empty()) {
        Some(path) => match workspace_lock::resolve(Path::new(path)) {
            Ok(resolved) => Some(journal_path(&resolved)),
            Err(error) => return Err(UpkeepJournalError::Journal(error)),
        },
        None => None,
    };
    let Some(journal) = journal else {
        return action(workspace, &[]).map_err(UpkeepJournalError::Workspace);
    };
    match journal.try_exists() {
        Ok(true) => {}
        Ok(false) => return action(workspace, &[]).map_err(UpkeepJournalError::Workspace),
        Err(error) => return Err(UpkeepJournalError::Journal(error.into())),
    }
    let (fence, pending) =
        open_fenced_pending_snapshot(&journal).map_err(UpkeepJournalError::Journal)?;
    let result = action(workspace, &pending);
    drop(fence);
    result.map_err(UpkeepJournalError::Workspace)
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
    /// Captures the accepted position without checking out a Workspace session.
    pub fn capture(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::capture_at(path.as_ref()).map_err(unavailable)
    }

    fn capture_at(path: &Path) -> Result<Self, Error> {
        let path = workspace_lock::resolve(path)?;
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
            let generation = match read_workspace_generation(&cutoff.path) {
                Err(error) if needs_rollback(&error) => {
                    cutoff.recover_workspace_rollback()?;
                    read_workspace_generation(&cutoff.path)?
                }
                result => result?,
            };
            let Some(generation) = generation else {
                return Ok(cutoff);
            };
            let key = JournalKey::for_workspace(&cutoff.path, file, &generation)?;
            if let Some((id, accepted)) = read_cutoff(&journal, &key)? {
                cutoff.journal = Some(id);
                cutoff.accepted = accepted;
            }
            cutoff.generation = Some(generation);
            cutoff.verify_path(&cutoff.path)?;
        }
        Ok(cutoff)
    }

    fn recover_workspace_rollback(&self) -> Result<(), Error> {
        let lock = workspace_lock::lock_file(&self.path)?;
        FileExt::try_lock_shared(&lock).map_err(|source| {
            if source.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
                Error::RestoreLock { source }
            } else {
                source.into()
            }
        })?;
        self.verify_file(&self.path)?;
        // Reading the schema with write access lets SQLite roll back the
        // interrupted transaction. Close the connection before reading the sidecar.
        let database = open_sqlite(&self.path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        database.pragma_query_value(None, "schema_version", |row| row.get::<_, i64>(0))?;
        Ok(())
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
                error_kind = result.as_ref().err().map(|error| error.diagnostic_name()),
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
        read_backup_journal(&journal_path(&self.path), |snapshot| {
            let table = state_table(snapshot)?.ok_or_else(|| journal_error(WORKSPACE_REPLACED))?;
            let settled: u64 = snapshot.query_row(
                &format!("SELECT settled FROM {table} WHERE journal_id = ?1"),
                [journal],
                |row| row.get(0),
            )?;
            Ok(settled >= self.accepted)
        })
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
        let path = workspace_lock::resolve(path.as_ref())?;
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
    batch: Arc<ChatObservationBatch>,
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
#[derive(Clone, PartialEq)]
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
        self.apply_journaled_chat_batch_with_replies(entry)
            .map(|result| result.position)
    }

    /// Applies or replays the batch with its original settlement replies.
    pub fn apply_journaled_chat_batch_with_replies(
        &mut self,
        entry: &JournaledChatBatch,
    ) -> Result<observation_batch::AppliedChatObservations, Error> {
        if workspace_path(self)? != entry.workspace.path || !entry.workspace.still_at_path()? {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        self.with_chat_busy_timeout(Duration::from_millis(100), |workspace| {
            workspace.chat_write(|connection| {
                if workspace_generation(connection)? != entry.workspace.generation {
                    return Err(journal_error(WORKSPACE_REPLACED));
                }
                let previous = connection
                    .prepare_cached(
                        "SELECT change_position FROM chat_observation_receipts WHERE batch_id = ?1",
                    )?
                    .query_row([&entry.id], |row| row.get(0))
                    .optional()?;
                if let Some(previous) = previous {
                    return observation_batch::applied(connection, &entry.batch, previous);
                }
                let position = observation_batch::apply(connection, &entry.batch)?;
                connection
                    .prepare_cached("INSERT INTO chat_observation_receipts VALUES (?1, ?2)")?
                    .execute(params![entry.id, position])?;
                observation_batch::applied(connection, &entry.batch, position)
            })
        })
    }

    /// Applies or replays multiple contiguous batches in one Workspace transaction, checking
    /// file identity once and trimming `chat_changes` once per affected Chat.
    pub fn apply_journaled_chat_batches_with_replies<E: Borrow<JournaledChatBatch>>(
        &mut self,
        entries: &[E],
    ) -> Result<Vec<observation_batch::AppliedChatObservations>, Error> {
        let Some(first) = entries.first().map(Borrow::borrow) else {
            return Ok(Vec::new());
        };
        if workspace_path(self)? != first.workspace.path || !first.workspace.still_at_path()? {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        for entry in entries.iter().skip(1) {
            if entry.borrow().workspace != first.workspace {
                return Err(journal_error(WORKSPACE_REPLACED));
            }
        }
        self.with_chat_busy_timeout(Duration::from_millis(100), |workspace| {
            workspace.chat_write(|connection| {
                if workspace_generation(connection)? != first.workspace.generation {
                    return Err(journal_error(WORKSPACE_REPLACED));
                }
                let mut results = Vec::with_capacity(entries.len());
                let mut trimmed_chats: Vec<&str> = Vec::new();
                for entry in entries {
                    let entry = entry.borrow();
                    let previous = connection
                        .prepare_cached(
                            "SELECT change_position FROM chat_observation_receipts WHERE batch_id = ?1",
                        )?
                        .query_row([&entry.id], |row| row.get(0))
                        .optional()?;
                    if let Some(previous) = previous {
                        results.push(observation_batch::applied(
                            connection,
                            &entry.batch,
                            previous,
                        )?);
                        continue;
                    }
                    let position = apply_batch_without_trim(connection, &entry.batch)?;
                    connection
                        .prepare_cached("INSERT INTO chat_observation_receipts VALUES (?1, ?2)")?
                        .execute(params![entry.id, position])?;
                    let chat_id = entry.batch.chat_id.as_str();
                    if !trimmed_chats.contains(&chat_id) {
                        trimmed_chats.push(chat_id);
                    }
                    results.push(observation_batch::applied(
                        connection,
                        &entry.batch,
                        position,
                    )?);
                }
                for chat_id in trimmed_chats {
                    super::trim(connection, chat_id)?;
                }
                Ok(results)
            })
        })
    }

    fn matches_journal_workspace(&self, bound: &JournalWorkspace) -> Result<bool, Error> {
        Ok(workspace_path(self)? == bound.path
            && bound.still_at_path()?
            && workspace_generation(&self.connection)? == bound.generation)
    }

    /// Whether an opened Workspace is still the one bound to the Chat journal owner.
    pub fn matches_chat_journal(&self, journal: &ChatJournal) -> Result<bool, Error> {
        self.matches_journal_workspace(&journal.workspace)
    }
}

fn apply_batch_without_trim(
    connection: &Connection,
    batch: &ChatObservationBatch,
) -> Result<i64, Error> {
    let chat_id = &batch.chat_id;
    super::ensure_chat_exists(connection, chat_id)?;
    if batch.pause_queue {
        super::set_queue_paused(connection, chat_id, true)?;
        super::log(connection, chat_id, "chat", chat_id)?;
    }
    let mut start = batch.turn_start.clone();
    let mut end = batch.turn_end.clone();
    for observation in &batch.observations {
        crate::write_scope::run_savepoint(connection, || {
            let receipt = match observation {
                super::ChatObservation::TurnStarted { .. } => start.as_mut(),
                super::ChatObservation::TurnEnded { .. }
                | super::ChatObservation::CaptureAgentChanges { .. } => end.as_mut(),
                _ => None,
            };
            if let Err(error) = super::observe(connection, chat_id, observation, receipt) {
                let Error::Chat(reason) = error else {
                    return Err(error);
                };
                crate::write_scope::rewind_savepoint(connection)?;
                super::observe(
                    connection,
                    chat_id,
                    &super::ChatObservation::Notice {
                        notice_id: Uuid::new_v4().to_string(),
                        text: format!("An observation was not recorded: {reason}"),
                        from_harness: false,
                    },
                    None,
                )?;
            }
            Ok(())
        })?;
    }
    if let Some(loss) = &batch.runtime_loss {
        super::lose_contact(
            connection,
            chat_id,
            &loss.detail,
            &loss.ending,
            end.as_mut(),
            false, // The live broker settles its own connector approvals.
        )?;
    }
    super::head(connection)
}

/// The sole owner of a Workspace path's durable Chat journal.
pub struct ChatJournal {
    connection: Connection,
    _owner: File,
    owner_file: FileIdentity,
    sidecar_file: FileIdentity,
    workspace: JournalWorkspace,
    key: String,
    max_bytes: usize,
    pending: Option<(usize, usize)>,
    generation_ensured: bool,
}

/// Lock-free predicate checking whether an opened Workspace still matches a journal's
/// currently bound path, file identity, and workspace generation.
pub type WorkspaceMatcher = Arc<dyn Fn(&Workspace) -> Result<bool, Error> + Send + Sync>;

impl ChatJournal {
    pub fn open(workspace: &Workspace, max_bytes: usize) -> Result<Self, Error> {
        Self::open_for(workspace, max_bytes).map_err(unavailable)
    }

    /// Reports SQLite contention immediately after opening, so the Chat host can
    /// retry without holding the journal connection during the wait.
    pub fn open_without_busy_wait(workspace: &Workspace, max_bytes: usize) -> Result<Self, Error> {
        let journal = Self::open(workspace, max_bytes)?;
        journal
            .connection
            .busy_timeout(Duration::ZERO)
            .map_err(|error| unavailable(error.into()))?;
        Ok(journal)
    }

    fn open_for(workspace: &Workspace, max_bytes: usize) -> Result<Self, Error> {
        let workspace = JournalWorkspace::from_workspace(workspace)?;
        let key =
            JournalKey::for_workspace(&workspace.path, &workspace.file, &workspace.generation)?;
        let owner_path = owner_path(&workspace.path);
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&owner_path)?;
        FileExt::try_lock_exclusive(&owner).map_err(|error| {
            if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
                journal_error("Another ticketd process owns this Workspace's Chat journal. Close it and retry.")
            } else {
                error.into()
            }
        })?;
        let owner_file =
            file_identity(&owner_path)?.ok_or_else(|| journal_error(JOURNAL_REPLACED))?;
        #[cfg(unix)]
        if FileIdentity::from_unix_metadata(&owner.metadata()?) != owner_file {
            return Err(journal_error(JOURNAL_REPLACED));
        }
        let path = journal_path(&workspace.path);
        if !path.try_exists()? {
            let parent = path
                .parent()
                .ok_or_else(|| journal_error(WORKSPACE_REPLACED))?;
            // Publish the private empty file after closing its raw descriptor.
            // Once visible, a concurrent backup can take an SQLite read lock.
            let staged = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
            match staged.persist_noclobber(&path) {
                Ok(()) => {}
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.error.into()),
            }
        }
        let sidecar_file = file_identity(&path)?.ok_or_else(|| journal_error(JOURNAL_REPLACED))?;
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
        Self::prepare_schema(&mut connection, &key)?;
        let journal = Self {
            connection,
            _owner: owner,
            owner_file,
            sidecar_file,
            workspace,
            key: key.value,
            max_bytes,
            pending: None,
            generation_ensured: false,
        };
        journal.verify_files_at_path()?;
        Ok(journal)
    }

    fn prepare_schema(connection: &mut Connection, key: &JournalKey) -> Result<(), Error> {
        match state_table(connection)? {
            None => {
                let transaction = connection.transaction()?;
                transaction.execute_batch(
                    "CREATE TABLE chat_pending_journals (
                        generation TEXT PRIMARY KEY NOT NULL,
                        journal_id TEXT UNIQUE NOT NULL,
                        accepted INTEGER NOT NULL DEFAULT 0,
                        settled INTEGER NOT NULL DEFAULT 0 CHECK (settled <= accepted)
                    );
                    CREATE TABLE chat_pending_observations (
                        position INTEGER PRIMARY KEY AUTOINCREMENT,
                        generation TEXT NOT NULL REFERENCES chat_pending_journals(generation),
                        batch_id TEXT UNIQUE NOT NULL,
                        payload BLOB NOT NULL
                    );
                    CREATE INDEX chat_pending_generation ON chat_pending_observations(generation, position);
                    PRAGMA user_version = 2;",
                )?;
                transaction.commit()?;
            }
            Some(LEGACY_STATE_TABLE) => {
                let transaction =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                // An older owner becomes unable to settle any remaining tail
                // after the table rename. Leave v1 available unless this owner
                // can look up every pending batch by its own file identity.
                let cannot_replay: bool = transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_pending_state WHERE settled < accepted
                                   AND (?2 OR generation <> ?1))",
                    params![key.value, key.btrfs],
                    |row| row.get(0),
                )?;
                if cannot_replay {
                    return Err(journal_error(LEGACY_JOURNAL_PENDING));
                }
                // The old backup reader did not check the version. Rename the
                // table so it rejects this journal instead of reading position zero.
                transaction.execute_batch(
                    "ALTER TABLE chat_pending_state RENAME TO chat_pending_journals;
                     PRAGMA user_version = 2;",
                )?;
                transaction.commit()?;
            }
            Some(table) => {
                key.verify_legacy(connection, table)?;
            }
        }
        Ok(())
    }

    /// A supported restore always stages a different database file before installation.
    pub fn workspace_still_at_path(&self) -> Result<bool, Error> {
        self.workspace.still_at_path()
    }

    /// Returns a lock-free predicate checking whether this journal's currently bound
    /// Workspace file still resides at its canonical path with the same file identity.
    pub fn workspace_watch(&self) -> Arc<dyn Fn() -> Result<bool, Error> + Send + Sync> {
        let path = self.workspace.path.clone();
        let file = self.workspace.file.clone();
        Arc::new(move || Ok(file_identity(&path)?.as_ref() == Some(&file)))
    }

    /// Returns a lock-free predicate checking whether an opened Workspace still matches
    /// this journal's currently bound path, file identity, and workspace generation.
    pub fn workspace_matcher(&self) -> WorkspaceMatcher {
        let bound = self.workspace.clone();
        Arc::new(move |workspace| workspace.matches_journal_workspace(&bound))
    }

    fn verify_files_at_path(&self) -> Result<(), Error> {
        Self::verify_files(&self.workspace, &self.owner_file, &self.sidecar_file)
    }

    fn verify_files(
        workspace: &JournalWorkspace,
        owner_file: &FileIdentity,
        sidecar_file: &FileIdentity,
    ) -> Result<(), Error> {
        if file_identity(&owner_path(&workspace.path))?.as_ref() != Some(owner_file)
            || file_identity(&journal_path(&workspace.path))?.as_ref() != Some(sidecar_file)
        {
            return Err(journal_error(JOURNAL_REPLACED));
        }
        Ok(())
    }

    fn verify_target(
        workspace: &JournalWorkspace,
        owner_file: &FileIdentity,
        sidecar_file: &FileIdentity,
    ) -> Result<(), Error> {
        Self::verify_files(workspace, owner_file, sidecar_file)?;
        if crate::restore::pending(&workspace.path) {
            return Err(Error::RestoreLock {
                source: fs2::lock_contended_error(),
            });
        }
        if !workspace.still_at_path()? {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        Ok(())
    }

    /// Confirms that this journal owner and its bound Workspace still live at the path.
    pub fn verify_admission_target(&self) -> Result<(), Error> {
        Self::verify_target(&self.workspace, &self.owner_file, &self.sidecar_file)
    }

    /// Associates this owner with a replacement at the same path. Existing pending data
    /// remains addressable only by the original generation.
    pub fn rebind(&mut self, workspace: &Workspace) -> Result<(), Error> {
        let next = JournalWorkspace::from_workspace(workspace)?;
        if next.path != self.workspace.path {
            return Err(journal_error(WORKSPACE_REPLACED));
        }
        // An external directory exchange may replace the sidecar and owner
        // along with the Workspace, while this owner still holds the old files.
        self.verify_files_at_path()?;
        let key = JournalKey::for_workspace(&next.path, &next.file, &next.generation)?;
        key.verify_legacy(&self.connection, STATE_TABLE)?;
        self.key = key.value;
        self.workspace = next;
        self.invalidate_cache();
        Ok(())
    }

    fn invalidate_cache(&mut self) {
        self.pending = None;
        self.generation_ensured = false;
    }

    /// Requires a new local SQLite write before the host can recover admission.
    pub fn check_writable(&mut self) -> Result<(), Error> {
        self.check_admission().map_err(unavailable)
    }

    fn check_admission(&mut self) -> Result<(), Error> {
        self.verify_admission_target()?;
        let pending = self.pending;
        let generation_ensured = self.generation_ensured;
        let result = (|| -> Result<(usize, usize), Error> {
            let transaction = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            Self::verify_target(&self.workspace, &self.owner_file, &self.sidecar_file)?;
            let (count, bytes) = match pending {
                Some(cached) => cached,
                None => Self::query_pending(&transaction, &self.key)?,
            };
            Self::check_room(count, bytes, self.max_bytes, 1)?;
            if !generation_ensured {
                Self::ensure_generation(&transaction, &self.key)?;
            }
            // Touch a page on every probe without advancing the cutoff.
            transaction.execute_batch(
                "CREATE TABLE IF NOT EXISTS chat_pending_write_probe (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    bit INTEGER NOT NULL CHECK (bit IN (0, 1))
                );
                INSERT INTO chat_pending_write_probe VALUES (1, 0)
                ON CONFLICT (id) DO UPDATE SET bit = 1 - bit;",
            )?;
            transaction.commit()?;
            Ok((count, bytes))
        })();
        match result {
            Ok((count, bytes)) => {
                self.pending = Some((count, bytes));
                self.generation_ensured = true;
                self.verify_admission_target()?;
                Ok(())
            }
            Err(error) => {
                self.invalidate_cache();
                Err(error)
            }
        }
    }

    pub fn accept(&mut self, batch: impl Borrow<ChatObservationBatch>) -> Result<u64, Error> {
        let payload =
            serde_json::to_vec(batch.borrow()).map_err(|error| unavailable(error.into()))?;
        self.append_encoded(&payload).map_err(unavailable)
    }

    pub fn accept_encoded(&mut self, payload: &[u8]) -> Result<u64, Error> {
        self.append_encoded(payload).map_err(unavailable)
    }

    /// Accepts the maximal non-empty contiguous prefix of `payloads` that fits within
    /// the journal's pending batch and byte limits in one `synchronous = EXTRA` sidecar
    /// transaction. Returns `LIMIT_REACHED` only when even the first payload does not fit.
    pub fn accept_encoded_batch(&mut self, payloads: &[&[u8]]) -> Result<Vec<u64>, Error> {
        self.append_encoded_batch(payloads).map_err(unavailable)
    }

    fn append_encoded(&mut self, payload: &[u8]) -> Result<u64, Error> {
        self.verify_admission_target()?;
        let pending = self.pending;
        let generation_ensured = self.generation_ensured;
        let result = (|| -> Result<(u64, usize, usize), Error> {
            let transaction = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            Self::verify_target(&self.workspace, &self.owner_file, &self.sidecar_file)?;
            let (count, bytes) = match pending {
                Some(cached) => cached,
                None => Self::query_pending(&transaction, &self.key)?,
            };
            Self::check_room(count, bytes, self.max_bytes, payload.len())?;
            if !generation_ensured {
                Self::ensure_generation(&transaction, &self.key)?;
            }
            let position: u64 = transaction
                .prepare_cached(
                    "INSERT INTO chat_pending_observations (generation, batch_id, payload)
                     VALUES (?1, ?2, ?3) RETURNING position",
                )?
                .query_row(
                    params![self.key, Uuid::new_v4().to_string(), payload],
                    |row| row.get(0),
                )?;
            transaction
                .prepare_cached(
                    "UPDATE chat_pending_journals SET accepted = ?2 WHERE generation = ?1",
                )?
                .execute(params![self.key, position])?;
            transaction.commit()?;
            Ok((position, count, bytes))
        })();
        match result {
            Ok((position, count, bytes)) => {
                self.pending = Some((count.saturating_add(1), bytes.saturating_add(payload.len())));
                self.generation_ensured = true;
                self.verify_admission_target()?;
                Ok(position)
            }
            Err(error) => {
                self.invalidate_cache();
                Err(error)
            }
        }
    }

    fn append_encoded_batch(&mut self, payloads: &[&[u8]]) -> Result<Vec<u64>, Error> {
        match payloads {
            [] => return Ok(Vec::new()),
            [single] => return self.append_encoded(single).map(|position| vec![position]),
            _ => {}
        }
        self.verify_admission_target()?;
        let pending = self.pending;
        let generation_ensured = self.generation_ensured;
        let result = (|| -> Result<(Vec<u64>, usize, usize), Error> {
            let transaction = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            Self::verify_target(&self.workspace, &self.owner_file, &self.sidecar_file)?;
            let (mut count, mut bytes) = match pending {
                Some(cached) => cached,
                None => Self::query_pending(&transaction, &self.key)?,
            };
            let mut fit_count = 0usize;
            for payload in payloads {
                if Self::check_room(count, bytes, self.max_bytes, payload.len()).is_err() {
                    break;
                }
                count = count.saturating_add(1);
                bytes = bytes.saturating_add(payload.len());
                fit_count += 1;
            }
            if fit_count == 0 {
                return Err(journal_error(LIMIT_REACHED));
            }
            if !generation_ensured {
                Self::ensure_generation(&transaction, &self.key)?;
            }
            let mut positions = Vec::with_capacity(fit_count);
            {
                let mut insert = transaction.prepare_cached(
                    "INSERT INTO chat_pending_observations (generation, batch_id, payload)
                     VALUES (?1, ?2, ?3) RETURNING position",
                )?;
                for payload in payloads.iter().take(fit_count) {
                    let position: u64 = insert.query_row(
                        params![self.key, Uuid::new_v4().to_string(), *payload],
                        |row| row.get(0),
                    )?;
                    positions.push(position);
                }
            }
            if let Some(&last_position) = positions.last() {
                transaction
                    .prepare_cached(
                        "UPDATE chat_pending_journals SET accepted = ?2 WHERE generation = ?1",
                    )?
                    .execute(params![self.key, last_position])?;
            }
            transaction.commit()?;
            Ok((positions, count, bytes))
        })();
        match result {
            Ok((positions, count, bytes)) => {
                self.pending = Some((count, bytes));
                self.generation_ensured = true;
                self.verify_admission_target()?;
                Ok(positions)
            }
            Err(error) => {
                self.invalidate_cache();
                Err(error)
            }
        }
    }

    fn query_pending(connection: &Connection, key: &str) -> Result<(usize, usize), Error> {
        // Older generations retain their accepted tails independently of the current budget.
        Ok(connection
            .prepare_cached(
                "SELECT count(*), coalesce(sum(length(payload)), 0) FROM chat_pending_observations
                 WHERE generation = ?1",
            )?
            .query_row([key], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    fn check_room(
        count: usize,
        bytes: usize,
        max_bytes: usize,
        incoming: usize,
    ) -> Result<(), Error> {
        if count >= MAX_PENDING_BATCHES || incoming > max_bytes.saturating_sub(bytes) {
            return Err(journal_error(LIMIT_REACHED));
        }
        Ok(())
    }

    fn ensure_generation(connection: &Connection, key: &str) -> Result<(), Error> {
        connection
            .prepare_cached(
                "INSERT INTO chat_pending_journals (generation, journal_id) VALUES (?1, ?2)
                 ON CONFLICT (generation) DO NOTHING",
            )?
            .execute(params![key, Uuid::new_v4().to_string()])?;
        Ok(())
    }

    pub fn first(&self) -> Result<Option<JournaledChatBatch>, Error> {
        self.first_pending().map_err(unavailable)
    }

    /// Reads the oldest pending batch, reusing an in-memory copy when the sidecar's
    /// head position matches `cached` so the JSON payload BLOB need not be re-read or parsed.
    pub fn first_cached(
        &self,
        cached: impl FnOnce(u64) -> Option<Arc<ChatObservationBatch>>,
    ) -> Result<Option<JournaledChatBatch>, Error> {
        self.first_pending_cached(cached).map_err(unavailable)
    }

    fn first_pending(&self) -> Result<Option<JournaledChatBatch>, Error> {
        let pending = self
            .connection
            .prepare_cached(
                "SELECT position, batch_id, payload FROM chat_pending_observations
                 WHERE generation = ?1 ORDER BY position LIMIT 1",
            )?
            .query_row([&self.key], |row| {
                Ok((
                    row.get::<_, u64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .optional()?;
        pending
            .map(|(position, id, payload)| {
                Ok(JournaledChatBatch {
                    position,
                    id,
                    batch: Arc::new(serde_json::from_slice(&payload)?),
                    workspace: self.workspace.clone(),
                })
            })
            .transpose()
    }

    fn first_pending_cached(
        &self,
        cached: impl FnOnce(u64) -> Option<Arc<ChatObservationBatch>>,
    ) -> Result<Option<JournaledChatBatch>, Error> {
        let head = self
            .connection
            .prepare_cached(
                "SELECT position, batch_id FROM chat_pending_observations
                 WHERE generation = ?1 ORDER BY position LIMIT 1",
            )?
            .query_row([&self.key], |row| {
                Ok((row.get::<_, u64>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?;
        let Some((position, id)) = head else {
            return Ok(None);
        };
        let batch = if let Some(batch) = cached(position) {
            batch
        } else {
            let payload: Vec<u8> = self
                .connection
                .prepare_cached(
                    "SELECT payload FROM chat_pending_observations
                     WHERE generation = ?1 AND position = ?2",
                )?
                .query_row(params![&self.key, position], |row| row.get(0))?;
            Arc::new(serde_json::from_slice(&payload)?)
        };
        Ok(Some(JournaledChatBatch {
            position,
            id,
            batch,
            workspace: self.workspace.clone(),
        }))
    }

    /// Reads up to `max_entries` oldest pending batches (bounded by `max_bytes`, always
    /// returning at least the head entry when non-empty), reusing in-memory copies when
    /// `cached` matches their positions.
    pub fn peek_batch_cached(
        &self,
        max_entries: usize,
        max_bytes: usize,
        cached: impl FnMut(u64) -> Option<Arc<ChatObservationBatch>>,
    ) -> Result<Vec<JournaledChatBatch>, Error> {
        self.peek_pending_batch_cached(max_entries, max_bytes, cached)
            .map_err(unavailable)
    }

    fn peek_pending_batch_cached(
        &self,
        max_entries: usize,
        max_bytes: usize,
        mut cached: impl FnMut(u64) -> Option<Arc<ChatObservationBatch>>,
    ) -> Result<Vec<JournaledChatBatch>, Error> {
        if max_entries == 0 {
            return Ok(Vec::new());
        }
        let rows: Vec<(u64, String, usize)> = {
            let mut statement = self.connection.prepare_cached(
                "SELECT position, batch_id, length(payload) FROM chat_pending_observations
                 WHERE generation = ?1 ORDER BY position LIMIT ?2",
            )?;
            statement
                .query_map(params![&self.key, max_entries as i64], |row| {
                    Ok((
                        row.get::<_, u64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, usize>(2)?,
                    ))
                })?
                .collect::<Result<_, _>>()?
        };
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let mut selected: Vec<(u64, String, Option<Arc<ChatObservationBatch>>)> =
            Vec::with_capacity(rows.len());
        let mut miss_positions: Vec<u64> = Vec::new();
        let mut total_bytes = 0usize;
        for (position, id, payload_len) in rows {
            if !selected.is_empty() && total_bytes.saturating_add(payload_len) > max_bytes {
                break;
            }
            total_bytes = total_bytes.saturating_add(payload_len);
            let batch = cached(position);
            if batch.is_none() {
                miss_positions.push(position);
            }
            selected.push((position, id, batch));
        }
        let mut missing_payloads: HashMap<u64, Vec<u8>> = HashMap::new();
        match miss_positions.as_slice() {
            [] => {}
            [position] => {
                let position = *position;
                let payload: Vec<u8> = self
                    .connection
                    .prepare_cached(
                        "SELECT payload FROM chat_pending_observations
                         WHERE generation = ?1 AND position = ?2",
                    )?
                    .query_row(params![&self.key, position], |row| row.get(0))?;
                missing_payloads.insert(position, payload);
            }
            positions => {
                let positions_json = serde_json::to_string(positions)?;
                let mut statement = self.connection.prepare_cached(
                    "SELECT position, payload FROM chat_pending_observations
                     WHERE generation = ?1 AND position IN (SELECT value FROM json_each(?2))",
                )?;
                let mut payload_rows = statement.query(params![&self.key, &positions_json])?;
                missing_payloads.reserve(positions.len());
                while let Some(row) = payload_rows.next()? {
                    missing_payloads.insert(row.get(0)?, row.get(1)?);
                }
            }
        }
        let mut entries = Vec::with_capacity(selected.len());
        for (position, id, cached_batch) in selected {
            let batch = match cached_batch {
                Some(batch) => batch,
                None => {
                    let payload = missing_payloads
                        .remove(&position)
                        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                    Arc::new(serde_json::from_slice(&payload)?)
                }
            };
            entries.push(JournaledChatBatch {
                position,
                id,
                batch,
                workspace: self.workspace.clone(),
            });
        }
        Ok(entries)
    }

    pub fn confirm(&mut self, position: u64) -> Result<(), Error> {
        self.retire(position).map_err(unavailable)
    }

    /// Confirms a contiguous prefix `first..=last` (with `expected_count` entries) in one
    /// `synchronous = EXTRA` sidecar transaction.
    pub fn confirm_batch(
        &mut self,
        first: u64,
        last: u64,
        expected_count: usize,
    ) -> Result<(), Error> {
        self.retire_batch(first, last, expected_count)
            .map_err(unavailable)
    }

    fn retire(&mut self, position: u64) -> Result<(), Error> {
        let result = (|| -> Result<usize, Error> {
            let transaction = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let retired_bytes: Option<usize> = transaction
                .prepare_cached(
                    "DELETE FROM chat_pending_observations WHERE generation = ?1 AND position = ?2
                     AND position = (SELECT min(position) FROM chat_pending_observations WHERE generation = ?1)
                     RETURNING length(payload)",
                )?
                .query_row(params![self.key, position], |row| row.get(0))
                .optional()?;
            let Some(retired_bytes) = retired_bytes else {
                return Err(journal_error("Chat history was confirmed out of order."));
            };
            transaction
                .prepare_cached(
                    "UPDATE chat_pending_journals SET settled = ?2 WHERE generation = ?1",
                )?
                .execute(params![self.key, position])?;
            transaction.commit()?;
            Ok(retired_bytes)
        })();
        match result {
            Ok(retired_bytes) => {
                if let Some((count, bytes)) = self.pending {
                    self.pending =
                        Some((count.saturating_sub(1), bytes.saturating_sub(retired_bytes)));
                }
                Ok(())
            }
            Err(error) => {
                self.invalidate_cache();
                Err(error)
            }
        }
    }

    fn retire_batch(&mut self, first: u64, last: u64, expected_count: usize) -> Result<(), Error> {
        if expected_count == 0 || first > last {
            return Err(journal_error("Chat history was confirmed out of order."));
        }
        let result = (|| -> Result<(usize, usize), Error> {
            let transaction = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let min_pos: Option<u64> = transaction
                .prepare_cached(
                    "SELECT min(position) FROM chat_pending_observations WHERE generation = ?1",
                )?
                .query_row([&self.key], |row| row.get(0))?;
            if min_pos != Some(first) {
                return Err(journal_error("Chat history was confirmed out of order."));
            }
            let (removed, retired_bytes) = {
                let mut statement = transaction.prepare_cached(
                    "DELETE FROM chat_pending_observations
                     WHERE generation = ?1 AND position >= ?2 AND position <= ?3
                     RETURNING length(payload)",
                )?;
                let mut rows = statement.query(params![self.key, first, last])?;
                let mut removed = 0usize;
                let mut retired_bytes = 0usize;
                while let Some(row) = rows.next()? {
                    removed += 1;
                    retired_bytes = retired_bytes.saturating_add(row.get::<_, usize>(0)?);
                }
                (removed, retired_bytes)
            };
            if removed != expected_count {
                return Err(journal_error("Chat history was confirmed out of order."));
            }
            transaction
                .prepare_cached(
                    "UPDATE chat_pending_journals SET settled = ?2 WHERE generation = ?1",
                )?
                .execute(params![self.key, last])?;
            transaction.commit()?;
            Ok((removed, retired_bytes))
        })();
        match result {
            Ok((removed, retired_bytes)) => {
                if let Some((count, bytes)) = self.pending {
                    self.pending = Some((
                        count.saturating_sub(removed),
                        bytes.saturating_sub(retired_bytes),
                    ));
                }
                Ok(())
            }
            Err(error) => {
                self.invalidate_cache();
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Chat, ChatObservation, NewChat};

    fn workspace_with_chat(path: &Path) -> (Workspace, Chat) {
        let mut workspace = Workspace::open(path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: path.parent().unwrap().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        (workspace, chat)
    }

    fn notice_batch(chat: Chat) -> ChatObservationBatch {
        ChatObservationBatch::new(
            chat.id,
            vec![ChatObservation::Notice {
                notice_id: "accepted-notice".into(),
                text: "Accepted prefix".into(),
                from_harness: true,
            }],
        )
    }

    #[test]
    fn a_sub_agent_settlement_replays_its_own_reply_after_a_later_acceptance() {
        use crate::{ChatItem, ChatSubAgentInputOutcome, ChatSubmissionIntent};

        let dir = tempfile::tempdir().unwrap();
        let (mut workspace, chat) = workspace_with_chat(&dir.path().join("workspace.sqlite3"));
        workspace
            .record_chat_observations(
                &chat.id,
                vec![ChatObservation::SubAgentStarted {
                    native_id: "child".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: Some("run".into()),
                    background: true,
                    payload: "{}".into(),
                }],
            )
            .unwrap();
        workspace
            .begin_chat_sub_agent_input(
                &chat.id,
                "child",
                "attempt",
                "Check the result",
                ChatSubmissionIntent::Steer,
            )
            .unwrap();
        let settlement = |outcome, reply_id| {
            ChatObservationBatch::new(
                chat.id.clone(),
                vec![ChatObservation::SubAgentInputSettled {
                    native_id: "child".into(),
                    attempt_id: "attempt".into(),
                    outcome,
                    reply_id,
                }],
            )
        };
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let first = journal
            .accept(settlement(
                ChatSubAgentInputOutcome::Uncertain,
                Some("first-reply".into()),
            ))
            .unwrap();
        let entry = journal.first().unwrap().unwrap();
        let result = workspace
            .apply_journaled_chat_batch_with_replies(&entry)
            .unwrap();
        assert_eq!(result.sub_agent_replies, [("first-reply".into(), false)]);
        journal.confirm(first).unwrap();

        journal
            .accept(settlement(
                ChatSubAgentInputOutcome::Accepted {
                    native_run_id: "run".into(),
                },
                None,
            ))
            .unwrap();
        let later = journal.first().unwrap().unwrap();
        let accepted = workspace
            .apply_journaled_chat_batch_with_replies(&later)
            .unwrap();
        assert!(accepted.sub_agent_replies.is_empty());
        assert!(
            workspace
                .chat_snapshot(&chat.id, 50)
                .unwrap()
                .items
                .iter()
                .any(|item| matches!(item, ChatItem::Message(message)
                if message.native_sub_agent_run_id.as_deref() == Some("run")))
        );

        let replayed = workspace
            .apply_journaled_chat_batch_with_replies(&entry)
            .unwrap();
        assert_eq!(replayed.sub_agent_replies, result.sub_agent_replies);
        assert_eq!(replayed.position, result.position);
    }

    fn restore_development_schema(connection: &Connection) {
        connection
            .execute_batch(
                "ALTER TABLE chat_pending_journals RENAME TO chat_pending_state;
                 PRAGMA user_version = 1;",
            )
            .unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reading_the_journal_key_preserves_the_workspace_sqlite_lock() {
        const LOCKED_WORKSPACE: &str = "TICKETD_TEST_JOURNAL_KEY_LOCKED_WORKSPACE";
        if let Some(path) = std::env::var_os(LOCKED_WORKSPACE) {
            let contender = Connection::open(path).unwrap();
            contender.busy_timeout(Duration::ZERO).unwrap();
            assert!(matches!(
                contender.execute_batch("BEGIN IMMEDIATE"),
                Err(rusqlite::Error::SqliteFailure(failure, _))
                    if failure.code == rusqlite::ErrorCode::DatabaseBusy
            ));
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let identity = JournalWorkspace::from_workspace(&workspace).unwrap();
        workspace
            .connection
            .execute_batch("BEGIN IMMEDIATE")
            .unwrap();
        JournalKey::for_workspace(&identity.path, &identity.file, &identity.generation).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "chats::journal::tests::reading_the_journal_key_preserves_the_workspace_sqlite_lock",
            ])
            .env(LOCKED_WORKSPACE, &path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
    }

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

    const INTERRUPTED_DATABASE: &str = "TICKETD_TEST_INTERRUPTED_DATABASE";
    const INTERRUPTED_WRITE: &str = "TICKETD_TEST_INTERRUPTED_WRITE";
    const INTERRUPTED_EXIT: i32 = 42;

    #[test]
    #[ignore = "runs inside the hot rollback fixture"]
    fn exit_after_flushing_an_uncommitted_write() {
        let Some(path) = std::env::var_os(INTERRUPTED_DATABASE) else {
            return;
        };
        let write = std::env::var(INTERRUPTED_WRITE).unwrap();
        let mut connection =
            open_sqlite(Path::new(&path), OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
        connection
            .pragma_update(None, "synchronous", "EXTRA")
            .unwrap();
        let transaction = connection.transaction().unwrap();
        transaction.execute(&write, []).unwrap();
        // Flush the dirty database page and its rollback record before exiting
        // without running SQLite's transaction or connection destructors.
        transaction.cache_flush().unwrap();
        std::process::exit(INTERRUPTED_EXIT);
    }

    fn leave_hot_rollback(path: &Path, interrupted_write: &str) -> PathBuf {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "chats::journal::tests::exit_after_flushing_an_uncommitted_write",
            ])
            .env(INTERRUPTED_DATABASE, path)
            .env(INTERRUPTED_WRITE, interrupted_write)
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(INTERRUPTED_EXIT),
            "{}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );

        let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let error: Error = reader
            .pragma_query_value(None, "schema_version", |row| row.get::<_, i64>(0))
            .unwrap_err()
            .into();
        assert!(needs_rollback(&error));
        sibling(path, "-journal")
    }

    #[test]
    fn backup_recovers_a_hot_workspace_rollback_before_reading_the_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut workspace, chat) = workspace_with_chat(&path);
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let position = journal.accept(notice_batch(chat)).unwrap();
        workspace
            .apply_journaled_chat_batch(&journal.first().unwrap().unwrap())
            .unwrap();
        journal.confirm(position).unwrap();
        drop(journal);
        drop(workspace);

        let rollback = leave_hot_rollback(
            &path,
            "UPDATE chat_workspace_generation SET generation = 'interrupted-generation'",
        );
        let replacement = crate::session::lock_exclusive(&path, Duration::ZERO).unwrap();
        let error = ChatJournalCutoff::capture(&path).err().unwrap();
        assert_eq!(error.kind(), FailureKind::WorkspaceLocked);
        assert!(rollback.is_file());
        drop(replacement);

        let idle_holder = workspace_lock::lock_file(&path).unwrap();
        FileExt::try_lock_shared(&idle_holder).unwrap();
        let cutoff = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(cutoff.accepted(), position);
        assert!(cutoff.settled().unwrap());
        assert!(!rollback.exists());
        drop(idle_holder);

        let destination = dir.path().join("backup.sqlite3");
        Workspace::backup_file(&path, &destination).unwrap();
        assert!(destination.is_file());
    }

    #[test]
    fn backup_recovers_a_hot_rollback_before_reading_the_accepted_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut workspace, chat) = workspace_with_chat(&path);
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let position = journal.accept(notice_batch(chat)).unwrap();
        workspace
            .apply_journaled_chat_batch(&journal.first().unwrap().unwrap())
            .unwrap();
        journal.confirm(position).unwrap();
        drop(journal);
        drop(workspace);
        let rollback = leave_hot_rollback(
            &journal_path(&path),
            "UPDATE chat_pending_journals SET accepted = accepted + 1",
        );
        let cutoff = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(cutoff.accepted(), position);
        assert!(cutoff.settled().unwrap());
        assert!(!rollback.exists());
        let destination = dir.path().join("backup.sqlite3");
        Workspace::backup_file(&path, &destination).unwrap();
        assert!(destination.is_file());
    }

    #[test]
    fn a_hot_rollback_during_backup_keeps_the_original_settlement_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut workspace, chat) = workspace_with_chat(&path);
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let batch = notice_batch(chat);
        let position = journal.accept(batch.clone()).unwrap();
        workspace
            .apply_journaled_chat_batch(&journal.first().unwrap().unwrap())
            .unwrap();
        journal.confirm(position).unwrap();
        let original = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(original.accepted(), position);

        let pending = journal.accept(batch).unwrap();
        let later = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(later.accepted(), pending);
        drop(journal);
        let rollback = leave_hot_rollback(
            &journal_path(&path),
            "UPDATE chat_pending_journals SET settled = accepted",
        );

        let mut waiting = false;
        original.wait_for_settlement(|| waiting = true).unwrap();
        assert!(!waiting);
        assert!(!rollback.exists());
        assert!(!later.settled().unwrap());
    }

    #[test]
    fn a_legacy_backup_cutoff_survives_the_journal_owner_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut workspace, chat) = workspace_with_chat(&path);
        let identity = JournalWorkspace::from_workspace(&workspace).unwrap();
        let key = JournalKey::for_workspace(&identity.path, &identity.file, &identity.generation)
            .unwrap();
        if key.btrfs {
            // The v1 key is only safe to reopen on filesystems with stable device identity.
            return;
        }
        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let position = journal.accept(notice_batch(chat)).unwrap();
        restore_development_schema(&journal.connection);
        drop(journal);

        let cutoff = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(cutoff.accepted(), position);
        assert!(!cutoff.settled().unwrap());
        let replacement = JournalKey {
            value: serde_json::to_string(&(&identity.file, "replacement")).unwrap(),
            btrfs: false,
        };
        let mut connection = Connection::open(journal_path(&identity.path)).unwrap();
        assert!(matches!(
            ChatJournal::prepare_schema(&mut connection, &replacement),
            Err(Error::ChatJournal(detail)) if detail == LEGACY_JOURNAL_PENDING
        ));
        assert_eq!(state_table(&connection).unwrap(), Some(LEGACY_STATE_TABLE));
        drop(connection);

        let mut journal = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        assert_eq!(state_table(&journal.connection).unwrap(), Some(STATE_TABLE));
        let entry = journal.first().unwrap().unwrap();
        assert_eq!(entry.position(), position);
        workspace.apply_journaled_chat_batch(&entry).unwrap();
        journal.confirm(position).unwrap();
        assert!(cutoff.settled().unwrap());
        assert!(
            journal
                .connection
                .prepare("SELECT accepted FROM chat_pending_state")
                .is_err()
        );
    }

    #[test]
    fn an_ambiguous_btrfs_tail_keeps_the_legacy_journal_readable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (workspace, chat) = workspace_with_chat(&path);
        let identity = JournalWorkspace::from_workspace(&workspace).unwrap();
        let detected =
            JournalKey::for_workspace(&identity.path, &identity.file, &identity.generation)
                .unwrap();
        let on_btrfs = detected.btrfs;
        let (key, legacy_key) = if on_btrfs {
            (
                detected,
                serde_json::to_string(&(&identity.file, &identity.generation)).unwrap(),
            )
        } else {
            (
                JournalKey::btrfs(17, 42, None, &identity.generation).unwrap(),
                serde_json::json!([
                    {"created": null, "physical": {"Unix": {"device": 13, "inode": 42}}},
                    identity.generation
                ])
                .to_string(),
            )
        };
        let sidecar = journal_path(&identity.path);
        let mut connection = Connection::open(&sidecar).unwrap();
        ChatJournal::prepare_schema(&mut connection, &key).unwrap();
        restore_development_schema(&connection);
        connection
            .execute(
                "INSERT INTO chat_pending_state (generation, journal_id, accepted) VALUES (?1, 'old-owner', 1)",
                [&legacy_key],
            )
            .unwrap();
        let payload = serde_json::to_vec(&notice_batch(chat)).unwrap();
        connection
            .execute(
                "INSERT INTO chat_pending_observations (generation, batch_id, payload) VALUES (?1, 'pending', ?2)",
                params![legacy_key, payload],
            )
            .unwrap();

        assert!(matches!(
            ChatJournal::prepare_schema(&mut connection, &key),
            Err(Error::ChatJournal(detail)) if detail == LEGACY_JOURNAL_PENDING
        ));
        assert_eq!(state_table(&connection).unwrap(), Some(LEGACY_STATE_TABLE));
        assert!(matches!(
            read_cutoff(&sidecar, &key),
            Err(Error::ChatJournal(detail)) if detail == LEGACY_JOURNAL_PENDING
        ));

        // On Btrfs, exercise both complete entry points as well as the shared
        // sidecar paths, which also run on other test filesystems.
        if on_btrfs {
            assert!(matches!(
                ChatJournal::open(&workspace, 1024 * 1024),
                Err(Error::ChatJournal(detail)) if detail == LEGACY_JOURNAL_PENDING
            ));
            let backup = dir.path().join("backup.sqlite3");
            assert!(matches!(
                Workspace::backup_file(&path, &backup),
                Err(Error::ChatJournal(detail)) if detail == LEGACY_JOURNAL_PENDING
            ));
            assert!(!backup.exists());
        }

        // A replacement must leave the old schema and pending payload available
        // to a v1 owner that can still find the original file on its mount.
        let replacement = JournalKey::btrfs(19, 42, None, "replacement").unwrap();
        assert!(matches!(
            ChatJournal::prepare_schema(&mut connection, &replacement),
            Err(Error::ChatJournal(detail)) if detail == LEGACY_JOURNAL_PENDING
        ));
        assert_eq!(state_table(&connection).unwrap(), Some(LEGACY_STATE_TABLE));
        let retained = connection
            .query_row(
                "SELECT o.position, o.payload FROM chat_pending_observations o
                 JOIN chat_pending_state j ON j.generation = o.generation
                 WHERE j.journal_id = 'old-owner' AND j.accepted = 1 AND j.settled = 0
                   AND o.generation = ?1 AND o.batch_id = 'pending'",
                [&legacy_key],
                |row| Ok((row.get::<_, u64>(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .unwrap();
        assert_eq!(retained, (1, payload));

        // One earlier development build could already have renamed the table.
        connection
            .execute_batch(
                "ALTER TABLE chat_pending_state RENAME TO chat_pending_journals;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        assert!(matches!(
            read_cutoff(&sidecar, &key),
            Err(Error::ChatJournal(detail)) if detail == UPGRADED_LEGACY_BTRFS_TAIL
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rebind_rejects_a_journal_from_a_replaced_directory() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let staged = dir.path().join("staged");
        let retired = dir.path().join("retired");
        std::fs::create_dir(&live).unwrap();
        std::fs::create_dir(&staged).unwrap();
        let path = live.join("workspace.sqlite3");
        let (workspace, chat) = workspace_with_chat(&path);
        let mut owner = ChatJournal::open(&workspace, 1024 * 1024).unwrap();
        let position = owner.accept(notice_batch(chat)).unwrap();
        drop(workspace);

        let replacement = Workspace::open(staged.join("workspace.sqlite3")).unwrap();
        ChatJournal::open(&replacement, 1024 * 1024).unwrap();
        drop(replacement);
        std::fs::rename(&live, &retired).unwrap();
        std::fs::rename(&staged, &live).unwrap();

        let replacement = Workspace::open(&path).unwrap();
        assert!(!owner.workspace_still_at_path().unwrap());
        assert!(matches!(
            owner.rebind(&replacement),
            Err(Error::ChatJournal(detail)) if detail == JOURNAL_REPLACED
        ));
        assert_eq!(owner.first().unwrap().unwrap().position(), position);
        assert!(matches!(
            owner.verify_admission_target(),
            Err(Error::ChatJournal(detail)) if detail == JOURNAL_REPLACED
        ));
        assert!(matches!(
            owner.accept(ChatObservationBatch::new(
                "after-exchange".into(),
                vec![ChatObservation::Notice {
                    notice_id: "rejected-notice".into(),
                    text: "Must not accept after directory exchange".into(),
                    from_harness: true,
                }],
            )),
            Err(Error::ChatJournal(detail)) if detail == JOURNAL_REPLACED
        ));
        assert!(matches!(
            owner.check_writable(),
            Err(Error::ChatJournal(detail)) if detail == JOURNAL_REPLACED
        ));
        // Neither the retired owner nor the replacement sidecar accepted anything new.
        let retired_rows: i64 = owner
            .connection
            .query_row(
                "SELECT count(*) FROM chat_pending_observations",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(retired_rows, 1);
        assert_eq!(owner.first().unwrap().unwrap().position(), position);
        assert_eq!(ChatJournalCutoff::capture(&path).unwrap().accepted(), 0);
        let replacement_owner = ChatJournal::open(&replacement, 1024 * 1024).unwrap();
        assert!(replacement_owner.first().unwrap().is_none());
    }

    #[test]
    fn accept_fences_restore_locks_and_rejects_a_replaced_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let backup = dir.path().join("backup.sqlite3");
        let (mut workspace, chat) = workspace_with_chat(&path);
        workspace.backup(&backup).unwrap();
        let mut journal = ChatJournal::open_without_busy_wait(&workspace, 1024 * 1024).unwrap();
        let safety_cutoff = ChatJournalCutoff::capture(&path)
            .unwrap()
            .wait_for_settlement(|| {})
            .unwrap();
        drop(workspace);

        let restore_marker = sibling(&path, ".restore.json");
        std::fs::write(&restore_marker, b"{}").unwrap();
        let locked_error = journal.accept(notice_batch(chat.clone())).unwrap_err();
        assert_eq!(locked_error.kind(), FailureKind::WorkspaceLocked);
        let probe_error = journal.check_writable().unwrap_err();
        assert_eq!(probe_error.kind(), FailureKind::WorkspaceLocked);
        std::fs::remove_file(&restore_marker).unwrap();

        assert!(journal.first().unwrap().is_none());
        assert_eq!(ChatJournalCutoff::capture(&path).unwrap().accepted(), 0);

        Workspace::restore_at_cutoff(&path, &backup, &safety_cutoff).unwrap();
        assert!(matches!(
            journal.verify_admission_target(),
            Err(Error::ChatJournal(detail)) if detail == WORKSPACE_REPLACED
        ));
        assert!(matches!(
            journal.accept(notice_batch(chat)),
            Err(Error::ChatJournal(detail)) if detail == WORKSPACE_REPLACED
        ));
        assert!(matches!(
            journal.check_writable(),
            Err(Error::ChatJournal(detail)) if detail == WORKSPACE_REPLACED
        ));
        assert!(journal.first().unwrap().is_none());
    }

    #[test]
    fn upkeep_snapshot_fence_blocks_concurrent_journal_admission() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut workspace, chat) = workspace_with_chat(&path);
        let mut journal = ChatJournal::open_without_busy_wait(&workspace, 1024 * 1024).unwrap();
        let before = journal
            .accept(ChatObservationBatch::new(
                chat.id.clone(),
                vec![ChatObservation::Notice {
                    notice_id: "before-upkeep".into(),
                    text: "Already accepted".into(),
                    from_harness: true,
                }],
            ))
            .unwrap();
        let batch = ChatObservationBatch::new(
            chat.id.clone(),
            vec![ChatObservation::Notice {
                notice_id: "during-upkeep".into(),
                text: "Must wait until expiry finishes".into(),
                from_harness: true,
            }],
        );
        let observed = with_pending_chat_ids(&mut workspace, |_, pending| {
            assert_eq!(pending, [chat.id.as_str()]);
            let during = journal.accept(batch.clone()).unwrap_err();
            assert_eq!(during.kind(), FailureKind::WorkspaceLocked);
            Ok(pending.to_vec())
        });
        assert_eq!(observed.ok().as_deref(), Some(&[chat.id.clone()][..]));

        let after = journal.accept(batch).unwrap();
        assert_eq!(after, before + 1);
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
