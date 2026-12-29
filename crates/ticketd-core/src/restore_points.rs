//! Restore points: a copy of the Workspace saved on this computer the first time ticketd opens
//! each day, so a person can always go back a few days without having thought about it.
//!
//! The points live in a folder beside the Workspace file, `<workspace>.restore-points`, which is
//! this computer's app data. They are never part of the Workspace, never synced and never
//! travel to another computer. Each point is a backup in the container of `backup_archive`,
//! except that its attachment files are kept in one `files` folder shared by every point: a
//! file that did not change costs nothing in the next point, and deleting an old point
//! deletes only the files no remaining point names. `ticketd backup PATH` is untouched and
//! still writes a standalone file that restores anywhere.
//!
//! A point is two files, `<id>.sqlite3` and `<id>.json`. The record is written last, after the
//! point has been checked as a restore would check it, so a point without one is an unfinished
//! write and is cleared on the next pass. Safety copies (before a restore or an update) stay
//! beside the Workspace as they always have; the list shows them with the points and the
//! retention below never touches them.
use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use chrono::{DateTime, FixedOffset, Local, SecondsFormat, Utc};
use fs2::FileExt;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace, WorkspaceGuard,
    backup::{PRE_MIGRATION_VERSION_MARKER, Packing, complete_snapshot, save_snapshot_packed},
    backup_archive::{SHARED_FILES_FOLDER, sync_directory},
    backup_review::{
        BackupCheck, WorkspaceSummary, check_schema_and_summarize, open_backup, summarize,
    },
};

/// How many daily and saved-by-you points are kept; safety copies are kept besides them.
pub const RESTORE_POINTS_KEPT: usize = 7;

const FOLDER_SUFFIX: &str = ".restore-points";
const LOCK: &str = ".lock";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Why a restore point was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestorePointKind {
    /// Saved the first time ticketd opened that day.
    Daily,
    /// Saved by the person, with Back up now.
    Manual,
    /// Saved before a restore replaced the Workspace.
    Safety,
    /// Saved before an update changed the Workspace's format.
    PreMigration,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One copy to go back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestorePoint {
    /// The file to inspect and restore.
    pub path: String,
    pub kind: RestorePointKind,
    /// When it was saved, as an RFC 3339 timestamp.
    pub saved_at: String,
    /// The file's own size. Attachment files kept for several points are not counted here.
    pub size_bytes: u64,
    /// What it holds; `None` when it could not be read.
    pub summary: Option<WorkspaceSummary>,
    /// Why it cannot be restored, or `None` when it can.
    pub problem: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// For a copy saved before an update: the version that updated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_version: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Every copy to go back to, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestorePointList {
    pub points: Vec<RestorePoint>,
    /// Disk used by all of them, shared files counted once.
    pub total_bytes: u64,
}

/// What the daily check learned about today's recovery point.
#[derive(Debug, PartialEq, Eq)]
pub enum DailyRestorePointOutcome {
    /// A new copy was written and checked.
    Saved(RestorePoint),
    /// Today's previously checked copy and its attachment files are still present.
    AlreadyVerified,
    /// Today's copy exists, but no copy from today's scheduled check can be restored.
    AlreadyDamaged,
    /// Another backup holds the lock, so today's copy could not be checked.
    Skipped,
}

impl DailyRestorePointOutcome {
    fn into_saved(self) -> Option<RestorePoint> {
        match self {
            Self::Saved(point) => Some(point),
            Self::AlreadyVerified | Self::AlreadyDamaged | Self::Skipped => None,
        }
    }
}

/// What is written beside a point once it has been checked.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    kind: RestorePointKind,
    saved_at: String,
    /// The day it was saved on, in the person's own time zone.
    local_date: String,
    summary: Option<WorkspaceSummary>,
    problem: Option<String>,
    /// The attachment files it needs, by checksum.
    files: Vec<String>,
}

fn io(error: std::io::Error) -> Error {
    Error::Directory(error)
}

fn points_folder(workspace: &Path) -> PathBuf {
    let mut name = workspace.as_os_str().to_os_string();
    name.push(FOLDER_SUFFIX);
    PathBuf::from(name)
}

fn checked_daily_point(
    folder: &Path,
    now: DateTime<FixedOffset>,
) -> Result<Option<DailyRestorePointOutcome>, Error> {
    let today = now.date_naive().to_string();
    let mut points = records(folder)?
        .into_iter()
        .map(|point| point.record)
        .filter(|record| record.kind == RestorePointKind::Daily && record.local_date == today)
        .peekable();
    Ok(points.peek().is_some().then(|| {
        if points.any(|point| point.problem.is_none() && !missing_shared_files(folder, &point)) {
            DailyRestorePointOutcome::AlreadyVerified
        } else {
            DailyRestorePointOutcome::AlreadyDamaged
        }
    }))
}

impl Workspace {
    /// The folder this Workspace's restore points are kept in. It may not exist yet.
    pub fn restore_points_folder(&self) -> Result<PathBuf, Error> {
        let path = self
            .connection
            .path()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| Error::Backup("this workspace has no file to keep copies of".into()))?;
        Ok(points_folder(Path::new(path)))
    }

    /// Checks today's restore point before waiting for accepted Chat history, then rechecks
    /// under the restore-point lock once the Workspace is ready to copy.
    pub fn save_daily_restore_point_for(
        path: impl AsRef<Path>,
        open: impl FnOnce() -> Result<WorkspaceGuard, Error>,
        started: impl FnOnce(),
    ) -> Result<DailyRestorePointOutcome, Error> {
        let path = crate::workspace_lock::resolve(path.as_ref())?;
        let folder = points_folder(&path);
        let now = Local::now().fixed_offset();
        if folder.is_dir() {
            let Some(_lock) = lock(&folder, false)? else {
                return Ok(DailyRestorePointOutcome::Skipped);
            };
            if let Some(point) = checked_daily_point(&folder, now)? {
                return Ok(point);
            }
        }
        let started = std::cell::Cell::new(Some(started));
        let started = || {
            if let Some(started) = started.take() {
                started();
            }
        };
        complete_snapshot(
            &path,
            started,
            |_| open(),
            |workspace| workspace.save_daily_restore_point_at_with(now, started),
        )
    }

    /// [`Workspace::save_daily_restore_point_at`] for the person's clock.
    pub fn save_daily_restore_point(&self) -> Result<Option<RestorePoint>, Error> {
        self.save_daily_restore_point_with(|| {})
            .map(DailyRestorePointOutcome::into_saved)
    }

    /// Check today's recovery point. Call `started` when a new point is about to
    /// be written, after checking the day and taking the folder lock.
    pub fn save_daily_restore_point_with(
        &self,
        started: impl FnOnce(),
    ) -> Result<DailyRestorePointOutcome, Error> {
        self.save_daily_restore_point_at_with(Local::now().fixed_offset(), started)
    }

    /// Saves a restore point including the Chat history accepted when it was requested.
    pub fn save_manual_restore_point_for(
        path: &Path,
        open: impl FnOnce() -> Result<WorkspaceGuard, Error>,
        waiting: impl FnOnce(),
    ) -> Result<RestorePoint, Error> {
        complete_snapshot(
            path,
            waiting,
            |_| open(),
            |workspace| workspace.save_manual_restore_point(),
        )
    }

    /// Saves today's restore point unless one was already saved today: the first call on each
    /// day does the work. `now` is the person's own time, which decides what a day is. Returns
    /// the new point, or `None` when there was nothing to do (or another process is saving).
    pub fn save_daily_restore_point_at(
        &self,
        now: DateTime<FixedOffset>,
    ) -> Result<Option<RestorePoint>, Error> {
        self.save_daily_restore_point_at_with(now, || {})
            .map(DailyRestorePointOutcome::into_saved)
    }

    fn save_daily_restore_point_at_with(
        &self,
        now: DateTime<FixedOffset>,
        started: impl FnOnce(),
    ) -> Result<DailyRestorePointOutcome, Error> {
        let folder = self.restore_points_folder()?;
        fs::create_dir_all(&folder).map_err(io)?;
        let Some(_lock) = lock(&folder, false)? else {
            return Ok(DailyRestorePointOutcome::Skipped);
        };
        if let Some(point) = checked_daily_point(&folder, now)? {
            return Ok(point);
        }
        started();
        self.save_point(&folder, RestorePointKind::Daily, now)
            .map(DailyRestorePointOutcome::Saved)
    }

    /// [`Workspace::save_manual_restore_point_at`] for the person's clock.
    pub fn save_manual_restore_point(&self) -> Result<RestorePoint, Error> {
        self.save_manual_restore_point_at(Local::now().fixed_offset())
    }

    /// Saves a restore point now, for Back up now. It needs no file path and replaces nothing.
    pub fn save_manual_restore_point_at(
        &self,
        now: DateTime<FixedOffset>,
    ) -> Result<RestorePoint, Error> {
        let folder = self.restore_points_folder()?;
        fs::create_dir_all(&folder).map_err(io)?;
        let Some(_lock) = lock(&folder, true)? else {
            return Err(Error::Backup(
                "another backup is being saved; try again in a moment".into(),
            ));
        };
        self.save_point(&folder, RestorePointKind::Manual, now)
    }

    /// The restore points and the safety copies saved before restores and updates, newest
    /// first, with what they cost on disk.
    pub fn restore_points(&self) -> Result<RestorePointList, Error> {
        let folder = self.restore_points_folder()?;
        let safety_copies = self.safety_backups()?;
        let shared_dir = folder.join(SHARED_FILES_FOLDER);
        let mut shared_result: (HashSet<String>, u64) = (HashSet::new(), 0);
        let mut scanned: Result<Vec<ScannedPoint>, Error> = Ok(Vec::new());
        let mut safety_summaries: Vec<Option<WorkspaceSummary>> = vec![None; safety_copies.len()];
        std::thread::scope(|scope| {
            let shared_ref = &shared_dir;
            let shared_out = &mut shared_result;
            scope.spawn(move || {
                *shared_out = scan_shared_files(shared_ref);
            });
            if safety_copies.len() >= 2 {
                let workers = crate::attachment_previews::io_worker_count(safety_copies.len());
                let chunk_size = safety_copies.len().div_ceil(workers);
                for (copy_chunk, out_chunk) in safety_copies
                    .chunks(chunk_size)
                    .zip(safety_summaries.chunks_mut(chunk_size))
                {
                    scope.spawn(move || {
                        for (copy, out) in copy_chunk.iter().zip(out_chunk.iter_mut()) {
                            *out = summarize_safety_copy(&copy.path);
                        }
                    });
                }
                scanned = records(&folder);
            } else if let Some((copy, out)) =
                safety_copies.first().zip(safety_summaries.first_mut())
            {
                let folder_ref = &folder;
                let scanned_out = &mut scanned;
                scope.spawn(move || {
                    *scanned_out = records(folder_ref);
                });
                *out = summarize_safety_copy(&copy.path);
            } else {
                scanned = records(&folder);
            }
        });
        let (present_files, shared_bytes) = shared_result;
        let scanned = scanned?;
        let mut points = Vec::with_capacity(scanned.len() + safety_copies.len());
        let mut total_bytes = shared_bytes;
        for ScannedPoint {
            stem,
            record,
            size_bytes,
        } in scanned
        {
            total_bytes += size_bytes;
            let missing = record
                .files
                .iter()
                .any(|hash| !present_files.contains(hash.as_str()));
            points.push(RestorePoint {
                path: point_file(&folder, &stem).display().to_string(),
                kind: record.kind,
                saved_at: record.saved_at,
                size_bytes,
                summary: record.summary,
                problem: record.problem.or_else(|| {
                    missing.then(|| "an attachment file it keeps is missing".to_owned())
                }),
                update_version: None,
            });
        }
        for (copy, summary) in safety_copies.into_iter().zip(safety_summaries) {
            total_bytes += copy.size_bytes;
            points.push(RestorePoint {
                kind: match copy.kind {
                    crate::SafetyBackupKind::Safety => RestorePointKind::Safety,
                    crate::SafetyBackupKind::PreMigration => RestorePointKind::PreMigration,
                },
                update_version: updated_to(&copy.path),
                problem: summary.is_none().then(|| "it could not be read".to_owned()),
                path: copy.path,
                saved_at: copy.saved_at,
                size_bytes: copy.size_bytes,
                summary,
            });
        }
        // RFC 3339 timestamps in UTC with one precision sort as text.
        points.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then(a.path.cmp(&b.path)));
        Ok(RestorePointList {
            points,
            total_bytes,
        })
    }

    /// Writes, checks and records one point, then keeps the newest seven. The caller holds the
    /// folder's lock.
    fn save_point(
        &self,
        folder: &Path,
        kind: RestorePointKind,
        now: DateTime<FixedOffset>,
    ) -> Result<RestorePoint, Error> {
        clear_unfinished(folder)?;
        let saved = now.with_timezone(&Utc);
        let stem = format!(
            "{}-{}-{}",
            saved.format("%Y%m%dT%H%M%SZ"),
            if kind == RestorePointKind::Daily {
                "daily"
            } else {
                "manual"
            },
            &Uuid::new_v4().simple().to_string()[..8]
        );
        let path = point_file(folder, &stem);
        let uploads = self.attachment_backup_lock()?;
        let store = folder.join(SHARED_FILES_FOLDER);
        save_snapshot_packed(
            &self.connection,
            &self.attachment_directory()?,
            &path,
            true,
            &Packing::Shared(&store),
            None,
        )?;
        drop(uploads);
        // The schema check and summary run on the file just written and validated above;
        // read the shared hash list from that same open connection.
        let CheckedPoint {
            summary,
            problem,
            files,
        } = match check_and_hashes(&path) {
            Ok(checked) => checked,
            Err(error) => {
                let _ = fs::remove_file(&path);
                return Err(error);
            }
        };
        let record = Record {
            kind,
            saved_at: saved.to_rfc3339_opts(SecondsFormat::Secs, true),
            local_date: now.date_naive().to_string(),
            summary,
            problem,
            files,
        };
        let staged = tempfile::Builder::new()
            .prefix(".tmp")
            .tempfile_in(folder)
            .map_err(io)?;
        serde_json::to_writer(&staged, &record)?;
        staged.as_file().sync_all().map_err(io)?;
        staged
            .persist_noclobber(record_file(folder, &stem))
            .map_err(|error| io(error.error))?;
        sync_directory(folder)?;
        let size_bytes = fs::metadata(&path).map_or(0, |m| m.len());
        prune(folder)?;
        Ok(RestorePoint {
            path: path.display().to_string(),
            kind,
            saved_at: record.saved_at,
            size_bytes,
            summary: record.summary,
            problem: record.problem,
            update_version: None,
        })
    }
}

fn point_file(folder: &Path, stem: &str) -> PathBuf {
    folder.join(format!("{stem}.sqlite3"))
}

fn record_file(folder: &Path, stem: &str) -> PathBuf {
    folder.join(format!("{stem}.json"))
}

/// The version of ticketd that updated the Workspace after this copy was saved.
fn updated_to(path: &str) -> Option<String> {
    let (_, version) = path
        .strip_suffix(".sqlite3")?
        .rsplit_once(PRE_MIGRATION_VERSION_MARKER)?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+');
    (!version.is_empty() && version.bytes().all(plain)).then(|| version.to_owned())
}

/// The folder's lock. With `wait` it is taken even when another process holds it for a
/// moment; without, a held lock gives `None`.
fn lock(folder: &Path, wait: bool) -> Result<Option<File>, Error> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(LOCK))
        .map_err(io)?;
    let contended = fs2::lock_contended_error().raw_os_error();
    for _ in 0..if wait { 200 } else { 1 } {
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => return Ok(Some(file)),
            Err(error) if error.raw_os_error() == contended => {
                if wait {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            Err(error) => return Err(io(error)),
        }
    }
    Ok(None)
}

fn summarize_safety_copy(path: &str) -> Option<WorkspaceSummary> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(Error::from)
    .and_then(|connection| summarize(&connection))
    .ok()
}

struct ScannedPoint {
    stem: String,
    record: Record,
    size_bytes: u64,
}

/// The points in a folder: those with a readable record, and those whose record is there but
/// cannot be read.
struct Found {
    /// Readable points, newest first.
    points: Vec<ScannedPoint>,
    /// Stems of points whose record is damaged. They were finished once, so they are not
    /// cleared as unfinished and what they need is not pruned; they are not listed, as
    /// nothing is known about them.
    unreadable: BTreeSet<String>,
}

enum ScanEntry {
    Skip,
    Point(ScannedPoint),
    Unreadable(String),
}

fn inspect_record(folder: &Path, stem: &str, json_path: &Path) -> Result<ScanEntry, Error> {
    let Some(size_bytes) = file_size(&point_file(folder, stem))? else {
        return Ok(ScanEntry::Skip);
    };
    Ok(
        match fs::read(json_path)
            .map_err(Error::from)
            .and_then(|bytes| Ok(serde_json::from_slice::<Record>(&bytes)?))
        {
            Ok(record) => ScanEntry::Point(ScannedPoint {
                stem: stem.to_owned(),
                record,
                size_bytes,
            }),
            Err(_) => ScanEntry::Unreadable(stem.to_owned()),
        },
    )
}

fn scan(folder: &Path) -> Result<Found, Error> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Found {
                points: Vec::new(),
                unreadable: BTreeSet::new(),
            });
        }
        Err(error) => return Err(io(error)),
    };
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let path = entry.map_err(io)?.path();
        let Some(stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".json"))
            .filter(|stem| !stem.starts_with('.'))
        else {
            continue;
        };
        candidates.push((stem.to_owned(), path));
    }
    let inspected: Vec<Result<ScanEntry, Error>> = if candidates.len() < 4 {
        candidates
            .iter()
            .map(|(stem, path)| inspect_record(folder, stem, path))
            .collect()
    } else {
        let workers = crate::attachment_previews::io_worker_count(candidates.len());
        let chunk_size = candidates.len().div_ceil(workers);
        let mut results: Vec<Option<Result<ScanEntry, Error>>> =
            (0..candidates.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            for (cand_chunk, out_chunk) in candidates
                .chunks(chunk_size)
                .zip(results.chunks_mut(chunk_size))
            {
                scope.spawn(move || {
                    for ((stem, path), out) in cand_chunk.iter().zip(out_chunk.iter_mut()) {
                        *out = Some(inspect_record(folder, stem, path));
                    }
                });
            }
        });
        results.into_iter().flatten().collect()
    };
    let mut points = Vec::new();
    let mut unreadable = BTreeSet::new();
    for outcome in inspected {
        match outcome? {
            ScanEntry::Skip => {}
            ScanEntry::Point(point) => points.push(point),
            ScanEntry::Unreadable(stem) => {
                unreadable.insert(stem);
            }
        }
    }
    points.sort_by(|a, b| {
        b.record
            .saved_at
            .cmp(&a.record.saved_at)
            .then(b.stem.cmp(&a.stem))
    });
    Ok(Found { points, unreadable })
}

/// The finished points, newest first. A record that cannot be read leaves its point out of
/// the list and out of the retention, so it is never deleted.
fn records(folder: &Path) -> Result<Vec<ScannedPoint>, Error> {
    Ok(scan(folder)?.points)
}

fn missing_shared_files(folder: &Path, record: &Record) -> bool {
    let shared = folder.join(SHARED_FILES_FOLDER);
    if record.files.len() < 16 {
        return record.files.iter().any(|hash| !shared.join(hash).is_file());
    }
    let Ok(entries) = fs::read_dir(&shared) else {
        return !record.files.is_empty();
    };
    let mut present = HashSet::new();
    for entry in entries.filter_map(Result::ok) {
        let is_file = match entry.file_type() {
            Ok(file_type) if file_type.is_file() => true,
            Ok(file_type) if file_type.is_dir() => false,
            _ => entry.path().is_file(),
        };
        if is_file && let Some(name) = entry.file_name().to_str() {
            present.insert(name.to_owned());
        }
    }
    record
        .files
        .iter()
        .any(|hash| !present.contains(hash.as_str()))
}

fn scan_shared_files(folder: &Path) -> (HashSet<String>, u64) {
    let mut present = HashSet::new();
    let mut bytes = 0_u64;
    let Ok(entries) = fs::read_dir(folder) else {
        return (present, bytes);
    };
    for entry in entries.filter_map(Result::ok) {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_file() {
            bytes += metadata.len();
            if let Some(name) = entry.file_name().to_str() {
                present.insert(name.to_owned());
            }
        }
    }
    (present, bytes)
}

/// Removes what an interrupted save left: staged files and points that were never recorded.
fn clear_unfinished(folder: &Path) -> Result<(), Error> {
    let found = scan(folder)?;
    let finished: BTreeSet<String> = found
        .points
        .into_iter()
        .map(|point| point.stem)
        .chain(found.unreadable)
        .collect();
    for entry in fs::read_dir(folder).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let unfinished = if name == LOCK || is_directory(&path)? {
            false
        } else if let Some(stem) = name.strip_suffix(".sqlite3") {
            !finished.contains(stem)
        } else {
            name.starts_with(".tmp")
                || name
                    .strip_suffix(".json")
                    .is_some_and(|stem| !finished.contains(stem))
        };
        if unfinished {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

/// Keeps the newest seven daily and saved-by-you points, then deletes the attachment files
/// that none of the rest needs. What a point needs is its record's list and the inventory of
/// the point itself, which counts only when it is the one its container vouches for; when a
/// point's inventory cannot be read or verified, no file is deleted.
fn prune(folder: &Path) -> Result<(), Error> {
    let Found {
        points: all,
        unreadable,
    } = scan(folder)?;
    for point in all.iter().skip(RESTORE_POINTS_KEPT) {
        // The record goes first: a point without one is cleared as unfinished.
        fs::remove_file(record_file(folder, &point.stem)).map_err(io)?;
        let _ = fs::remove_file(point_file(folder, &point.stem));
    }
    let mut needed: HashSet<String> = all
        .iter()
        .take(RESTORE_POINTS_KEPT)
        .flat_map(|point| point.record.files.iter().cloned())
        .collect();
    // A record can parse and still name the wrong files, so every retained point's own
    // verified inventory counts too.
    let retained: Vec<PathBuf> = all
        .iter()
        .take(RESTORE_POINTS_KEPT)
        .map(|point| point_file(folder, &point.stem))
        .chain(unreadable.iter().map(|stem| point_file(folder, stem)))
        .collect();
    if retained.len() <= 1 {
        for path in &retained {
            match trusted_shared_hashes(path) {
                Ok(hashes) => needed.extend(hashes),
                Err(_) => return Ok(()),
            }
        }
    } else {
        let workers = std::thread::available_parallelism()
            .map_or(4, |count| count.get().clamp(2, 8))
            .min(retained.len());
        let next = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);
        let results: Vec<Result<HashSet<String>, ()>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let retained = &retained;
                    let next = &next;
                    let failed = &failed;
                    scope.spawn(move || {
                        let mut local = HashSet::new();
                        while !failed.load(Ordering::Acquire) {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(path) = retained.get(index) else {
                                break;
                            };
                            match trusted_shared_hashes(path) {
                                Ok(hashes) => local.extend(hashes),
                                Err(_) => {
                                    failed.store(true, Ordering::Release);
                                    return Err(());
                                }
                            }
                        }
                        Ok(local)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or(Err(())))
                .collect()
        });
        if failed.load(Ordering::Acquire) {
            return Ok(());
        }
        for result in results {
            match result {
                Ok(hashes) => needed.extend(hashes),
                Err(()) => return Ok(()),
            }
        }
    }
    let Ok(entries) = fs::read_dir(folder.join(SHARED_FILES_FOLDER)) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry.map_err(io)?.path();
        let kept = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| needed.contains(name));
        if !kept {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

struct CheckedPoint {
    summary: Option<WorkspaceSummary>,
    problem: Option<String>,
    files: Vec<String>,
}

/// Checks required schema objects, summarizes, and reads distinct shared file hashes in one open
/// for a point whose integrity, foreign keys, FTS5 indexes, and files were just verified.
fn check_and_hashes(path: &Path) -> Result<CheckedPoint, Error> {
    let connection = open_backup(path)?;
    let (summary, problem) = match check_schema_and_summarize(&connection)? {
        BackupCheck::Valid { summary, .. } => (Some(summary), None),
        other => (None, other.refusal()),
    };
    let files = if crate::backup::table_exists(&connection, "ticketd_backup_files")? {
        let mut query = connection.prepare("SELECT DISTINCT sha256 FROM ticketd_backup_files")?;
        query
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?
    } else {
        Vec::new()
    };
    Ok(CheckedPoint {
        summary,
        problem,
        files,
    })
}

/// The size of `path` when it is a file, or `None` when not there or not a file.
/// Only "not there" means absent: a path that cannot be read at all is an error,
/// so that nothing is cleared on the strength of it.
fn file_size(path: &Path) -> Result<Option<u64>, Error> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file().then_some(metadata.len())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io(error)),
    }
}

/// [`file_size`], for a folder.
fn is_directory(path: &Path) -> Result<bool, Error> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io(error)),
    }
}

/// Reads and verifies the shared attachment file hashes needed by a restore point: its
/// inventory is believed only when it is the one the container's header vouches for, as a
/// restore checks it.
fn trusted_shared_hashes(path: &Path) -> Result<HashSet<String>, Error> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    if !crate::backup::table_exists(&connection, "ticketd_backup_files")? {
        // A packaged point (it has a container header) that lost its inventory is damaged,
        // not empty. One with neither table never held attachment files.
        if crate::backup::table_exists(&connection, "ticketd_backup_container")? {
            return Err(Error::Backup(
                "the file inventory of a restore point is missing".into(),
            ));
        }
        // The point's own attachment rows are the independent evidence: one that lists an
        // attachment a backup keeps lost its inventory, and may need files nothing else names.
        if crate::backup_archive::keeps_attachment_files(&connection)? {
            return Err(Error::Backup(
                "a restore point lists attachments but has no file inventory".into(),
            ));
        }
        return Ok(HashSet::new());
    }
    crate::backup_archive::verified_inventory_hashes(&connection)?.ok_or_else(|| {
        Error::Backup("the file inventory of a restore point is incomplete or damaged".into())
    })
}

#[cfg(test)]
mod daily_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    #[allow(clippy::unwrap_used)] // A failed fixture or backup fails the test.
    fn the_daily_check_distinguishes_contention_from_a_damaged_copy() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let now = DateTime::parse_from_rfc3339("2026-11-26T08:52:00+10:00").unwrap();
        let previous = workspace
            .save_daily_restore_point_at(now - chrono::Duration::days(1))
            .unwrap()
            .unwrap();
        let folder = workspace.restore_points_folder().unwrap();
        fs::create_dir_all(&folder).unwrap();
        let starts = Cell::new(0);
        let check = || {
            workspace
                .save_daily_restore_point_at_with(now, || starts.set(starts.get() + 1))
                .unwrap()
        };

        let held = lock(&folder, true).unwrap().unwrap();
        assert_eq!(check(), DailyRestorePointOutcome::Skipped);
        drop(held);
        assert_eq!(starts.get(), 0);

        let saved = check().into_saved().unwrap();
        assert_eq!(check(), DailyRestorePointOutcome::AlreadyVerified);
        assert_eq!(starts.get(), 1);

        let manifest = Path::new(&saved.path).with_extension("json");
        let mut record: Record = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        record.problem = Some("test record could not be restored".into());
        fs::write(&manifest, serde_json::to_vec(&record).unwrap()).unwrap();

        assert_eq!(check(), DailyRestorePointOutcome::AlreadyDamaged);
        assert_eq!(
            workspace.restore_points().unwrap().points,
            vec![
                RestorePoint {
                    problem: record.problem,
                    ..saved
                },
                previous,
            ]
        );
        assert_eq!(starts.get(), 1);
    }
}
