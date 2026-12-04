use std::{
    borrow::Borrow,
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    ChatJournalCutoff, Error, SettledChatJournalCutoff, Workspace,
    backup_review::{BackupCheck, Ladder, check_backup},
};
use rusqlite::{Connection, backup::Backup};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The most recent backup that was saved and verified, whichever surface made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRecord {
    /// Absolute path of the backup file when it was made.
    pub path: String,
    /// UTC time the backup finished, as an RFC 3339 timestamp.
    pub completed_at: String,
}

/// The Workspace file `path` names, with links followed, also before it exists.
pub(crate) fn resolve(path: &Path) -> Result<PathBuf, Error> {
    Ok(match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent
                .canonicalize()
                .map_err(|e| crate::path_error("workspace folder", parent, e))?
                .join(
                    path.file_name()
                        .ok_or_else(|| Error::Backup("invalid workspace path".into()))?,
                )
        }
        Err(error) => return Err(error.into()),
    })
}

/// The lock file beside a Workspace, given its resolved path.
pub(crate) fn lock_path(resolved: &Path) -> PathBuf {
    let mut name = resolved.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

pub(crate) fn lock_file(path: &Path) -> Result<File, Error> {
    let resolved = resolve(path)?;
    let name = lock_path(&resolved);
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(name)?)
}

/// Copies `source` into `destination`, which is left a single file whatever the
/// journal mode of `source`: the copy takes its header, WAL flag included.
pub(crate) fn copy(source: &Connection, destination: &mut Connection) -> Result<(), Error> {
    #[cfg(test)]
    let progress = Some(tests::after_copy_step as fn(_));
    #[cfg(not(test))]
    let progress = None;
    Backup::new(source, destination)?.run_to_completion(
        100,
        Duration::from_millis(25),
        progress,
    )?;
    crate::session::single_file(destination)
}

pub(crate) fn table_exists(connection: &Connection, table: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |r| r.get(0),
    )?)
}

/// The schema objects a Workspace of this format version has but `connection` lacks:
/// tables, `table.column`s, triggers, views and unique indexes, by name. The Workspace format
/// module builds the version in memory, so no list here can drift from the migrations.
///
/// Context identities, derived indexes and capture triggers are all part of that check:
/// missing triggers silently corrupt subsequent writes after a restore, and without its
/// sync capture triggers a restored Workspace would silently stop uploading edits.
pub(crate) fn missing_objects(connection: &Connection, version: i64) -> Result<Vec<String>, Error> {
    let expected = crate::format::objects_at(version)?;
    Ok(expected.missing_from(&crate::format::Objects::read(connection)?))
}

/// The marker in the file name of a copy saved before a restore replaced the workspace.
pub(crate) const SAFETY_MARKER: &str = ".safety-";
/// The marker in the file name of a copy saved before a format migration.
pub(crate) const PRE_MIGRATION_MARKER: &str = ".pre-migration-";
/// Between a pre-migration copy's identifier and the version of ticketd that migrated.
pub(crate) const PRE_MIGRATION_VERSION_MARKER: &str = "-for-";

/// Restore accepts exactly the files that inspecting a backup calls valid.
pub(crate) fn validate(connection: &Connection) -> Result<(), Error> {
    validate_against(connection, Ladder::Required)
}

fn validate_against(connection: &Connection, ladder: Ladder) -> Result<(), Error> {
    // A backup from before Efforts became Plans gets the legacy-schema message, not a missing table.
    if table_exists(connection, "efforts").unwrap_or(false) {
        return Err(Error::LegacyEffortWorkspace);
    }
    let check = check_backup(connection, ladder)?;
    match &check {
        BackupCheck::Valid { .. } => Ok(()),
        BackupCheck::NewerFormat { backup_version, .. } => {
            Err(Error::NewerSchema(i64::from(*backup_version)))
        }
        other => Err(Error::Backup(other.refusal().unwrap_or_default())),
    }
}

/// Open the Workspace for a snapshot only after the accepted Chat prefix settles.
pub(crate) fn complete_snapshot<W: Borrow<Workspace>, T>(
    path: &Path,
    waiting: impl FnOnce(),
    open: impl FnOnce(&mut SettledChatJournalCutoff) -> Result<W, Error>,
    snapshot: impl FnOnce(&Workspace) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut cutoff = ChatJournalCutoff::capture(path)?.wait_for_settlement(waiting)?;
    let workspace = open(&mut cutoff)?;
    cutoff.verify_workspace(workspace.borrow())?;
    snapshot(workspace.borrow())
}

fn open_backup_source(
    path: &Path,
    cutoff: &mut SettledChatJournalCutoff,
) -> Result<Workspace, Error> {
    cutoff.prepare_backup_source()?;
    Workspace::open_existing(path)
}

impl Workspace {
    /// Saves a complete backup of the default Workspace, including accepted Chat history.
    pub fn backup_default(path: impl AsRef<Path>) -> Result<bool, Error> {
        Self::backup_file(crate::default_path()?, path)
    }

    /// Settles the accepted Chat history before opening the Workspace for a complete backup.
    pub fn backup_file(workspace: impl AsRef<Path>, path: impl AsRef<Path>) -> Result<bool, Error> {
        let workspace = workspace.as_ref();
        complete_snapshot(
            workspace,
            || {},
            |cutoff| open_backup_source(workspace, cutoff),
            |workspace| workspace.backup(path),
        )
    }

    /// Copy the committed Workspace without overwriting an existing file.
    /// Use [backup_file](Self::backup_file) to include the accepted Chat journal prefix.
    /// Returns whether the backup was also recorded as the last backup; the
    /// backup itself is saved either way.
    pub fn backup(&self, path: impl AsRef<Path>) -> Result<bool, Error> {
        let _uploads = self.attachment_backup_lock()?;
        let path = path.as_ref();
        save_snapshot(&self.connection, &self.attachment_directory()?, path, true)?;
        // The backup is already saved and checked, so a failure to note it
        // must not discard it; the previous record simply stays.
        let recorded = path
            .canonicalize()
            .map(|absolute| absolute.display().to_string())
            .unwrap_or_else(|_| path.display().to_string());
        Ok(self
            .connection
            .execute(
                "INSERT INTO last_backup (id, path, completed_at) VALUES (1, ?1, strftime('%Y-%m-%dT%H:%M:%fZ','now')) \
                 ON CONFLICT(id) DO UPDATE SET path = excluded.path, completed_at = excluded.completed_at",
                [recorded],
            )
            .is_ok())
    }

    /// The last successful backup, or `None` when none was recorded.
    pub fn last_backup(&self) -> Result<Option<BackupRecord>, Error> {
        Self::read_last_backup(&self.connection)
    }

    pub(crate) fn read_last_backup(connection: &Connection) -> Result<Option<BackupRecord>, Error> {
        match connection.query_row(
            "SELECT path, completed_at FROM last_backup WHERE id = 1",
            [],
            |row| {
                Ok(BackupRecord {
                    path: row.get(0)?,
                    completed_at: row.get(1)?,
                })
            },
        ) {
            Ok(record) => Ok(Some(record)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn migration_backup(
        connection: &Connection,
        workspace: &Path,
    ) -> Result<PathBuf, Error> {
        let root = crate::backup_archive::attachment_root(workspace);
        std::fs::create_dir_all(&root)?;
        let _uploads = crate::attachments::lock_uploads(&root)?;
        let mut name = workspace.as_os_str().to_os_string();
        // The version that migrated the file names the update in the list of restore points.
        name.push(format!(
            "{PRE_MIGRATION_MARKER}{}{PRE_MIGRATION_VERSION_MARKER}{}.sqlite3",
            Uuid::new_v4(),
            env!("CARGO_PKG_VERSION")
        ));
        let path = PathBuf::from(name);
        save_snapshot(connection, &root, &path, false)?;
        Ok(path)
    }
}

/// How a snapshot holds the retained attachment files.
pub(crate) enum Packing<'a> {
    /// Inside the snapshot, which then restores anywhere.
    Embedded,
    /// In this folder, shared with other snapshots: a restore point.
    Shared(&'a Path),
}

/// Publish only a fully written single-file snapshot; never clobber another file.
pub(crate) fn save_snapshot(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
) -> Result<(), Error> {
    save_snapshot_packed(source, root, path, check_schema, &Packing::Embedded)
}

pub(crate) fn save_snapshot_packed(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
    packing: &Packing<'_>,
) -> Result<(), Error> {
    if path.exists() {
        return Err(Error::FileExists(path.to_path_buf()));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent_absolute = parent
        .canonicalize()
        .map_err(|e| crate::path_error("destination folder", parent, e))?;
    if root.exists() && parent_absolute.starts_with(root.canonicalize()?) {
        return Err(Error::Backup(
            "save the backup outside managed attachment storage".into(),
        ));
    }
    let staged = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| crate::path_error("destination folder", parent, e))?;
    let mut destination = Connection::open(staged.path())?;
    // Byte-restoring reference writes take only the SQLite writer lock. Freeze them
    // while pinning the database snapshot and capturing the matching file inventory.
    let barrier = if let Some(path) = source.path().filter(|path| !path.is_empty()) {
        let barrier = Connection::open(path)?;
        crate::session::configure(&barrier)?;
        barrier.execute_batch("BEGIN IMMEDIATE")?;
        Some(barrier)
    } else {
        None
    };
    let files = crate::read_scope::run(source, |snapshot| {
        // BEGIN DEFERRED alone does not pin a snapshot. Read before letting writers
        // through, then let them commit in WAL mode while copying its older pages.
        snapshot.query_row("SELECT count(*) FROM main.sqlite_schema", [], |_| Ok(()))?;
        let files = crate::backup_archive::retained_file_inventory(root)?;
        drop(barrier);
        copy(snapshot, &mut destination)?;
        Ok(files)
    })?;
    if check_schema {
        crate::source::forget_connections(&destination)?;
    }
    match packing {
        Packing::Embedded => crate::backup_archive::pack(&destination, files)?,
        Packing::Shared(store) => {
            crate::backup_archive::pack_external(&destination, files, store)?;
        }
    }
    if check_schema {
        // The ladder is not required of the live Workspace: see `Ladder::Unchecked`.
        validate_against(&destination, Ladder::Unchecked)?;
    }
    drop(destination);
    staged.as_file().sync_all()?;
    staged.persist_noclobber(path).map_err(|error| {
        if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::FileExists(path.to_path_buf())
        } else {
            Error::Directory(error.error)
        }
    })?;
    crate::backup_archive::sync_directory(parent)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::{ChatJournal, ChatObservation, ChatObservationBatch, NewChat};
    use rusqlite::backup::Progress;

    thread_local! {
        static DURING_COPY: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    pub(super) fn after_copy_step(progress: Progress) {
        if progress.remaining > 0
            && progress.remaining < progress.pagecount
            && let Some(write) = DURING_COPY.take()
        {
            // SQLite waits for this callback to return before copying more pages.
            write();
        }
    }

    #[test]
    fn a_backup_cannot_claim_a_workspace_created_after_its_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let destination = dir.path().join("backup.sqlite3");
        let mut accepted = None;
        let result = complete_snapshot(
            &path,
            || panic!("no history existed when the backup was requested"),
            |cutoff| {
                let mut other = Workspace::open(&path).unwrap();
                let chat = other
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
                let mut journal = ChatJournal::open(&other, 1024 * 1024).unwrap();
                accepted = Some(
                    journal
                        .accept(ChatObservationBatch::new(
                            chat.id,
                            vec![ChatObservation::Notice {
                                notice_id: "accepted-during-open".into(),
                                text: "Kept with its own Workspace".into(),
                                from_harness: true,
                            }],
                        ))
                        .unwrap(),
                );
                drop(other);
                open_backup_source(&path, cutoff)
            },
            |workspace| workspace.backup(&destination),
        );
        assert!(matches!(result, Err(Error::ChatJournal(_))));
        assert!(!destination.exists());
        let cutoff = ChatJournalCutoff::capture(&path).unwrap();
        assert_eq!(Some(cutoff.accepted()), accepted);
        assert!(!cutoff.settled().unwrap());
    }

    #[test]
    fn a_chat_can_write_while_a_restore_point_copies_its_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let backup_workspace = Workspace::open(&path).unwrap();
        backup_workspace
            .connection
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
        // Ensure the backup takes more than one incremental copy step.
        backup_workspace
            .connection
            .execute_batch("CREATE TABLE backup_fixture AS SELECT zeroblob(1024 * 1024)")
            .unwrap();
        let mut writer = Workspace::open(&path).unwrap();
        let chat = writer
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
        let before = writer.chat_change_sequence().unwrap();
        writer.connection.busy_timeout(Duration::ZERO).unwrap();

        DURING_COPY.set(Some(Box::new(move || {
            let written = writer
                .record_chat_observations(
                    &chat.id,
                    vec![ChatObservation::Notice {
                        notice_id: "during-backup".into(),
                        text: "Still working".into(),
                        from_harness: false,
                    }],
                )
                .unwrap();
            assert_eq!(written, before + 1);
        })));
        let point = backup_workspace
            .save_daily_restore_point()
            .unwrap()
            .unwrap();
        assert!(DURING_COPY.take().is_none(), "no write ran during the copy");
        assert_eq!(point.problem, None);
        let snapshot = Connection::open(&point.path).unwrap();
        let notices: i64 = snapshot
            .query_row("SELECT count(*) FROM chat_notices", [], |row| row.get(0))
            .unwrap();
        assert_eq!(notices, 0, "the copy must retain the earlier snapshot");
    }
}
