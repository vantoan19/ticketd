use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "last_backup",
    "device-local record of the last backup",
    Unchanged,
)]);

use std::{
    borrow::BorrowMut,
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::{
    ChatJournalCutoff, Error, SettledChatJournalCutoff, UpgradeState, Workspace,
    backup_archive::{ExternalFiles, Meter, linked_store, pack, pack_external},
    backup_review::{BackupCheck, Ladder, check_backup_into, check_backup_metered},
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

/// Copies `source` into `destination`, which is left a single file whatever the
/// journal mode of `source`: the copy takes its header, WAL flag included.
pub(crate) fn copy(source: &Connection, destination: &mut Connection) -> Result<(), Error> {
    copy_metered(source, destination, None, false)
}

/// [`copy`] for an immutable source and private destination where no concurrent writer exists.
pub(crate) fn copy_exclusive(
    source: &Connection,
    destination: &mut Connection,
) -> Result<(), Error> {
    copy_metered(source, destination, None, true)
}

/// [`copy`], counting the database bytes copied into `meter`. The pause between small steps lets
/// other connections write meanwhile; `exclusive` is for a caller that holds the Workspace
/// exclusively, so nothing can write and the copy runs in large steps without pausing.
fn copy_metered(
    source: &Connection,
    destination: &mut Connection,
    meter: Option<&Meter<'_>>,
    exclusive: bool,
) -> Result<(), Error> {
    let (pages_per_step, pause) = if exclusive {
        (2000, Duration::ZERO)
    } else {
        (250, Duration::from_millis(2))
    };
    let page_size = database_page_size(source)?;
    let backup = Backup::new(source, destination)?;
    let mut copied_pages = 0;
    loop {
        let step = backup.step(pages_per_step)?;
        let progress = backup.progress();
        #[cfg(test)]
        tests::after_copy_step(progress);
        let pages = u64::try_from(progress.pagecount - progress.remaining).unwrap_or(0);
        if let Some(meter) = meter {
            meter.add((pages - copied_pages) * page_size);
        }
        copied_pages = pages;
        if step == rusqlite::backup::StepResult::Done {
            break;
        }
        std::thread::sleep(pause);
    }
    drop(backup);
    crate::session::single_file(destination)
}

fn database_page_size(connection: &Connection) -> Result<u64, Error> {
    Ok(connection.pragma_query_value(None, "page_size", |row| row.get(0))?)
}

pub(crate) fn table_exists(connection: &Connection, table: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        )?
        .query_row([table], |r| r.get(0))?)
}

/// The schema objects a Workspace of this format version has but `connection` lacks:
/// tables, `table.column`s, triggers, views and unique indexes, by name. The Workspace format
/// module builds the version in memory, so no list here can drift from the migrations.
///
/// Context identities, derived indexes and capture triggers are all part of that check:
/// missing triggers silently corrupt subsequent writes after a restore, and without its
/// sync capture triggers a restored Workspace would silently stop uploading edits.
pub(crate) fn missing_objects(
    connection: &Connection,
    version: i64,
    applied: Option<&std::collections::BTreeSet<String>>,
) -> Result<Vec<String>, Error> {
    let expected = crate::workspace_storage::SCHEMA.objects_for_backup(version, applied)?;
    Ok(expected.missing_from(&crate::format::Objects::read(connection)?))
}

/// The marker in the file name of a copy saved before a restore replaced the workspace.
pub(crate) const SAFETY_MARKER: &str = ".safety-";
/// The marker in the file name of a copy saved before a format migration.
pub(crate) const PRE_MIGRATION_MARKER: &str = ".pre-migration-";
/// Between a pre-migration copy's identifier and the version of ticketd that migrated.
pub(crate) const PRE_MIGRATION_VERSION_MARKER: &str = "-for-";

/// Restore accepts exactly the files that inspecting a backup calls valid, extracting
/// packaged attachment bytes during the same read pass.
pub(crate) fn validate_and_extract(
    connection: &Connection,
    destination: &Path,
) -> Result<(), Error> {
    if table_exists(connection, "efforts").unwrap_or(false) {
        return Err(Error::LegacyEffortWorkspace);
    }
    let check = check_backup_into(
        connection,
        Ladder::Required,
        Some(destination),
        None,
        false,
        None,
    )?;
    map_backup_check(&check)
}

fn map_backup_check(check: &BackupCheck) -> Result<(), Error> {
    match check {
        BackupCheck::Valid { .. } => Ok(()),
        BackupCheck::NewerFormat {
            backup_version,
            supported_version,
        } if backup_version > supported_version => {
            Err(Error::NewerSchema(i64::from(*backup_version)))
        }
        other => Err(Error::Backup(other.refusal().unwrap_or_default())),
    }
}

fn validate_against_metered(
    connection: &Connection,
    ladder: Ladder,
    meter: Option<&Meter<'_>>,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<(), Error> {
    // A backup from before Efforts became Plans gets the legacy-schema message, not a missing table.
    if table_exists(connection, "efforts").unwrap_or(false) {
        return Err(Error::LegacyEffortWorkspace);
    }
    let check = check_backup_metered(connection, ladder, meter, true, preverified_shared)?;
    map_backup_check(&check)
}

/// Open the Workspace for a snapshot only after the accepted Chat prefix settles.
pub(crate) fn complete_snapshot<W: BorrowMut<Workspace>, T>(
    path: &Path,
    waiting: impl FnOnce(),
    open: impl FnOnce(&mut SettledChatJournalCutoff) -> Result<W, Error>,
    snapshot: impl FnOnce(&mut Workspace) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut cutoff = ChatJournalCutoff::capture(path)?.wait_for_settlement(waiting)?;
    let mut workspace = open(&mut cutoff)?;
    cutoff.verify_workspace(workspace.borrow())?;
    snapshot(workspace.borrow_mut())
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
    pub fn backup(&mut self, path: impl AsRef<Path>) -> Result<bool, Error> {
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
        match connection
            .prepare_cached("SELECT path, completed_at FROM last_backup WHERE id = 1")?
            .query_row([], |row| {
                Ok(BackupRecord {
                    path: row.get(0)?,
                    completed_at: row.get(1)?,
                })
            }) {
            Ok(record) => Ok(Some(record)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// `report` receives `PreparingBackup` before acquiring the upload lock and counting
    /// retained files, then `BackingUp { percent }` from 0 to 100 as bytes are copied and checked.
    pub(crate) fn migration_backup(
        connection: &Connection,
        workspace: &Path,
        upload_lock_wait: Duration,
        report: &dyn Fn(UpgradeState),
    ) -> Result<PathBuf, Error> {
        let total_started = Instant::now();
        report(UpgradeState::PreparingBackup);
        let root = crate::backup_archive::attachment_root(workspace);
        std::fs::create_dir_all(&root)?;
        let lock_started = Instant::now();
        tracing::info!("pre-migration backup waiting for upload lock");
        let _uploads = crate::attachments::lock_uploads_within(&root, upload_lock_wait)
            .inspect_err(|error| {
                tracing::warn!(
                    elapsed_ms = crate::elapsed_ms(lock_started),
                    error_kind = error.kind().code(),
                    "pre-migration backup upload lock failed"
                );
            })?;
        let upload_lock_ms = crate::elapsed_ms(lock_started);
        tracing::info!(
            elapsed_ms = upload_lock_ms,
            "pre-migration backup acquired upload lock"
        );
        let prep_started = Instant::now();
        remove_stale_link_folders(workspace);
        let mut name = workspace.as_os_str().to_os_string();
        // The version that migrated the file names the update in the list of restore points.
        name.push(format!(
            "{PRE_MIGRATION_MARKER}{}{PRE_MIGRATION_VERSION_MARKER}{}.sqlite3",
            Uuid::new_v4(),
            env!("CARGO_PKG_VERSION")
        ));
        let path = PathBuf::from(name);
        let pages: u64 = connection.pragma_query_value(None, "page_count", |row| row.get(0))?;
        let inventory = crate::backup_archive::retained_file_inventory(&root)?;
        let files = inventory.len() as u64;
        let retained = if inventory.len() < 32 {
            inventory
                .iter()
                .map(|(_, file)| std::fs::metadata(file).map_or(0, |metadata| metadata.len()))
                .sum::<u64>()
        } else {
            let workers = crate::attachment_previews::io_worker_count(inventory.len());
            let chunk_size = inventory.len().div_ceil(workers);
            let mut sums = vec![0_u64; inventory.len().div_ceil(chunk_size)];
            std::thread::scope(|scope| {
                for (chunk, sum_slot) in inventory.chunks(chunk_size).zip(sums.iter_mut()) {
                    scope.spawn(move || {
                        *sum_slot = chunk
                            .iter()
                            .map(|(_, file)| {
                                std::fs::metadata(file).map_or(0, |metadata| metadata.len())
                            })
                            .sum();
                    });
                }
            });
            sums.into_iter().sum::<u64>()
        };
        let database_bytes = pages * database_page_size(connection)?;
        let inventory_ms = crate::elapsed_ms(prep_started);
        tracing::info!(
            elapsed_ms = inventory_ms,
            files,
            retained_bytes = retained,
            database_bytes,
            "pre-migration backup inventory finished"
        );
        let backing_up = |percent| report(UpgradeState::BackingUp { percent });
        let meter = Meter::new(database_bytes + 2 * retained, &backing_up);
        let stage = format!(
            "{}{PRE_MIGRATION_MARKER}stage-",
            workspace.file_name().unwrap_or_default().to_string_lossy()
        );
        // The upload lock still protects this inventory. Undo moves are reconciled
        // under the snapshot's writer barrier just as for an ordinary backup.
        let snapshot_result = save_snapshot_with_inventory(
            connection,
            &root,
            &path,
            false,
            &Packing::Linked(&stage),
            Some(&meter),
            Some(inventory),
            true,
        );
        match snapshot_result {
            Ok(()) => {
                meter.finish();
                tracing::info!(
                    elapsed_ms = crate::elapsed_ms(total_started),
                    upload_lock_ms,
                    inventory_ms,
                    "pre-migration backup finished"
                );
                Ok(path)
            }
            Err(error) => {
                tracing::warn!(
                    elapsed_ms = crate::elapsed_ms(total_started),
                    upload_lock_ms,
                    inventory_ms,
                    error_kind = error.kind().code(),
                    "pre-migration backup failed"
                );
                Err(error)
            }
        }
    }
}

/// Length of the random part of a staged file's name, so cleanup matches only what staging makes.
const STAGE_RANDOM: usize = 8;

/// Remove link folders a killed backup of `workspace` left beside it: a staged
/// `<workspace>.pre-migration-stage-<8 random characters>.files` folder with its staged file, and a
/// `<workspace>.pre-migration-<uuid>-for-<version>.sqlite3.files` folder whose backup file is not
/// there. Publishing renames the folder into place before the file, but both happen inside
/// `migration_backup` under the same uploads lock, so this never sees that gap for its own workspace. The caller holds
/// this workspace's migration lock, so its staged names are stale; nothing else in the folder,
/// including another workspace's staged files, is ours.
fn remove_stale_link_folders(workspace: &Path) {
    let (Some(folder), Some(file)) = (workspace.parent(), workspace.file_name()) else {
        return;
    };
    let owned = format!("{}{PRE_MIGRATION_MARKER}", file.to_string_lossy());
    let staged = format!("{owned}stage-");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(backup) = name.strip_suffix(".files") else {
            continue;
        };
        if !name.starts_with(&owned) || !entry.path().is_dir() {
            continue;
        }
        let generated = backup.strip_prefix(&staged).is_some_and(|random| {
            random.len() == STAGE_RANDOM && random.bytes().all(|b| b.is_ascii_alphanumeric())
        });
        if generated {
            let _ = std::fs::remove_dir_all(entry.path());
            let _ = std::fs::remove_file(folder.join(backup));
        } else if published_shape(backup, &owned) && !folder.join(backup).exists() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether `backup` is exactly what `migration_backup` publishes for the workspace whose name
/// with the marker is `owned`: `<owned><uuid>-for-<version>.sqlite3`. Another workspace whose
/// name only starts with ours puts its own text where the UUID goes, so it does not match.
fn published_shape(backup: &str, owned: &str) -> bool {
    let Some(rest) = backup.strip_prefix(owned) else {
        return false;
    };
    let Some((uuid, rest)) = rest.split_at_checked(36) else {
        return false;
    };
    let Some(version) = rest
        .strip_prefix(PRE_MIGRATION_VERSION_MARKER)
        .and_then(|rest| rest.strip_suffix(".sqlite3"))
    else {
        return false;
    };
    Uuid::try_parse(uuid).is_ok_and(|id| id.hyphenated().to_string() == uuid)
        && !version.is_empty()
        && !version.contains(PRE_MIGRATION_MARKER)
}

/// How a snapshot holds the retained attachment files.
pub(crate) enum Packing<'a> {
    /// Inside the snapshot, which then restores anywhere.
    Embedded,
    /// In this folder, shared with other snapshots: a restore point.
    Shared(&'a Path),
    /// As hard links in a folder of its own beside the snapshot, which costs no copy: the
    /// copy saved before a format migration. It restores only on this computer. The prefix
    /// names the staged files, which belong to the workspace being migrated.
    Linked(&'a str),
}

/// Publish only a fully written single-file snapshot; never clobber another file.
pub(crate) fn save_snapshot(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
) -> Result<(), Error> {
    save_snapshot_packed(source, root, path, check_schema, &Packing::Embedded, None)
}

/// [`save_snapshot`] when the caller already holds the Workspace's exclusive lock, so no
/// concurrent writer exists and neither a writer barrier nor metered pauses are needed.
pub(crate) fn save_snapshot_exclusive(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
) -> Result<(), Error> {
    save_snapshot_with_inventory(
        source,
        root,
        path,
        check_schema,
        &Packing::Embedded,
        None,
        None,
        true,
    )
}

pub(crate) fn save_snapshot_packed(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
    packing: &Packing<'_>,
    meter: Option<&Meter<'_>>,
) -> Result<(), Error> {
    save_snapshot_with_inventory(
        source,
        root,
        path,
        check_schema,
        packing,
        meter,
        None,
        matches!(packing, Packing::Linked(_)),
    )
}

// Internal snapshot orchestration passing borrowed handles and options directly.
#[allow(clippy::too_many_arguments)]
fn save_snapshot_with_inventory(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
    packing: &Packing<'_>,
    meter: Option<&Meter<'_>>,
    inventory: Option<Vec<(String, PathBuf)>>,
    exclusive: bool,
) -> Result<(), Error> {
    let started = Instant::now();
    let packing_kind = match packing {
        Packing::Embedded => "embedded",
        Packing::Shared(_) => "shared",
        Packing::Linked(_) => "linked",
    };
    let stats = save_snapshot_packed_inner(
        source,
        root,
        path,
        check_schema,
        packing,
        meter,
        inventory,
        exclusive,
    );
    match &stats {
        Ok(stats) => tracing::info!(
            packing = packing_kind,
            files = stats.files,
            barrier_ms = stats.barrier_ms,
            copy_ms = stats.copy_ms,
            pack_ms = stats.pack_ms,
            publish_ms = stats.publish_ms,
            elapsed_ms = crate::elapsed_ms(started),
            "workspace backup snapshot saved"
        ),
        Err(error) => tracing::warn!(
            packing = packing_kind,
            elapsed_ms = crate::elapsed_ms(started),
            error_kind = error.kind().code(),
            "workspace backup snapshot failed"
        ),
    }
    stats.map(|_| ())
}

struct SnapshotStats {
    files: u64,
    barrier_ms: u64,
    copy_ms: u64,
    pack_ms: u64,
    publish_ms: u64,
}

// Internal staged-backup writer receiving borrowed connection, paths, and packing options directly.
#[allow(clippy::too_many_arguments)]
fn save_snapshot_packed_inner(
    source: &Connection,
    root: &Path,
    path: &Path,
    check_schema: bool,
    packing: &Packing<'_>,
    meter: Option<&Meter<'_>>,
    inventory: Option<Vec<(String, PathBuf)>>,
    exclusive: bool,
) -> Result<SnapshotStats, Error> {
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
    let staged = match packing {
        Packing::Linked(prefix) => tempfile::Builder::new()
            .prefix(prefix)
            .rand_bytes(STAGE_RANDOM)
            .tempfile_in(parent),
        _ => tempfile::NamedTempFile::new_in(parent),
    }
    .map_err(|e| crate::path_error("destination folder", parent, e))?;
    let mut destination = Connection::open(staged.path())?;
    // `staged` is a private temp file nobody else reads until publish; disable journaling
    // during copy and packing, then restore durable defaults before the final sync_all below.
    destination.execute_batch(
        "PRAGMA synchronous = OFF;
         PRAGMA journal_mode = OFF;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -65536;",
    )?;
    // Walking thousands of folders takes seconds, so it comes before writers are held.
    let mut files = match inventory {
        Some(files) => files,
        None => crate::backup_archive::retained_file_inventory(root)?,
    };
    #[cfg(test)]
    tests::after_inventory();
    // Byte-restoring reference writes take only the SQLite writer lock. Freeze them
    // while pinning the database snapshot and matching the file inventory to it.
    let barrier_started = Instant::now();
    let barrier = if !exclusive && let Some(path) = source.path().filter(|path| !path.is_empty()) {
        let barrier = Connection::open(path)?;
        crate::workspace_storage::configure(&barrier)?;
        barrier.execute_batch("BEGIN IMMEDIATE")?;
        Some(barrier)
    } else {
        None
    };
    let (barrier_ms, copy_ms) = crate::read_scope::run(source, |snapshot| {
        // BEGIN DEFERRED alone does not pin a snapshot. Read before letting writers
        // through, then let them commit in WAL mode while copying its older pages.
        snapshot.query_row("SELECT count(*) FROM main.sqlite_schema", [], |_| Ok(()))?;
        crate::backup_archive::follow_undo(&mut files)?;
        drop(barrier);
        let barrier_ms = crate::elapsed_ms(barrier_started);
        // Undo can make both entries point at the same file. Sort after releasing writers.
        files.sort_unstable();
        files.dedup_by(|a, b| a.0 == b.0);
        let copy_started = Instant::now();
        copy_metered(snapshot, &mut destination, meter, exclusive)?;
        let copy_ms = crate::elapsed_ms(copy_started);
        Ok((barrier_ms, copy_ms))
    })?;
    // `copy_metered` resets `journal_mode` to `DELETE` to clear any WAL header copied from
    // `source`; re-assert `OFF` for staging updates and attachment packing below.
    destination.execute_batch("PRAGMA journal_mode = OFF;")?;
    crate::connector_calls::policy::forget_backup(&destination)?;
    crate::chats::handover::forget_account_bindings(&destination)?;
    if check_schema {
        crate::source::forget_connections(&destination)?;
        crate::connector_calls::automation::forget(&destination)?;
    }
    // Links are made beside the staged file, and move to the final name before the file does.
    let staged_store = linked_store(staged.path());
    let file_count = files.len() as u64;
    let had_files = !files.is_empty();
    let pack_started = Instant::now();
    let verify = !check_schema;
    let result = match packing {
        Packing::Embedded => pack(&destination, files, verify).map(|()| None),
        Packing::Shared(store) => pack_external(
            &destination,
            files,
            store,
            ExternalFiles::Copied,
            meter,
            verify,
        )
        .map(Some),
        Packing::Linked(_) => pack_external(
            &destination,
            files,
            &staged_store,
            ExternalFiles::Linked,
            meter,
            verify,
        )
        .map(|_| None),
    }
    .and_then(|preverified| {
        if check_schema {
            // The ladder is not required of the live Workspace: see `Ladder::Unchecked`.
            validate_against_metered(&destination, Ladder::Unchecked, meter, preverified.as_ref())?;
        }
        Ok(())
    });
    let result = result.and_then(|()| {
        destination.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL;")?;
        Ok(())
    });
    let pack_ms = crate::elapsed_ms(pack_started);
    drop(destination);
    let publish_started = Instant::now();
    let mut published_store = None;
    let published = (|| -> Result<(), Error> {
        result?;
        if matches!(packing, Packing::Linked(_)) {
            if staged_store.exists() {
                let store = linked_store(path);
                std::fs::rename(&staged_store, &store).map_err(Error::Directory)?;
                published_store = Some(store);
            } else if had_files {
                // Never publish a backup without the files it was made to keep.
                return Err(Error::Backup(
                    "the folder holding the backup's attachment links is missing".into(),
                ));
            }
        }
        staged.as_file().sync_all()?;
        staged.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::FileExists(path.to_path_buf())
            } else {
                Error::Directory(error.error)
            }
        })?;
        Ok(())
    })();
    if published.is_err() {
        // Links in a store pin attachment bytes: a failed snapshot leaves none.
        let _ = std::fs::remove_dir_all(&staged_store);
        if let Some(store) = published_store {
            let _ = std::fs::remove_dir_all(store);
        }
    }
    published?;
    crate::backup_archive::sync_directory(parent)?;
    let publish_ms = crate::elapsed_ms(publish_started);
    Ok(SnapshotStats {
        files: file_count,
        barrier_ms,
        copy_ms,
        pack_ms,
        publish_ms,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::{ChatJournal, ChatObservation, ChatObservationBatch, NewChat};
    use rusqlite::backup::Progress;

    thread_local! {
        static AFTER_INVENTORY: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
        static DURING_COPY: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    pub(super) fn after_inventory() {
        if let Some(write) = AFTER_INVENTORY.take() {
            write();
        }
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

    #[test]
    fn a_backup_lists_its_files_before_it_holds_writers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let writer = Workspace::open(&path).unwrap();
        writer.connection.execute_batch("BEGIN IMMEDIATE").unwrap();
        // This folder cannot be listed. Holding writers first would wait for `writer` instead,
        // and fail because the database is busy.
        let root = dir.path().join("not-a-folder");
        std::fs::write(&root, b"").unwrap();
        let backup = dir.path().join("backup.sqlite3");
        let result = save_snapshot(&workspace.connection, &root, &backup, false);
        assert!(matches!(result, Err(Error::Directory(_))), "{result:?}");
    }

    #[test]
    fn a_file_restored_after_the_listing_is_backed_up_from_its_new_place() {
        use crate::backup_archive::{follow_undo, retained_file_inventory};
        let dir = tempfile::tempdir().unwrap();
        let place = |file: &str, state: &str| dir.path().join(file).join(state);
        for file in ["restored", "still-removed"] {
            std::fs::create_dir_all(place(file, "quarantine")).unwrap();
            std::fs::write(place(file, "quarantine").join("a.txt"), file).unwrap();
        }
        let mut files = retained_file_inventory(dir.path()).unwrap();
        std::fs::rename(place("restored", "quarantine"), place("restored", "bytes")).unwrap();
        follow_undo(&mut files).unwrap();
        files.sort();
        let mut expected = retained_file_inventory(dir.path()).unwrap();
        expected.sort();
        assert_eq!(files, expected);
    }

    #[test]
    fn a_restore_point_includes_a_file_restored_by_undo_after_listing_and_restores_cleanly() {
        restore_point_racing_undo(&AFTER_INVENTORY, false);
    }

    #[test]
    fn a_file_restored_by_undo_between_the_two_looks_is_backed_up_once() {
        restore_point_racing_undo(&crate::backup_archive::AFTER_FIRST_LOOK, false);
    }

    /// A restored Workspace has no `bytes` folder for a removed file, so Undo makes it.
    #[test]
    fn a_file_restored_into_a_new_folder_during_the_listing_is_backed_up_once() {
        restore_point_racing_undo(&crate::backup_archive::AFTER_FIRST_LOOK, true);
    }

    type Hook = std::thread::LocalKey<Cell<Option<Box<dyn FnOnce()>>>>;

    /// Makes a restore point while Undo restores a removed file at the moment `hook` runs.
    fn restore_point_racing_undo(hook: &'static Hook, without_bytes_folder: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        workspace
            .connection
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
        let file = workspace
            .import_attachment_bytes("upload-undo", "report.txt", b"restored bytes", |_, _| true)
            .unwrap();
        workspace.quarantine_attachment(&file.id).unwrap();
        assert!(workspace.attachment(&file.id).unwrap().quarantined);
        let quarantine_path = crate::attachment_cleanup::quarantine_locator(&file.locator);

        if without_bytes_folder {
            let bytes = crate::backup_archive::attachment_root(&path).join(&file.locator);
            std::fs::remove_dir(bytes.parent().unwrap()).unwrap();
        }

        let mut writer = Workspace::open(&path).unwrap();
        writer.connection.busy_timeout(Duration::ZERO).unwrap();
        let body = format!("[Report]({})", writer.attachment_uri(&file.id).unwrap());
        hook.set(Some(Box::new(move || {
            writer
                .retain_draft(&crate::DraftRetention {
                    owner: "editor-history".into(),
                    kind: "undo".into(),
                    revision: 0,
                    payload: None,
                    markdown: vec![body],
                })
                .unwrap();
        })));

        let point = workspace.save_daily_restore_point().unwrap().unwrap();
        assert!(hook.take().is_none(), "undo did not run during the backup");
        assert_eq!(point.problem, None);

        let snapshot = Connection::open(&point.path).unwrap();
        let archived_paths: Vec<String> = snapshot
            .prepare("SELECT path FROM ticketd_backup_files ORDER BY path")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let report: Vec<&String> = archived_paths
            .iter()
            .filter(|path| path.ends_with("/report.txt"))
            .collect();
        assert_eq!(report, [&file.locator]);
        drop(snapshot);
        drop(workspace);

        let restored_path = dir.path().join("restored.sqlite3");
        Workspace::restore(&restored_path, &point.path).unwrap();
        let restored = Workspace::open(&restored_path).unwrap();
        let restored_file = restored.attachment(&file.id).unwrap();
        assert!(!restored_file.quarantined);
        let restored_root = crate::backup_archive::attachment_root(&restored_path);
        assert!(restored_root.join(&file.locator).is_file());
        assert!(!restored_root.join(&quarantine_path).exists());
        let exported = dir.path().join("exported.txt");
        restored.export_attachment(&file.id, &exported).unwrap();
        assert_eq!(std::fs::read(&exported).unwrap(), b"restored bytes");
    }

    #[test]
    fn a_migration_backup_removes_link_folders_a_killed_backup_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let make = |name: &str| std::fs::create_dir(dir.path().join(name)).unwrap();
        let id = Uuid::new_v4();
        let shape = format!("{id}{PRE_MIGRATION_VERSION_MARKER}1.2.3.sqlite3.files");
        let orphan = format!("workspace.sqlite3{PRE_MIGRATION_MARKER}{shape}");
        let not_uuid = format!("workspace.sqlite3{PRE_MIGRATION_MARKER}notauuid.files");
        // The backups' folder of a workspace named `workspace.sqlite3.pre-migration-x`.
        let other_backups =
            format!("workspace.sqlite3{PRE_MIGRATION_MARKER}x{PRE_MIGRATION_MARKER}{shape}");
        let kept = format!("workspace.sqlite3{PRE_MIGRATION_MARKER}b.sqlite3");
        let own = format!("workspace.sqlite3{PRE_MIGRATION_MARKER}stage-Ab3dE9xZ");
        let neighbour = format!("other.sqlite3{PRE_MIGRATION_MARKER}stage-Qw8Rt2Lm");
        for staged in [&own, &neighbour, &".tmpfoo".to_string()] {
            std::fs::write(dir.path().join(staged), b"staged").unwrap();
            make(&format!("{staged}.files"));
        }
        make(&orphan);
        make(&not_uuid);
        make(&other_backups);
        make(&format!("{kept}.files"));
        std::fs::write(dir.path().join(&kept), b"backup").unwrap();
        make("notes.files");
        // A workspace named like a staged file, with its completed backup, is not stale.
        let lookalike = format!("workspace.sqlite3{PRE_MIGRATION_MARKER}stage-copy.sqlite3");
        std::fs::write(dir.path().join(&lookalike), b"backup").unwrap();
        make(&format!("{lookalike}.files"));

        Workspace::migration_backup(
            &workspace.connection,
            &path,
            crate::UPLOAD_LOCK_WAIT,
            &|_| {},
        )
        .unwrap();

        let exists = |name: &str| dir.path().join(name).exists();
        assert!(!exists(&format!("{own}.files")) && !exists(&own) && !exists(&orphan));
        assert!(exists(&not_uuid) && exists(&other_backups));
        // Another workspace's staged pair, and a folder that is not ours, stay.
        assert!(exists(&format!("{neighbour}.files")) && exists(&neighbour));
        assert!(exists(".tmpfoo.files") && exists(".tmpfoo"));
        assert!(exists(&format!("{kept}.files")) && exists("notes.files"));
        assert!(exists(&format!("{lookalike}.files")) && exists(&lookalike));
    }

    #[test]
    fn a_migration_backup_inventories_retained_files_once() {
        use crate::backup_archive::{INVENTORY_WALKS, attachment_root};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let root = attachment_root(&path);
        std::fs::create_dir_all(root.join("orphan/bytes")).unwrap();
        std::fs::write(root.join("orphan/bytes/file.bin"), b"retained").unwrap();

        INVENTORY_WALKS.set(0);
        let backup = Workspace::migration_backup(
            &workspace.connection,
            &path,
            crate::UPLOAD_LOCK_WAIT,
            &|_| {},
        )
        .unwrap();

        assert_eq!(INVENTORY_WALKS.get(), 1);
        let restored = dir.path().join("restored.sqlite3");
        Workspace::restore(&restored, &backup).unwrap();
        assert_eq!(
            std::fs::read(attachment_root(&restored).join("orphan/bytes/file.bin")).unwrap(),
            b"retained"
        );
    }

    #[test]
    fn a_migration_backup_copies_files_an_application_may_open_and_links_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let mut import = |request: &str, name: &str, bytes: &[u8]| {
            let attachment = workspace
                .import_attachment_bytes(request, name, bytes, |_, _| true)
                .unwrap();
            crate::backup_archive::attachment_root(&path)
                .join(&attachment.id)
                .join("bytes")
                .join(name)
        };
        let text = import("r1", "note.txt", b"original text");
        let binary = import("r2", "data.bin", b"original bin");

        let backup = Workspace::migration_backup(
            &workspace.connection,
            &path,
            crate::UPLOAD_LOCK_WAIT,
            &|_| {},
        )
        .unwrap();

        // An editor that saves in place changes the file it was given.
        std::fs::write(&text, b"edited text!").unwrap();
        std::fs::write(&binary, b"edited bin!!").unwrap();
        let kept: Vec<Vec<u8>> = std::fs::read_dir(crate::backup_archive::linked_store(&backup))
            .unwrap()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect();
        assert!(kept.contains(&b"original text".to_vec()), "{kept:?}");
        assert!(!kept.contains(&b"edited text!".to_vec()));
        // A file nothing opens is linked: the link shows what was written through the original.
        assert!(kept.contains(&b"edited bin!!".to_vec()), "{kept:?}");
    }

    #[test]
    fn a_linked_snapshot_that_fails_to_publish_leaves_no_files_folder() {
        let dir = tempfile::tempdir().unwrap();
        let workspace_path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&workspace_path).unwrap();
        workspace
            .import_attachment_bytes("req", "kept.txt", b"kept bytes", |_, _| true)
            .unwrap();
        // More than one copy step, so the target can appear while the snapshot is made.
        workspace
            .connection
            .execute_batch("CREATE TABLE padding AS SELECT zeroblob(10 * 1024 * 1024)")
            .unwrap();
        let target = dir.path().join("snapshot.sqlite3");
        DURING_COPY.set(Some(Box::new({
            let target = target.clone();
            move || std::fs::write(target, b"someone else").unwrap()
        })));
        let root = crate::backup_archive::attachment_root(&workspace_path);
        let result = save_snapshot_packed(
            &workspace.connection,
            &root,
            &target,
            false,
            &Packing::Linked("snapshot.sqlite3.stage-"),
            None,
        );
        assert!(
            DURING_COPY.take().is_none(),
            "the target was made during the copy"
        );
        assert!(matches!(result, Err(Error::FileExists(_))), "{result:?}");
        assert_eq!(std::fs::read(&target).unwrap(), b"someone else");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".files"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn migration_backup_reports_preparing_backup_then_bounds_upload_lock_wait() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let root = crate::backup_archive::attachment_root(&path);
        std::fs::create_dir_all(&root).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".uploads.lock"))
            .unwrap();
        fs2::FileExt::lock_exclusive(&lock).unwrap();

        let seen = std::cell::RefCell::new(Vec::new());
        let result = Workspace::migration_backup(
            &workspace.connection,
            &path,
            Duration::from_millis(30),
            &|state| seen.borrow_mut().push(state),
        );
        assert_eq!(seen.into_inner(), vec![UpgradeState::PreparingBackup]);
        assert!(
            matches!(result, Err(Error::UploadLock { .. })),
            "{result:?}"
        );
    }
}
