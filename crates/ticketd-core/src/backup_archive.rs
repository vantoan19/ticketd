//! Single-file attachment backup container, independent of the workspace schema.
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};

use rusqlite::{Connection, MAIN_DB, blob::ZeroBlob, params};
use sha2::{Digest, Sha256};

use crate::{Error, backup::table_exists};

fn io_workers() -> usize {
    std::thread::available_parallelism().map_or(4, |count| count.get().clamp(2, 8))
}

/// Threshold where spawning worker threads pays off over sequential execution.
const PARALLEL_THRESHOLD: usize = 8;

/// Format a SHA-256 digest as lowercase hex without intermediate allocations.
fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Sync a written file before a single directory `F_FULLFSYNC` on macOS.
///
/// Rust's `File::sync_data()` still invokes `F_FULLFSYNC` on macOS (~5 ms per file).
/// Calling POSIX `fsync(2)` via `rustix` flushes file pages and metadata to storage
/// cache so the caller's trailing `sync_directory()` `F_FULLFSYNC` persists the batch
/// in one barrier.
pub(crate) fn sync_file(file: &File) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        rustix::fs::fsync(file).map_err(std::io::Error::from)
    }
    #[cfg(not(target_os = "macos"))]
    {
        file.sync_all()
    }
}

/// Attachment files are inside the backup, as blobs: a backup saved anywhere restores anywhere.
const CONTAINER_VERSION: i64 = 1;
/// Attachment files are in a `files` folder beside the backup, one file per distinct content
/// and shared by every restore point there. Only restore points use it: see `restore_points`.
const SHARED_CONTAINER_VERSION: i64 = 2;
/// Attachment files are hard links in a `<backup>.files` folder beside the backup, named by their
/// SHA-256: the backup is as complete as version 2 but costs no copy of any attachment. Only the
/// copy saved before a format migration uses it, and it restores only on this computer.
const LINKED_CONTAINER_VERSION: i64 = 3;
/// Where restore points keep attachment files, named by their SHA-256.
pub(crate) const SHARED_FILES_FOLDER: &str = "files";

pub(crate) fn attachment_root(database: &Path) -> PathBuf {
    let mut path = database.as_os_str().to_os_string();
    path.push(".attachments");
    PathBuf::from(path)
}

pub(crate) fn sync_directory(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn checked_path(path: &str) -> Result<PathBuf, Error> {
    // Use a portable spelling: Windows separators, drive prefixes and ADS must
    // not become paths when a backup is moved between operating systems.
    if path.is_empty()
        || path.contains(['\\', ':', '\0'])
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || Path::new(path).is_absolute()
    {
        return Err(Error::Backup(format!(
            "unsafe attachment backup path: {path}"
        )));
    }
    Ok(PathBuf::from(path))
}

/// All retained files, including unreferenced snapshots and future quarantine.
/// In-progress staging and the coordination lock are not retained content.
fn retained_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), Error> {
    if !directory.exists() {
        return Ok(());
    }
    // An Undo moves a file from `quarantine` to `bytes` without the upload lock. Listing
    // `quarantine` first, even before `directory` as the move can create `bytes`, may list
    // the file twice but never misses it.
    let quarantine = directory.join("quarantine");
    match quarantine.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => retained_files(root, &quarantine, files)?,
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        // The loop below passes over the folder, so a failed look would leave it out.
        Err(error) => return Err(error.into()),
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if directory == root
            && (name == ".uploads.lock" || name.to_string_lossy().starts_with(".upload-"))
        {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() || (!kind.is_dir() && !kind.is_file()) {
            return Err(Error::Backup(format!(
                "attachment storage contains a non-regular entry: {}",
                entry.path().display()
            )));
        }
        if kind.is_dir() {
            if name != "quarantine" {
                retained_files(root, &entry.path(), files)?;
            }
        } else {
            let relative = entry
                .path()
                .strip_prefix(root)
                .map_err(|e| Error::Backup(e.to_string()))?
                .to_str()
                .ok_or_else(|| Error::Backup("attachment paths must be Unicode".into()))?
                .replace('\\', "/");
            checked_path(&relative)?;
            files.push((relative, entry.path()));
        }
    }
    #[cfg(test)]
    if (directory.ends_with("bytes") || directory.ends_with("quarantine"))
        && let Some(run) = AFTER_FIRST_LOOK.take()
    {
        run();
    }
    Ok(())
}

pub(crate) fn digest(reader: &mut impl Read) -> Result<String, Error> {
    transfer(reader, &mut std::io::sink()).map(|(_, hash)| hash)
}

fn transfer(reader: &mut impl Read, writer: &mut impl Write) -> Result<(u64, String), Error> {
    transfer_metered(reader, writer, None)
}

/// The work a backup does, counted in bytes read, so a caller can show a percent. The total is
/// fixed before the work starts; the percent is reported only when its whole number rises.
pub(crate) struct Meter<'a> {
    total: u64,
    done: std::cell::Cell<u64>,
    reported: std::cell::Cell<Option<u8>>,
    report: &'a dyn Fn(u8),
}

impl<'a> Meter<'a> {
    pub(crate) fn new(total: u64, report: &'a dyn Fn(u8)) -> Self {
        let meter = Self {
            total,
            done: std::cell::Cell::new(0),
            reported: std::cell::Cell::new(None),
            report,
        };
        meter.report_percent(0);
        meter
    }

    pub(crate) fn add(&self, bytes: u64) {
        let done = self.done.get().saturating_add(bytes);
        self.done.set(done);
        let percent = (done.min(self.total) * 100)
            .checked_div(self.total)
            .map_or(0, |percent| percent as u8);
        self.report_percent(percent);
    }

    /// The backup is complete whatever the estimate said.
    pub(crate) fn finish(&self) {
        self.report_percent(100);
    }

    fn report_percent(&self, percent: u8) {
        if self.reported.get().is_none_or(|last| percent > last) {
            self.reported.set(Some(percent));
            (self.report)(percent);
        }
    }
}

fn transfer_metered(
    reader: &mut impl Read,
    writer: &mut impl Write,
    meter: Option<&Meter<'_>>,
) -> Result<(u64, String), Error> {
    let mut hash = Sha256::new();
    let mut total = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        writer.write_all(&buffer[..read])?;
        hash.update(&buffer[..read]);
        total += read as u64;
        if let Some(meter) = meter {
            meter.add(read as u64);
        }
    }
    Ok((total, format!("{:x}", hash.finalize())))
}

#[cfg(test)]
thread_local! {
    pub(crate) static INVENTORY_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Runs once, after the walk has listed the first `bytes` or `quarantine` folder it meets.
    pub(crate) static AFTER_FIRST_LOOK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

/// Capture paths without retaining file handles. The caller holds the upload lock.
pub(crate) fn retained_file_inventory(root: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
    if root.exists() && root.symlink_metadata()?.file_type().is_symlink() {
        return Err(Error::Backup("managed attachment storage must not be a symbolic link; preserve its files and restore a complete backup".into()));
    }
    let mut files = Vec::new();
    #[cfg(test)]
    INVENTORY_WALKS.set(INVENTORY_WALKS.get() + 1);
    if !root.exists() {
        return Ok(files);
    }
    let mut subdirs = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".uploads.lock" || name.to_string_lossy().starts_with(".upload-") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() || (!kind.is_dir() && !kind.is_file()) {
            return Err(Error::Backup(format!(
                "attachment storage contains a non-regular entry: {}",
                entry.path().display()
            )));
        }
        if kind.is_dir() {
            subdirs.push(entry.path());
        } else {
            let relative = entry
                .path()
                .strip_prefix(root)
                .map_err(|e| Error::Backup(e.to_string()))?
                .to_str()
                .ok_or_else(|| Error::Backup("attachment paths must be Unicode".into()))?
                .replace('\\', "/");
            checked_path(&relative)?;
            files.push((relative, entry.path()));
        }
    }
    if subdirs.len() < PARALLEL_THRESHOLD {
        for dir in subdirs {
            retained_files(root, &dir, &mut files)?;
        }
        return Ok(files);
    }
    let workers = io_workers().min(subdirs.len());
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let results: Vec<Result<Vec<(String, PathBuf)>, Error>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let subdirs = &subdirs;
                let next = &next;
                let stop = &stop;
                scope.spawn(move || {
                    let mut local = Vec::new();
                    while !stop.load(Ordering::Acquire) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(dir) = subdirs.get(index) else {
                            break;
                        };
                        if let Err(error) = retained_files(root, dir, &mut local) {
                            stop.store(true, Ordering::Release);
                            return Err(error);
                        }
                    }
                    Ok(local)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err(Error::Backup("inventory worker panicked".into())))
            })
            .collect()
    });
    for result in results {
        files.extend(result?);
    }
    Ok(files)
}

/// Points each file an Undo has restored since the inventory was captured at its new place.
/// The caller holds the upload lock and the database writer barrier.
pub(crate) fn follow_undo(files: &mut [(String, PathBuf)]) -> Result<(), Error> {
    for (relative, source) in files.iter_mut() {
        if relative.contains("/quarantine/") {
            let retained = open_retained(source, relative)?;
            if retained != *source {
                *relative = relative.replacen("/quarantine/", "/bytes/", 1);
                *source = retained;
            }
        }
    }
    Ok(())
}

fn quarantine_fallback(source: &Path) -> Result<PathBuf, Error> {
    let parent = source
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| Error::Backup("invalid retained byte path".into()))?;
    Ok(parent.join("bytes").join(
        source
            .file_name()
            .ok_or_else(|| Error::Backup("invalid retained filename".into()))?,
    ))
}

/// The retained file to read for `source`. Cleanup holds the upload lock, but canonical Undo may
/// restore a file after inventory capture. It can only move quarantine -> bytes here.
fn open_retained(source: &Path, relative: &str) -> Result<PathBuf, Error> {
    match fs::metadata(source) {
        Ok(_) => Ok(source.to_path_buf()),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && relative.contains("/quarantine/") =>
        {
            quarantine_fallback(source)
        }
        Err(error) => Err(error.into()),
    }
}

/// Open `source` directly without a redundant `stat`, falling back to `bytes/` only on ENOENT
/// for quarantined paths.
fn open_retained_file(source: &Path, relative: &str) -> Result<(File, PathBuf), Error> {
    match File::open(source) {
        Ok(file) => Ok((file, source.to_path_buf())),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && relative.contains("/quarantine/") =>
        {
            let fallback = quarantine_fallback(source)?;
            Ok((File::open(&fallback)?, fallback))
        }
        Err(error) => Err(error.into()),
    }
}

/// Small files are read once into a reused buffer instead of double-reading + ZeroBlob.
const INLINE_PACK_MAX: u64 = 4 * 1024 * 1024;

enum PackedEntry {
    Inline {
        relative: String,
        size: u64,
        hash: String,
        data: Vec<u8>,
    },
    Stream {
        relative: String,
        path: PathBuf,
        size: u64,
    },
}

fn read_exact_capped(input: &mut File, size: u64, relative: &str) -> Result<Vec<u8>, Error> {
    let mut buffer = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    let read = input
        .take(size.saturating_add(1))
        .read_to_end(&mut buffer)?;
    if read as u64 != size {
        return Err(Error::Backup(format!(
            "attachment changed during backup: {relative}"
        )));
    }
    Ok(buffer)
}

fn insert_streamed_file(
    tx: &Connection,
    relative: &str,
    path: &Path,
    size: u64,
    input: Option<File>,
) -> Result<(), Error> {
    let blob_size = i32::try_from(size)
        .ok()
        .filter(|_| size <= crate::attachments::MAX_BACKUP_FILE_BYTES)
        .ok_or_else(|| too_large(tx, relative, size))?;
    let mut input = match input {
        Some(file) => file,
        None => File::open(path)?,
    };
    // The checksum is known before the row is written. Updating a row afterwards would
    // rewrite its whole blob and leave the old pages free, doubling the backup's size.
    let (hashed, hash) = transfer(&mut input, &mut std::io::sink())?;
    if hashed != size {
        return Err(Error::Backup(format!(
            "attachment changed during backup: {relative}"
        )));
    }
    tx.prepare_cached(
        "INSERT INTO ticketd_backup_files(path, size_bytes, sha256, data) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![relative, size, hash, ZeroBlob(blob_size)])?;
    let id = tx.last_insert_rowid();
    let mut blob = tx.blob_open(MAIN_DB, "ticketd_backup_files", "data", id, false)?;
    input.seek(SeekFrom::Start(0))?;
    let (copied, copied_hash) = transfer(&mut input, &mut blob)?;
    drop(blob);
    if copied != size || copied_hash != hash {
        return Err(Error::Backup(format!(
            "attachment changed during backup: {relative}"
        )));
    }
    Ok(())
}

/// The caller holds the upload lock; ordinary writes can resume while bytes stream.
pub(crate) fn pack(
    connection: &Connection,
    files: Vec<(String, PathBuf)>,
    verify: bool,
) -> Result<(), Error> {
    let has_attachments = table_exists(connection, "attachments")?
        && connection.query_row("SELECT EXISTS(SELECT 1 FROM attachments)", [], |r| {
            r.get::<_, bool>(0)
        })?;
    if files.is_empty() && !has_attachments {
        return Ok(());
    }
    let tx = connection.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE ticketd_backup_container(version INTEGER NOT NULL, inventory_sha256 TEXT NOT NULL);
         INSERT INTO ticketd_backup_container VALUES (1, '');
         CREATE TABLE ticketd_backup_files(path TEXT NOT NULL UNIQUE, size_bytes INTEGER NOT NULL, sha256 TEXT NOT NULL, data BLOB NOT NULL);"
    )?;
    if files.len() < PARALLEL_THRESHOLD {
        let mut buffer = Vec::new();
        for (relative, source) in files {
            let (mut input, path) = open_retained_file(&source, &relative)?;
            let size = input.metadata()?.len();
            if size <= INLINE_PACK_MAX {
                let _ = i32::try_from(size)
                    .ok()
                    .ok_or_else(|| too_large(&tx, &relative, size))?;
                buffer.clear();
                let read = (&mut input)
                    .take(size.saturating_add(1))
                    .read_to_end(&mut buffer)?;
                if read as u64 != size {
                    return Err(Error::Backup(format!(
                        "attachment changed during backup: {relative}"
                    )));
                }
                let hash = sha256_hex(&buffer);
                tx.prepare_cached(
                    "INSERT INTO ticketd_backup_files(path, size_bytes, sha256, data) VALUES (?1, ?2, ?3, ?4)",
                )?
                .execute(params![relative, size, hash, buffer.as_slice()])?;
            } else {
                insert_streamed_file(&tx, &relative, &path, size, Some(input))?;
            }
        }
    } else {
        let workers = io_workers().min(files.len());
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let mut first_error = None;
        std::thread::scope(|scope| {
            let (sender, receiver) = mpsc::sync_channel::<Result<PackedEntry, Error>>(workers * 4);
            for _ in 0..workers {
                let files = &files;
                let next = &next;
                let stop = &stop;
                let sender = sender.clone();
                scope.spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some((relative, source)) = files.get(index) else {
                            break;
                        };
                        let prepared = (|| -> Result<PackedEntry, Error> {
                            let (mut input, path) = open_retained_file(source, relative)?;
                            let size = input.metadata()?.len();
                            if size <= INLINE_PACK_MAX {
                                let data = read_exact_capped(&mut input, size, relative)?;
                                let hash = sha256_hex(&data);
                                Ok(PackedEntry::Inline {
                                    relative: relative.clone(),
                                    size,
                                    hash,
                                    data,
                                })
                            } else {
                                Ok(PackedEntry::Stream {
                                    relative: relative.clone(),
                                    path,
                                    size,
                                })
                            }
                        })();
                        let failed = prepared.is_err();
                        if failed {
                            stop.store(true, Ordering::Release);
                        }
                        if sender.send(prepared).is_err() {
                            break;
                        }
                        if failed {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            for item in receiver {
                let outcome = match item {
                    Ok(PackedEntry::Inline {
                        relative,
                        size,
                        hash,
                        data,
                    }) => tx
                        .prepare_cached(
                            "INSERT INTO ticketd_backup_files(path, size_bytes, sha256, data) VALUES (?1, ?2, ?3, ?4)",
                        )
                        .and_then(|mut stmt| stmt.execute(params![relative, size, hash, data]))
                        .map(|_| ())
                        .map_err(Error::from),
                    Ok(PackedEntry::Stream {
                        relative,
                        path,
                        size,
                    }) => insert_streamed_file(&tx, &relative, &path, size, None),
                    Err(error) => Err(error),
                };
                if let Err(error) = outcome {
                    stop.store(true, Ordering::Release);
                    first_error = Some(error);
                    break;
                }
            }
        });
        if let Some(error) = first_error {
            return Err(error);
        }
    }
    let inventory = inventory_digest(&tx)?;
    tx.execute(
        "UPDATE ticketd_backup_container SET inventory_sha256=?1",
        [inventory],
    )?;
    tx.commit()?;
    if verify {
        validate(connection)?;
    }
    Ok(())
}

fn lock_for_hash(
    hash_locks: &Mutex<HashMap<String, Arc<Mutex<()>>>>,
    hash: &str,
) -> Arc<Mutex<()>> {
    let mut map = hash_locks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.entry(hash.to_owned())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn pack_external_one(
    relative: &str,
    source: &Path,
    store: &Path,
    kind: ExternalFiles,
    verified: &Mutex<HashMap<String, Option<u64>>>,
    hash_locks: &Mutex<HashMap<String, Arc<Mutex<()>>>>,
    mut progress: impl FnMut(u64),
) -> Result<(String, u64, String), Error> {
    let (mut input, path) = open_retained_file(source, relative)?;
    let size = input.metadata()?.len();
    let can_link =
        kind == ExternalFiles::Linked && !crate::attachments::natively_openable(relative);
    let (hash, inline) = if !can_link && size <= INLINE_PACK_MAX {
        let data = read_exact_capped(&mut input, size, relative)?;
        let hash = sha256_hex(&data);
        progress(size);
        (hash, Some(data))
    } else {
        let mut hasher = Sha256::new();
        let mut hashed = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            hashed += read as u64;
            progress(read as u64);
        }
        if hashed != size {
            return Err(Error::Backup(format!(
                "attachment changed during backup: {relative}"
            )));
        }
        (format!("{:x}", hasher.finalize()), None)
    };
    if verified
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(&hash)
    {
        return Ok((relative.to_owned(), size, hash));
    }
    let guard = lock_for_hash(hash_locks, &hash);
    let _hash_lock = guard
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if verified
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(&hash)
    {
        return Ok((relative.to_owned(), size, hash));
    }
    let shared = store.join(&hash);
    let unchanged_size = if kept_unchanged(&shared, size, &hash) {
        // The same bytes are already kept for an earlier point.
        Some(size)
    } else if can_link && fs::hard_link(&path, &shared).is_ok() {
        // Ticketd never writes retained files in place, only moves or deletes them, and a
        // link keeps the bytes through either. A file handed to an application to open
        // may be saved in place, which would change the backup too: it is copied below,
        // as is any file the file system cannot link.
        fs::metadata(&shared)
            .is_ok_and(|metadata| metadata.len() == size)
            .then_some(size)
    } else {
        let mut staged = tempfile::NamedTempFile::new_in(store)?;
        if let Some(data) = inline {
            staged.write_all(&data)?;
        } else {
            input.seek(SeekFrom::Start(0))?;
            let (copied, copied_hash) = transfer(&mut input, &mut staged)?;
            if copied != size || copied_hash != hash {
                return Err(Error::Backup(format!(
                    "attachment changed during backup: {relative}"
                )));
            }
        }
        sync_file(staged.as_file())?;
        staged
            .persist(&shared)
            .map_err(|error| Error::Directory(error.error))?;
        None
    };
    verified
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(hash.clone(), unchanged_size);
    Ok((relative.to_owned(), size, hash))
}

/// [`pack`] for a restore point: the files go into `store`, one file per distinct content, and
/// the point records only their names. The caller holds the upload lock. A file already in the
/// store is not copied again, which is what makes seven points cost about one copy.
/// Returns `(hash -> size)` for entries verified unchanged on disk via `kept_unchanged`.
pub(crate) fn pack_external(
    connection: &Connection,
    files: Vec<(String, PathBuf)>,
    store: &Path,
    kind: ExternalFiles,
    meter: Option<&Meter<'_>>,
    verify: bool,
) -> Result<HashMap<String, u64>, Error> {
    let version = match kind {
        ExternalFiles::Copied => SHARED_CONTAINER_VERSION,
        ExternalFiles::Linked => LINKED_CONTAINER_VERSION,
    };
    let has_attachments = table_exists(connection, "attachments")?
        && connection.query_row("SELECT EXISTS(SELECT 1 FROM attachments)", [], |r| {
            r.get::<_, bool>(0)
        })?;
    if files.is_empty() && !has_attachments {
        return Ok(HashMap::new());
    }
    fs::create_dir_all(store)?;
    let tx = connection.unchecked_transaction()?;
    tx.execute_batch(&format!(
        "CREATE TABLE ticketd_backup_container(version INTEGER NOT NULL, inventory_sha256 TEXT NOT NULL);
         INSERT INTO ticketd_backup_container VALUES ({version}, '');
         CREATE TABLE ticketd_backup_files(path TEXT NOT NULL UNIQUE, size_bytes INTEGER NOT NULL, sha256 TEXT NOT NULL, data BLOB NOT NULL);"
    ))?;
    let verified = Mutex::new(HashMap::new());
    let hash_locks = Mutex::new(HashMap::new());
    if files.len() < PARALLEL_THRESHOLD {
        for (relative, source) in files {
            let (relative, size, hash) = pack_external_one(
                &relative,
                &source,
                store,
                kind,
                &verified,
                &hash_locks,
                |bytes| {
                    if let Some(meter) = meter {
                        meter.add(bytes);
                    }
                },
            )?;
            tx.prepare_cached(
                "INSERT INTO ticketd_backup_files(path, size_bytes, sha256, data) VALUES (?1, ?2, ?3, x'')",
            )?
            .execute(params![relative, size, hash])?;
        }
    } else {
        enum ExternalMsg {
            Progress(u64),
            Done(Result<(String, u64, String), Error>),
        }
        let workers = io_workers().min(files.len());
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let mut first_error = None;
        std::thread::scope(|scope| {
            let (sender, receiver) = mpsc::sync_channel::<ExternalMsg>(workers * 8);
            for _ in 0..workers {
                let files = &files;
                let next = &next;
                let stop = &stop;
                let verified = &verified;
                let hash_locks = &hash_locks;
                let sender = sender.clone();
                scope.spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some((relative, source)) = files.get(index) else {
                            break;
                        };
                        let outcome = pack_external_one(
                            relative,
                            source,
                            store,
                            kind,
                            verified,
                            hash_locks,
                            |bytes| {
                                let _ = sender.send(ExternalMsg::Progress(bytes));
                            },
                        );
                        let failed = outcome.is_err();
                        if failed {
                            stop.store(true, Ordering::Release);
                        }
                        if sender.send(ExternalMsg::Done(outcome)).is_err() {
                            break;
                        }
                        if failed {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            for msg in receiver {
                match msg {
                    ExternalMsg::Progress(bytes) => {
                        if let Some(meter) = meter {
                            meter.add(bytes);
                        }
                    }
                    ExternalMsg::Done(Ok((relative, size, hash))) => {
                        let outcome = tx
                            .prepare_cached(
                                "INSERT INTO ticketd_backup_files(path, size_bytes, sha256, data) VALUES (?1, ?2, ?3, x'')",
                            )
                            .and_then(|mut stmt| stmt.execute(params![relative, size, hash]));
                        if let Err(error) = outcome {
                            stop.store(true, Ordering::Release);
                            first_error = Some(Error::from(error));
                            break;
                        }
                    }
                    ExternalMsg::Done(Err(error)) => {
                        stop.store(true, Ordering::Release);
                        first_error = Some(error);
                        break;
                    }
                }
            }
        });
        if let Some(error) = first_error {
            return Err(error);
        }
    }
    let inventory = inventory_digest(&tx)?;
    tx.execute(
        "UPDATE ticketd_backup_container SET inventory_sha256=?1",
        [inventory],
    )?;
    tx.commit()?;
    sync_directory(store)?;
    let verified_unchanged: HashMap<String, u64> = verified
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .into_iter()
        .filter_map(|(hash, size)| size.map(|size| (hash, size)))
        .collect();
    if verify {
        validate_into(connection, None, meter, Some(&verified_unchanged))?;
    }
    Ok(verified_unchanged)
}

/// How [`pack_external`] puts a file into the store.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExternalFiles {
    /// A copy, once per distinct content.
    Copied,
    /// A hard link, or a copy where the file system cannot link.
    Linked,
}

/// Whether `shared` already holds these bytes: the right length is not enough, as a file
/// damaged in place would be reused by every later point and fail each one's check. One
/// that cannot be read counts as not kept, and is written again.
fn kept_unchanged(shared: &Path, size: u64, hash: &str) -> bool {
    let Ok(mut kept) = File::open(shared) else {
        return false;
    };
    if kept.metadata().is_ok_and(|metadata| metadata.len() != size) {
        return false;
    }
    transfer(&mut kept, &mut std::io::sink())
        .is_ok_and(|(read, found)| read == size && found == hash)
}

/// The folder a backup keeps its attachment files in outside itself: `files` beside a restore
/// point, `<backup>.files` for a copy saved before a migration.
fn shared_files(connection: &Connection, version: i64) -> Result<PathBuf, Error> {
    let file = connection.path().map(Path::new).ok_or_else(|| {
        Error::Backup("a backup with attachment files outside it must be a file".into())
    })?;
    if version == LINKED_CONTAINER_VERSION {
        return Ok(linked_store(file));
    }
    file.parent()
        .map(|folder| folder.join(SHARED_FILES_FOLDER))
        .ok_or_else(|| Error::Backup("a restore point must be a file".into()))
}

/// The folder of hard links that belongs to the pre-migration copy `backup`.
pub(crate) fn linked_store(backup: &Path) -> PathBuf {
    let mut name = backup.as_os_str().to_os_string();
    name.push(".files");
    PathBuf::from(name)
}

/// A retained file too big for a backup. Name the Attachment and say what to do: the backup
/// would otherwise fail on every attempt, and nothing else can fix it.
fn too_large(connection: &Connection, relative: &str, size: u64) -> Error {
    let limit = crate::attachments::MAX_BACKUP_FILE_BYTES;
    let id = relative.split('/').next().unwrap_or_default();
    let named: Option<String> = connection
        .query_row(
            "SELECT display_name FROM attachments WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .ok();
    let which = match &named {
        Some(name) => format!("the attachment '{name}' ({id})"),
        None => format!("the retained file {relative}"),
    };
    Error::Backup(format!(
        "{which} is {size} bytes, more than the {limit} bytes a backup can hold, so no backup can be made until it is removed from storage. Save a copy elsewhere with `ticketd attachment export {id} <new-path>`, then remove it with `ticketd attachment quarantine {id}` and `ticketd attachment purge --confirm {id}` (it must not be in use)"
    ))
}

pub(crate) fn container_version(connection: &Connection) -> Result<Option<i64>, Error> {
    if !table_exists(connection, "ticketd_backup_container")? {
        return Ok(None);
    }
    let count: u64 =
        connection.query_row("SELECT COUNT(*) FROM ticketd_backup_container", [], |r| {
            r.get(0)
        })?;
    if count != 1 {
        return Err(Error::Backup(
            "invalid attachment backup container header".into(),
        ));
    }
    let version =
        connection.query_row("SELECT version FROM ticketd_backup_container", [], |r| {
            r.get(0)
        })?;
    if ![
        CONTAINER_VERSION,
        SHARED_CONTAINER_VERSION,
        LINKED_CONTAINER_VERSION,
    ]
    .contains(&version)
    {
        return Err(Error::Backup(format!(
            "unsupported attachment backup container version {version}; update ticketd"
        )));
    }
    Ok(Some(version))
}

pub(crate) fn validate(connection: &Connection) -> Result<(), Error> {
    validate_metered(connection, None)
}

/// [`validate`], counting the bytes of the attachment files it reads into `meter`.
pub(crate) fn validate_metered(
    connection: &Connection,
    meter: Option<&Meter<'_>>,
) -> Result<(), Error> {
    validate_into(connection, None, meter, None)
}

/// Validates a backup container and optionally extracts its retained files in one pass.
/// Destination I/O errors remain `Error::Directory`; source corruption remains `Error::Backup`.
pub(crate) fn validate_into(
    connection: &Connection,
    destination: Option<&Path>,
    meter: Option<&Meter<'_>>,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<(), Error> {
    let version = container_version(connection)?;
    let packaged = version.is_some();
    // `visit_files` reads every packaged blob or shared file to EOF and checks
    // both `size_bytes` and `sha256`, so this map replaces per-row SQL checks.
    let verified = if packaged {
        let expected: String = connection.query_row(
            "SELECT inventory_sha256 FROM ticketd_backup_container",
            [],
            |r| r.get(0),
        )?;
        if inventory_digest(connection)? != expected {
            return Err(Error::Backup("retained attachment file inventory is incomplete or damaged; choose a complete backup. Nothing was restored".into()));
        }
        visit_files(connection, destination, meter, preverified_shared)?
    } else if table_exists(connection, "ticketd_backup_files")? {
        return Err(Error::Backup(
            "attachment backup container header is missing".into(),
        ));
    } else {
        HashMap::new()
    };
    let present = |locator: &str, size: u64| {
        packaged
            && (verified.get(locator) == Some(&size)
                || verified.get(&crate::attachment_cleanup::quarantine_locator(locator))
                    == Some(&size))
    };
    if table_exists(connection, "attachments")? {
        let has_purge =
            connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 54;
        if has_purge
            && connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM attachments WHERE purge_state='pending')",
                [],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Err(Error::Backup("Permanent attachment purge is pending. Retry the explicit purge before creating a complete backup; no deletion was retried automatically.".into()));
        }
        // An Attachment synced from another device and not downloaded yet has no
        // bytes here to keep; the restored Workspace downloads them as before.
        let downloaded = if table_exists(connection, "sync_attachments")? {
            " AND id NOT IN (SELECT id FROM sync_attachments WHERE state != 'downloaded')"
        } else {
            ""
        };
        let retained = if has_purge {
            " AND purge_state='retained'"
        } else {
            ""
        };
        let mut query = connection.prepare(&format!(
            "SELECT display_name, locator, size_bytes FROM attachments WHERE kind='local_snapshot'{retained}{downloaded}"
        ))?;
        // Files an Artifact version opens may no longer be the File's current contents.
        for (locator, size) in crate::artifacts::retained_locators(connection)? {
            checked_path(&locator)?;
            if !present(&locator, size) {
                return Err(Error::Backup(format!(
                    "missing Artifact member bytes: {locator}; choose a complete backup. Nothing was restored"
                )));
            }
        }
        let mut rows = query.query([])?;
        let mut missing = Vec::new();
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let locator: String = row.get(1)?;
            let size: u64 = row.get(2)?;
            checked_path(&locator)?;
            if !present(&locator, size) {
                missing.push(name);
            }
        }
        if !missing.is_empty() {
            return Err(Error::Backup(format!(
                "missing attachment bytes: {}; choose a complete backup. Nothing was restored",
                missing.join(", ")
            )));
        }
    }
    if let Some(root) = destination {
        sync_directory(root)?;
    }
    Ok(())
}

/// Verifies a packaged backup's file inventory against its container header and returns its
/// distinct file hashes in a single scan, or `None` when the container header is missing or
/// the inventory digest does not match.
///
/// Restore point pruning reads retained points through this: an inventory that lost rows
/// would otherwise name fewer files than the point needs.
pub(crate) fn verified_inventory_hashes(
    connection: &Connection,
) -> Result<Option<HashSet<String>>, Error> {
    if container_version(connection)?.is_none() {
        return Ok(None);
    }
    let expected: String = connection.query_row(
        "SELECT inventory_sha256 FROM ticketd_backup_container",
        [],
        |r| r.get(0),
    )?;
    let mut hash = Sha256::new();
    let mut buffer = Vec::new();
    let mut hashes = HashSet::new();
    let mut query = connection
        .prepare("SELECT path, size_bytes, sha256 FROM ticketd_backup_files ORDER BY path")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let path = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
        let size: u64 = row.get(1)?;
        let digest = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
        buffer.clear();
        serde_json::to_writer(&mut buffer, &(path, size, digest))?;
        hash.update(&buffer);
        if !hashes.contains(digest) {
            hashes.insert(digest.to_owned());
        }
    }
    if format!("{:x}", hash.finalize()) != expected {
        return Ok(None);
    }
    Ok(Some(hashes))
}

fn inventory_digest(connection: &Connection) -> Result<String, Error> {
    let mut hash = Sha256::new();
    let mut buffer = Vec::new();
    let mut query = connection
        .prepare("SELECT path, size_bytes, sha256 FROM ticketd_backup_files ORDER BY path")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let path = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
        let size: u64 = row.get(1)?;
        let digest = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
        buffer.clear();
        serde_json::to_writer(&mut buffer, &(path, size, digest))?;
        hash.update(&buffer);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn write_extracted_file(
    root: &Path,
    relative: &Path,
    bytes: &[u8],
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<(), Error> {
    let target = root.join(relative);
    if let Some(parent) = target.parent()
        && created_dirs.insert(parent.to_path_buf())
    {
        fs::create_dir_all(parent)?;
    }
    let mut output = File::options().write(true).create_new(true).open(&target)?;
    output.write_all(bytes)?;
    sync_file(&output)?;
    Ok(())
}

fn damaged_file(path: &str) -> Error {
    Error::Backup(format!(
        "missing or damaged attachment bytes: {path}; choose a complete backup"
    ))
}

fn unreadable_source() -> Error {
    Error::Backup(
        "its attachment bytes could not be read to the end; the file may be cut short or corrupted"
            .into(),
    )
}

fn valid_sha256_name(expected: &str) -> bool {
    expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit())
}

fn visit_files(
    connection: &Connection,
    destination: Option<&Path>,
    meter: Option<&Meter<'_>>,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<HashMap<String, u64>, Error> {
    let shared = match container_version(connection)? {
        Some(version) if version != CONTAINER_VERSION => {
            Some((version, shared_files(connection, version)?))
        }
        _ => None,
    };
    if let Some((version, store)) = &shared {
        let preverified = matches!(
            *version,
            SHARED_CONTAINER_VERSION | LINKED_CONTAINER_VERSION
        )
        .then_some(preverified_shared)
        .flatten();
        return visit_shared_files(connection, store, destination, meter, preverified);
    }
    visit_embedded_files(connection, destination, meter)
}

fn visit_shared_files(
    connection: &Connection,
    store: &Path,
    destination: Option<&Path>,
    meter: Option<&Meter<'_>>,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<HashMap<String, u64>, Error> {
    struct SharedRow {
        path: String,
        relative: PathBuf,
        size: u64,
        expected: String,
    }
    let mut query = connection
        .prepare("SELECT path, size_bytes, sha256 FROM ticketd_backup_files ORDER BY path")?;
    let mut rows = query.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let size: u64 = row.get(1)?;
        let expected: String = row.get(2)?;
        let relative = checked_path(&path)?;
        // A point's file is named by its checksum, so a name that is not one is not read.
        if !valid_sha256_name(&expected) {
            return Err(damaged_file(&path));
        }
        entries.push(SharedRow {
            path,
            relative,
            size,
            expected,
        });
    }
    let mut verified = HashMap::with_capacity(entries.len());
    if destination.is_none() {
        let mut by_hash: HashMap<&str, Vec<&SharedRow>> = HashMap::new();
        for entry in &entries {
            by_hash.entry(&entry.expected).or_default().push(entry);
        }
        let mut actuals: HashMap<&str, (u64, String)> = HashMap::with_capacity(by_hash.len());
        let mut unique: Vec<(&str, &SharedRow)> = Vec::new();
        for (&hash, group) in &by_hash {
            let Some(&first) = group.first() else {
                continue;
            };
            if let Some(&verified_size) = preverified_shared.and_then(|map| map.get(hash))
                && verified_size == first.size
            {
                if let Some(meter) = meter {
                    meter.add(verified_size);
                }
                actuals.insert(hash, (verified_size, hash.to_owned()));
            } else {
                unique.push((hash, first));
            }
        }
        let hash_one = |expected: &str,
                        first: &SharedRow,
                        progress: &mut dyn FnMut(u64)|
         -> Result<(u64, String), Error> {
            let mut source =
                File::open(store.join(expected)).map_err(|_| damaged_file(&first.path))?;
            let mut hasher = Sha256::new();
            let mut total = 0u64;
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let read = source.read(&mut buffer).map_err(|_| unreadable_source())?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
                total += read as u64;
                progress(read as u64);
            }
            Ok((total, format!("{:x}", hasher.finalize())))
        };
        if unique.len() < PARALLEL_THRESHOLD {
            for (expected, first) in unique {
                let mut progress = |bytes| {
                    if let Some(meter) = meter {
                        meter.add(bytes);
                    }
                };
                let (actual_size, actual_hash) = hash_one(expected, first, &mut progress)?;
                if actual_size != first.size || actual_hash != expected {
                    return Err(damaged_file(&first.path));
                }
                actuals.insert(expected, (actual_size, actual_hash));
            }
        } else {
            enum CheckMsg {
                Progress(u64),
                Done(usize, Result<(u64, String), Error>),
            }
            let workers = io_workers().min(unique.len());
            let next = AtomicUsize::new(0);
            let stop = AtomicBool::new(false);
            let mut first_error = None;
            std::thread::scope(|scope| {
                let (sender, receiver) = mpsc::sync_channel::<CheckMsg>(workers * 8);
                for _ in 0..workers {
                    let unique = &unique;
                    let next = &next;
                    let stop = &stop;
                    let sender = sender.clone();
                    scope.spawn(move || {
                        while !stop.load(Ordering::Acquire) {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(&(expected, first)) = unique.get(index) else {
                                break;
                            };
                            let mut progress = |bytes| {
                                let _ = sender.send(CheckMsg::Progress(bytes));
                            };
                            let result = hash_one(expected, first, &mut progress);
                            let failed = result.is_err();
                            if failed {
                                stop.store(true, Ordering::Release);
                            }
                            if sender.send(CheckMsg::Done(index, result)).is_err() {
                                break;
                            }
                            if failed {
                                break;
                            }
                        }
                    });
                }
                drop(sender);
                for msg in receiver {
                    match msg {
                        CheckMsg::Progress(bytes) => {
                            if let Some(meter) = meter {
                                meter.add(bytes);
                            }
                        }
                        CheckMsg::Done(index, Ok((actual_size, actual_hash))) => {
                            let (expected, first) = unique[index];
                            if actual_size != first.size || actual_hash != expected {
                                stop.store(true, Ordering::Release);
                                first_error = Some(damaged_file(&first.path));
                                break;
                            }
                            actuals.insert(expected, (actual_size, actual_hash));
                        }
                        CheckMsg::Done(_, Err(error)) => {
                            stop.store(true, Ordering::Release);
                            first_error = Some(error);
                            break;
                        }
                    }
                }
            });
            if let Some(error) = first_error {
                return Err(error);
            }
        }
        for (expected, group) in by_hash {
            let Some((actual_size, actual_hash)) = actuals.get(expected) else {
                continue;
            };
            for (position, entry) in group.into_iter().enumerate() {
                if entry.size != *actual_size || actual_hash != &entry.expected {
                    return Err(damaged_file(&entry.path));
                }
                if position > 0
                    && let Some(meter) = meter
                {
                    meter.add(entry.size);
                }
                verified.insert(entry.path.clone(), entry.size);
            }
        }
        return Ok(verified);
    }

    let root = destination.unwrap_or_else(|| Path::new(""));
    let extract_one = |entry: &SharedRow,
                       created_dirs: &mut HashSet<PathBuf>,
                       progress: &mut dyn FnMut(u64)|
     -> Result<(), Error> {
        let mut source =
            File::open(store.join(&entry.expected)).map_err(|_| damaged_file(&entry.path))?;
        let source_len = source.metadata().map_err(|_| unreadable_source())?.len();
        if source_len <= INLINE_PACK_MAX {
            let mut bytes = Vec::with_capacity(usize::try_from(source_len).unwrap_or(0));
            let read = (&mut source)
                .take(source_len.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|_| unreadable_source())?;
            progress(read as u64);
            if read as u64 != entry.size || sha256_hex(&bytes) != entry.expected {
                return Err(damaged_file(&entry.path));
            }
            write_extracted_file(root, &entry.relative, &bytes, created_dirs)?;
            return Ok(());
        }
        let target = root.join(&entry.relative);
        if let Some(parent) = target.parent()
            && created_dirs.insert(parent.to_path_buf())
        {
            fs::create_dir_all(parent)?;
        }
        let mut output = File::options().write(true).create_new(true).open(&target)?;
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = source.read(&mut buffer).map_err(|_| unreadable_source())?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read])?;
            hasher.update(&buffer[..read]);
            total += read as u64;
            progress(read as u64);
        }
        sync_file(&output)?;
        if total != entry.size || format!("{:x}", hasher.finalize()) != entry.expected {
            return Err(damaged_file(&entry.path));
        }
        Ok(())
    };
    if entries.len() < PARALLEL_THRESHOLD {
        let mut created_dirs = HashSet::new();
        for entry in &entries {
            let mut progress = |bytes| {
                if let Some(meter) = meter {
                    meter.add(bytes);
                }
            };
            extract_one(entry, &mut created_dirs, &mut progress)?;
            verified.insert(entry.path.clone(), entry.size);
        }
    } else {
        enum ExtractMsg {
            Progress(u64),
            Done(Result<(), Error>),
        }
        let workers = io_workers().min(entries.len());
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let mut first_error = None;
        std::thread::scope(|scope| {
            let (sender, receiver) = mpsc::sync_channel::<ExtractMsg>(workers * 8);
            for _ in 0..workers {
                let entries = &entries;
                let next = &next;
                let stop = &stop;
                let sender = sender.clone();
                scope.spawn(move || {
                    let mut created_dirs = HashSet::new();
                    while !stop.load(Ordering::Acquire) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(entry) = entries.get(index) else {
                            break;
                        };
                        let mut progress = |bytes| {
                            let _ = sender.send(ExtractMsg::Progress(bytes));
                        };
                        let outcome = extract_one(entry, &mut created_dirs, &mut progress);
                        let failed = outcome.is_err();
                        if failed {
                            stop.store(true, Ordering::Release);
                        }
                        if sender.send(ExtractMsg::Done(outcome)).is_err() {
                            break;
                        }
                        if failed {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            for msg in receiver {
                match msg {
                    ExtractMsg::Progress(bytes) => {
                        if let Some(meter) = meter {
                            meter.add(bytes);
                        }
                    }
                    ExtractMsg::Done(Ok(())) => {}
                    ExtractMsg::Done(Err(error)) => {
                        stop.store(true, Ordering::Release);
                        first_error = Some(error);
                        break;
                    }
                }
            }
        });
        if let Some(error) = first_error {
            return Err(error);
        }
        for entry in entries {
            verified.insert(entry.path, entry.size);
        }
    }
    Ok(verified)
}

fn visit_embedded_files(
    connection: &Connection,
    destination: Option<&Path>,
    meter: Option<&Meter<'_>>,
) -> Result<HashMap<String, u64>, Error> {
    struct InlineJob {
        path: String,
        relative: PathBuf,
        size: u64,
        expected: String,
        bytes: Vec<u8>,
    }
    let mut query = connection.prepare(
        "SELECT rowid, path, size_bytes, sha256,
                CASE WHEN typeof(data) = 'blob' AND size_bytes <= ?1 AND length(data) <= ?1 THEN data ELSE NULL END
         FROM ticketd_backup_files ORDER BY path",
    )?;
    let mut rows = query.query([INLINE_PACK_MAX as i64])?;
    let mut verified = HashMap::new();
    let workers = io_workers();
    let mut buffered: Vec<InlineJob> = Vec::with_capacity(PARALLEL_THRESHOLD);
    let mut created_dirs = HashSet::new();
    let mut inline_count = 0usize;

    let process_inline =
        |job: InlineJob, dirs: &mut HashSet<PathBuf>| -> Result<(String, u64), Error> {
            if job.bytes.len() as u64 != job.size || sha256_hex(&job.bytes) != job.expected {
                return Err(damaged_file(&job.path));
            }
            if let Some(root) = destination {
                write_extracted_file(root, &job.relative, &job.bytes, dirs)?;
            }
            Ok((job.path, job.size))
        };

    let mut parallel_started = false;
    let mut first_error = None;
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| -> Result<(), Error> {
        let mut sender: Option<mpsc::SyncSender<InlineJob>> = None;
        let mut error_receiver: Option<mpsc::Receiver<Error>> = None;

        while let Some(row) = rows.next()? {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let id: i64 = row.get(0)?;
            let path: String = row.get(1)?;
            let size: u64 = row.get(2)?;
            let expected: String = row.get(3)?;
            let inline: Option<Vec<u8>> = row.get(4)?;
            let relative = checked_path(&path)?;

            if let Some(bytes) = inline {
                if let Some(meter) = meter {
                    meter.add(bytes.len() as u64);
                }
                let job = InlineJob {
                    path: path.clone(),
                    relative,
                    size,
                    expected,
                    bytes,
                };
                verified.insert(path, size);
                inline_count += 1;
                if parallel_started {
                    if let Some(tx) = &sender
                        && tx.send(job).is_err()
                    {
                        break;
                    }
                    continue;
                }
                buffered.push(job);
                if inline_count >= PARALLEL_THRESHOLD {
                    parallel_started = true;
                    let (job_tx, job_rx) = mpsc::sync_channel::<InlineJob>(workers * 4);
                    let job_rx = Arc::new(Mutex::new(job_rx));
                    let (err_tx, err_rx) = mpsc::channel::<Error>();
                    for _ in 0..workers {
                        let job_rx = Arc::clone(&job_rx);
                        let err_tx = err_tx.clone();
                        let stop = &stop;
                        scope.spawn(move || {
                            let mut local_dirs = HashSet::new();
                            while !stop.load(Ordering::Acquire) {
                                let next = {
                                    let rx = job_rx
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    rx.recv()
                                };
                                let Ok(job) = next else {
                                    break;
                                };
                                if job.bytes.len() as u64 != job.size
                                    || sha256_hex(&job.bytes) != job.expected
                                {
                                    stop.store(true, Ordering::Release);
                                    let _ = err_tx.send(damaged_file(&job.path));
                                    break;
                                }
                                if let Some(root) = destination
                                    && let Err(error) = write_extracted_file(
                                        root,
                                        &job.relative,
                                        &job.bytes,
                                        &mut local_dirs,
                                    )
                                {
                                    stop.store(true, Ordering::Release);
                                    let _ = err_tx.send(error);
                                    break;
                                }
                            }
                        });
                    }
                    drop(err_tx);
                    for pending in buffered.drain(..) {
                        if job_tx.send(pending).is_err() {
                            break;
                        }
                    }
                    sender = Some(job_tx);
                    error_receiver = Some(err_rx);
                }
            } else {
                let mut source =
                    connection.blob_open(MAIN_DB, "ticketd_backup_files", "data", id, true)?;
                let (actual_size, hash) = if let Some(root) = destination {
                    let target = root.join(relative);
                    if let Some(parent) = target.parent()
                        && created_dirs.insert(parent.to_path_buf())
                    {
                        fs::create_dir_all(parent)?;
                    }
                    let mut output = File::options().write(true).create_new(true).open(&target)?;
                    let result = transfer_metered(&mut source, &mut output, meter)?;
                    sync_file(&output)?;
                    result
                } else {
                    transfer_metered(&mut source, &mut std::io::sink(), meter)?
                };
                if size != actual_size || hash != expected {
                    stop.store(true, Ordering::Release);
                    first_error = Some(damaged_file(&path));
                    break;
                }
                verified.insert(path, size);
            }
        }
        drop(sender);
        if let Some(err_rx) = error_receiver
            && let Ok(error) = err_rx.recv()
            && first_error.is_none()
        {
            first_error = Some(error);
        }
        Ok(())
    })?;
    if let Some(error) = first_error {
        return Err(error);
    }
    for job in buffered {
        let (path, size) = process_inline(job, &mut created_dirs)?;
        verified.insert(path, size);
    }
    Ok(verified)
}

pub(crate) fn unpack_database(connection: &Connection) -> Result<(), Error> {
    let version = container_version(connection)?;
    let needs_vacuum = match version {
        Some(CONTAINER_VERSION) => true,
        Some(_) => {
            table_exists(connection, "ticketd_backup_files")?
                && connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM ticketd_backup_files WHERE length(data) > 0)",
                    [],
                    |row| row.get::<_, bool>(0),
                )?
        }
        None => false,
    };
    connection.execute_batch(
        "DROP TABLE IF EXISTS ticketd_backup_files; DROP TABLE IF EXISTS ticketd_backup_container;",
    )?;
    if needs_vacuum {
        // DROP leaves blob pages in the freelist. Only the external attachment
        // root should retain those bytes in the restored live workspace.
        connection.execute_batch("VACUUM")?;
    }
    Ok(())
}

/// Whether the attachment rows of `connection` list a file a backup keeps: a retained
/// local snapshot (a purged one is not kept), downloaded here. The same rows
/// [`validate`] requires files for.
pub(crate) fn keeps_attachment_files(connection: &Connection) -> Result<bool, Error> {
    if !table_exists(connection, "attachments")? {
        return Ok(false);
    }
    let has_purge =
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 54;
    let downloaded = if table_exists(connection, "sync_attachments")? {
        " AND id NOT IN (SELECT id FROM sync_attachments WHERE state != 'downloaded')"
    } else {
        ""
    };
    let retained = if has_purge {
        " AND purge_state='retained'"
    } else {
        ""
    };
    Ok(connection.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM attachments WHERE kind='local_snapshot'{retained}{downloaded})"
        ),
        [],
        |row| row.get(0),
    )?)
}

pub(crate) fn content(connection: &Connection) -> Result<crate::AttachmentBackupContent, Error> {
    let container_version = container_version(connection)?.and_then(|v| u32::try_from(v).ok());
    let (local_snapshots, remote_references) = if table_exists(connection, "attachments")? {
        let has_purge =
            connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? >= 54;
        connection.query_row(if has_purge {
            "SELECT COUNT(CASE WHEN kind='local_snapshot' AND purge_state='retained' THEN 1 END), COUNT(CASE WHEN kind!='local_snapshot' THEN 1 END) FROM attachments"
        } else {
            "SELECT COUNT(CASE WHEN kind='local_snapshot' THEN 1 END), COUNT(CASE WHEN kind!='local_snapshot' THEN 1 END) FROM attachments"
        }, [], |r| Ok((r.get(0)?, r.get(1)?)))?
    } else {
        (0, 0)
    };
    let (retained_files, retained_bytes) = if container_version.is_some() {
        connection.query_row("SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM ticketd_backup_files WHERE path NOT LIKE '%/.ticketd-upload.json'", [], |r| Ok((r.get(0)?, r.get(1)?)))?
    } else {
        (0, 0)
    };
    Ok(crate::AttachmentBackupContent {
        container_version,
        local_snapshots,
        retained_files,
        retained_bytes,
        remote_references,
        remote_bytes_included: false,
        remote_access_verified: false,
    })
}
