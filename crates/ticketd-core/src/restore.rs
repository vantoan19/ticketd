//! Restore stages both resources, then uses atomic file replacement as its commit
//! point. A synced journal lets the next open resolve an interrupted root swap.
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ChatJournalCutoff, Error, SettledChatJournalCutoff, Workspace, backup, backup_archive,
    backup_review, chats::QUEUED_CHAT_INPUT, default_path, session,
};

/// The installed Workspace's safety copy (when a Workspace existed at the
/// destination) and any warning about the final directory sync.
pub struct RestoreOutcome {
    pub safety_backup: Option<PathBuf>,
    pub(crate) sync_error: Option<Box<Error>>,
}

impl RestoreOutcome {
    /// Convert the restore result for callers that can report a successful install
    /// together with its warning.
    pub fn from_installation(installation: Result<Option<PathBuf>, Error>) -> Result<Self, Error> {
        let (safety_backup, sync_error) = match installation {
            Ok(safety) => (safety, None),
            Err(Error::RestoreInstalled { safety, source }) => (safety, Some(source)),
            Err(error) => return Err(error),
        };
        Ok(Self {
            safety_backup,
            sync_error,
        })
    }

    /// Keep the install outcome if the next open or read fails.
    pub fn read_installed<T>(
        self,
        read: impl FnOnce() -> Result<T, Error>,
    ) -> Result<(T, Self), Error> {
        match read() {
            Ok(value) => Ok((value, self)),
            Err(source) => Err(Error::InstalledWorkspaceUnavailable {
                sync_warning: self.sync_warning(),
                safety: self.safety_backup,
                source: Box::new(source),
            }),
        }
    }

    pub fn sync_warning(&self) -> Option<String> {
        self.sync_error
            .as_ref()
            .map(|source| format!("The final Workspace directory sync failed ({source})."))
    }
}

#[cfg(feature = "test-restore-sync")]
thread_local! {
    static FAIL_FINAL_SYNC: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static FAIL_RECOVERY_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Inject one failure after the next restore installs its database on this thread.
#[cfg(feature = "test-restore-sync")]
pub fn fail_final_restore_sync_for_test() {
    FAIL_FINAL_SYNC.set(Some(false));
}

/// Also fail the directory sync when the next open tries to recover the installed restore.
#[cfg(feature = "test-restore-sync")]
pub fn fail_restore_sync_through_reopen_for_test() {
    FAIL_FINAL_SYNC.set(Some(true));
}

fn sync_after_install(parent: &Path) -> Result<(), Error> {
    #[cfg(feature = "test-restore-sync")]
    if let Some(fail_recovery) = FAIL_FINAL_SYNC.take() {
        FAIL_RECOVERY_SYNC.set(fail_recovery);
        return Err(std::io::Error::other("injected final restore sync failure").into());
    }
    backup_archive::sync_directory(parent)
}

#[derive(Serialize, Deserialize)]
struct RestoreJournal {
    token: Uuid,
    had_root: bool,
    database_sha256: String,
}

fn sibling(workspace: &Path, suffix: &str) -> PathBuf {
    let mut name = workspace.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn reported_path(path: PathBuf) -> PathBuf {
    // canonicalize supplies Windows' internal verbatim prefix; keep the public
    // safety-path contract usable with ordinary paths and CLI consumers.
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
        if let Some(disk) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(disk);
        }
    }
    path
}

pub(crate) fn pending(workspace: &Path) -> bool {
    sibling(workspace, ".restore.json").exists()
}

// Restore can stage a backup before migration. Keep the predicate for formats
// where every user message belonged to Main Chat.
const LEGACY_QUEUED_CHAT_INPUT: &str = "m.role = 'user'
    AND NOT EXISTS (
        SELECT 1 FROM chat_submission_attempts a WHERE a.message_id = m.id
        AND (a.delivery IN ('possible', 'acknowledged', 'uncertain')
             OR a.turn_id IS NOT NULL OR a.decision = 'discarded')
    )";

fn pause_restored_chat_queues(staged: &Connection) -> Result<(), Error> {
    if !backup::table_exists(staged, "chats")? {
        return Ok(());
    }
    let (has_held_edits, has_sub_agent_input): (bool, bool) = staged.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_messages') WHERE name = 'editing'),
                EXISTS(SELECT 1 FROM pragma_table_info('chat_messages') WHERE name = 'sub_agent_id')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let queued = if has_sub_agent_input {
        QUEUED_CHAT_INPUT
    } else {
        LEGACY_QUEUED_CHAT_INPUT
    };
    let unheld = if has_held_edits {
        "AND m.editing = 0"
    } else {
        ""
    };
    staged.execute(
        &format!(
            "UPDATE chats SET queue_paused = 1 WHERE queue_paused = 0 AND EXISTS (
                SELECT 1 FROM chat_messages m
                WHERE m.chat_id = chats.id AND {queued} {unheld}
            )"
        ),
        [],
    )?;
    Ok(())
}

fn clear_restored_chat_continuations(staged: &Connection) -> Result<(), Error> {
    if !backup::table_exists(staged, "chats")? {
        return Ok(());
    }
    let has_continue_at: bool = staged.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chats') WHERE name = 'continue_at')",
        [],
        |row| row.get(0),
    )?;
    if has_continue_at {
        staged.execute(
            "UPDATE chats SET continue_at = NULL WHERE continue_at IS NOT NULL",
            [],
        )?;
    }
    Ok(())
}

fn finish_committed_restore(workspace: &Path, retired: &Path, marker: &Path) -> Result<(), Error> {
    crate::attachment_previews::authorization::clear_after_restore(workspace);
    if retired.exists() {
        fs::remove_dir_all(retired)?;
    }
    fs::remove_file(marker)?;
    Ok(())
}

/// Called under the exclusive workspace lock, before opening any connection.
pub(crate) fn recover(workspace: &Path) -> Result<(), Error> {
    let marker = sibling(workspace, ".restore.json");
    if !marker.exists() {
        return Ok(());
    }
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&marker)?).map_err(|error| {
        Error::Backup(format!("cannot read interrupted restore recovery record: {error}; preserve the workspace files and restore the complete safety backup"))
    })?;
    let root = backup_archive::attachment_root(workspace);
    let retired = sibling(
        workspace,
        &format!(".restore-{}.attachments", journal.token),
    );
    let committed = workspace.is_file()
        && backup_archive::digest(&mut File::open(workspace)?)? == journal.database_sha256;
    if committed {
        crate::attachment_previews::authorization::clear_after_restore(workspace);
        if retired.exists() {
            fs::remove_dir_all(&retired)?;
        }
    } else if retired.exists() {
        if root.exists() {
            fs::remove_dir_all(&root)?;
        }
        fs::rename(&retired, &root)?;
    } else if !journal.had_root && root.exists() {
        fs::remove_dir_all(&root)?;
    }
    let parent = workspace
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    #[cfg(feature = "test-restore-sync")]
    if FAIL_RECOVERY_SYNC.replace(false) {
        return Err(std::io::Error::other("injected restore recovery sync failure").into());
    }
    backup_archive::sync_directory(parent)?;
    fs::remove_file(marker)?;
    Ok(())
}

impl Workspace {
    pub fn restore_default(path: impl AsRef<Path>) -> Result<Option<PathBuf>, Error> {
        Self::restore(default_path()?, path)
    }

    /// Restore only when no workspace connection is open. Returns the safety
    /// backup path when a Workspace file already existed at the destination,
    /// including all retained bytes of that previous workspace.
    ///
    /// The restored Workspace is not connected to a sync folder, whatever the
    /// backup or the replaced Workspace was: a run against the folder would
    /// bring back what the restore went back on. It remembers the folder the
    /// replaced Workspace used, with this computer's sign-in, so the person
    /// chooses between going back to it (a merge, with differing values sent to
    /// review) and uploading or downloading again.
    pub fn restore(
        workspace: impl AsRef<Path>,
        backup: impl AsRef<Path>,
    ) -> Result<Option<PathBuf>, Error> {
        Self::restore_from(workspace.as_ref(), backup.as_ref(), false, None)
    }

    /// Restores a backup using the safety-copy cutoff settled before an enclosing session
    /// was closed for replacement.
    pub fn restore_at_cutoff(
        workspace: impl AsRef<Path>,
        backup: impl AsRef<Path>,
        cutoff: &SettledChatJournalCutoff,
    ) -> Result<Option<PathBuf>, Error> {
        Self::restore_from(workspace.as_ref(), backup.as_ref(), false, Some(cutoff))
    }

    /// [`Workspace::restore`], optionally keeping the backup's sync folder: for
    /// the replacement Workspace that downloading a folder prepares.
    pub(crate) fn restore_from(
        workspace: &Path,
        backup: &Path,
        keep_sync_folder: bool,
        cutoff: Option<&SettledChatJournalCutoff>,
    ) -> Result<Option<PathBuf>, Error> {
        backup_review::require_backup_file(backup)?;
        let folder = workspace
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if !folder.is_dir() {
            let missing = folder
                .metadata()
                .err()
                .unwrap_or_else(|| std::io::ErrorKind::NotADirectory.into());
            return Err(crate::path_error("target folder", folder, missing));
        }
        let captured;
        let cutoff = match cutoff {
            Some(cutoff) => cutoff,
            None => {
                captured = ChatJournalCutoff::capture(workspace)?.wait_for_settlement(|| {})?;
                &captured
            }
        };
        let lock = crate::workspace_lock::resolve(workspace)
            .ok()
            .map(|r| crate::workspace_lock::lock_path(&r));
        let lock_existed = lock.as_ref().is_some_and(|lock| lock.exists());
        let result = Self::restore_checked(workspace, backup, keep_sync_folder, cutoff);
        // A restore that fails before it replaces anything leaves no new lock file behind.
        // Another process holding the lock is not ours to remove.
        if let (Err(error), Some(lock)) = (&result, lock)
            && !lock_existed
            && !matches!(
                error,
                Error::RestoreLock { .. } | Error::RestoreInstalled { .. }
            )
        {
            let _ = fs::remove_file(lock);
        }
        result
    }

    fn restore_checked(
        workspace: &Path,
        backup: &Path,
        keep_sync_folder: bool,
        cutoff: &SettledChatJournalCutoff,
    ) -> Result<Option<PathBuf>, Error> {
        // Warm sessions elsewhere are asked to let go first (ADR 0016).
        let _lock = session::lock_exclusive(workspace, session::RELEASE_WAIT)?;
        cutoff.verify_path(workspace)?;
        let reported_workspace = if workspace
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            reported_path(workspace.canonicalize()?)
        } else {
            workspace.to_path_buf()
        };
        // Resolve paths once so the recovery journal always names the same root,
        // including when the caller reached the database through a symlink.
        let workspace = if workspace.exists() {
            workspace.canonicalize()?
        } else {
            let parent = workspace
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent.canonicalize()?.join(
                workspace
                    .file_name()
                    .ok_or_else(|| Error::Backup("invalid workspace path".into()))?,
            )
        };
        recover(&workspace)?;
        if workspace.exists() && workspace.canonicalize()? == backup.canonicalize()? {
            return Err(Error::Backup("backup is the current workspace".into()));
        }
        let source = backup_review::open_backup(backup)?;
        let parent = workspace
            .parent()
            .ok_or_else(|| Error::Backup("workspace has no directory".into()))?;
        let staged_files = tempfile::Builder::new()
            .prefix(".ticketd-restore-")
            .tempdir_in(parent)?;
        backup::validate_and_extract(&source, staged_files.path())?;
        let staged = tempfile::NamedTempFile::new_in(parent)?;
        let mut restored = Connection::open(staged.path())?;
        // `staged` is a private temp file nobody else reads until publish; turn off journaling
        // for copy, VACUUM, and staging updates, then restore durable defaults before sync_all.
        restored.execute_batch(
            "PRAGMA synchronous = OFF;
             PRAGMA journal_mode = OFF;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -65536;",
        )?;
        backup::copy_exclusive(&source, &mut restored)?;
        // `copy_exclusive` resets `journal_mode` to `DELETE` to clear any WAL header copied from
        // `source`; re-assert `OFF` for `VACUUM` and staging updates below.
        restored.execute_batch("PRAGMA journal_mode = OFF;")?;
        backup_archive::unpack_database(&restored)?;
        // The backup may be older than references this device has since issued, or come from
        // another device: a fresh code keeps the restored counter from issuing one twice.
        // A backup from before device codes gets its code when it is migrated on open.
        if backup::table_exists(&restored, "device")? {
            crate::device::renew_code(&restored)?;
        }
        // Whoever was writing an attempt is not writing into this copy.
        crate::artifacts::attempts::end_restored(&restored)?;
        // For the same reason it joins its sync folder as a device of its own.
        if backup::table_exists(&restored, "sync_state")? {
            restored.execute("UPDATE sync_state SET device_id = NULL", [])?;
            if !keep_sync_folder {
                crate::sync::forget_folder(&restored)?;
            }
        }

        // All potentially failing staging work happens before touching live data.
        let target_exists = workspace.exists();
        let current = if target_exists {
            Connection::open(&workspace)?
        } else {
            Connection::open_in_memory()?
        };
        crate::workspace_storage::configure(&current)?;
        let version: i64 = current.pragma_query_value(None, "user_version", |r| r.get(0))?;
        // A damaged ledger can be the reason for restoring. Preserve the existing
        // Workspace when its compatibility markers identify a newer build.
        if let Err(error @ (Error::NewerSchema(_) | Error::UnknownWorkspaceMigration(_))) =
            crate::workspace_storage::SCHEMA.needs_upgrade(&current, version)
        {
            return Err(error);
        }
        let local_recovery = backup
            .parent()
            .and_then(|path| path.canonicalize().ok())
            .as_deref()
            == Some(parent)
            && backup
                .file_name()
                .zip(workspace.file_name())
                .is_some_and(|(copy, live)| {
                    copy.to_str()
                        .zip(live.to_str())
                        .is_some_and(|(copy, live)| {
                            copy.strip_prefix(live).is_some_and(|suffix| {
                                suffix.starts_with(backup::PRE_MIGRATION_MARKER)
                                    || suffix.starts_with(backup::SAFETY_MARKER)
                            })
                        })
                });
        if !keep_sync_folder && backup::table_exists(&restored, "sync_state")? {
            crate::sync::remember_replaced_folder(&restored, &current)?;
        }
        if !local_recovery {
            // Convert the old connection binding before discarding settings
            // carried by the incoming backup. The attempt's original GitHub
            // account and tracker clock remain useful on the restored ticket.
            if backup::table_exists(&restored, "source_connections")?
                && !backup::table_exists(&restored, "github_publication_context")?
                && restored.query_row(
                    "SELECT EXISTS(SELECT 1 FROM source_connections WHERE provider = 'github')",
                    [],
                    |row| row.get::<_, bool>(0),
                )?
            {
                let version =
                    restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
                crate::workspace_storage::SCHEMA.migrate(&mut restored, version)?;
            }
            crate::source::forget_connections(&restored)?;
            crate::source::retain_connections(&mut restored, &current)?;
        }
        if let Some(record) = Self::read_last_backup(&current).ok().flatten()
            && backup::table_exists(&restored, "last_backup")?
        {
            restored.execute(
                    "INSERT INTO last_backup(id, path, completed_at) VALUES (1, ?1, ?2) ON CONFLICT(id) DO UPDATE SET path=excluded.path, completed_at=excluded.completed_at",
                    [record.path, record.completed_at],
                )?;
        }
        // A failed pause leaves the live Workspace alone, and an installed copy is
        // safe even if the desktop is interrupted before reconciling its Chats.
        pause_restored_chat_queues(&restored)?;
        clear_restored_chat_continuations(&restored)?;
        crate::chats::journal::renew_generation(&restored)?;
        crate::chats::addressing::forget_restored_sessions(&restored)?;
        restored.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL;")?;
        drop(restored);
        staged.as_file().sync_all()?;
        let root = backup_archive::attachment_root(&workspace);
        // Only copy the replaced Workspace when a file already existed there;
        // restoring to an empty target path has nothing to preserve.
        let safety = if target_exists {
            let safety = sibling(
                &reported_workspace,
                &format!("{}{}.sqlite3", backup::SAFETY_MARKER, Uuid::new_v4()),
            );
            backup::save_snapshot_exclusive(&current, &root, &safety, false).map_err(|source| {
                Error::SafetyCopy {
                    source: Box::new(source),
                }
            })?;
            // The fence before the swap: everything committed is in the replaced file, which
            // the safety copy already holds, and no WAL is left to replay into the new one.
            session::single_file(&current)?;
            Some(safety)
        } else {
            None
        };
        drop(current);
        session::remove_wal_files(&workspace)?;
        let journal = RestoreJournal {
            token: Uuid::new_v4(),
            had_root: root.exists(),
            database_sha256: backup_archive::digest(&mut File::open(staged.path())?)?,
        };
        let marker = sibling(&workspace, ".restore.json");
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&serde_json::to_vec(&journal)?)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(&marker)
            .map_err(|e| Error::Directory(e.error))?;
        backup_archive::sync_directory(parent)?;
        let retired = sibling(
            &workspace,
            &format!(".restore-{}.attachments", journal.token),
        );
        let result = (|| {
            if journal.had_root {
                fs::rename(&root, &retired)?;
            }
            fs::rename(staged_files.path(), &root)?;
            backup_archive::sync_directory(parent)?;
            // tempfile uses atomic replacement on Unix and MoveFileEx on Windows.
            staged
                .persist(&workspace)
                .map_err(|e| Error::Directory(e.error))?;
            Ok::<_, Error>(())
        })();
        if let Err(error) = result {
            // The digest decides whether replacement reached its commit point;
            // never roll files back after the new database is already installed.
            recover(&workspace).map_err(|source| Error::Restore {
                safety: safety.clone(),
                source: Box::new(source),
            })?;
            return Err(Error::Restore {
                safety,
                source: Box::new(error),
            });
        }
        // The database is installed. Retain the marker for recovery on the next
        // open if the directory sync fails, and report the installed state.
        if let Err(source) = sync_after_install(parent) {
            return Err(Error::RestoreInstalled {
                safety,
                source: Box::new(source),
            });
        }
        // The installed database and directory are synced; finish cleanup directly without
        // re-hashing the installed database. A cleanup failure leaves a valid journal for the
        // next exclusive open.
        let _ = finish_committed_restore(&workspace, &retired, &marker);
        Ok(safety)
    }
}
