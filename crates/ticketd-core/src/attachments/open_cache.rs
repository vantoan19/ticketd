use std::{
    fs::{self, File, Metadata, OpenOptions},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

use fs2::FileExt;

use crate::{Error, attachments::MAX_BACKUP_FILE_BYTES};

const PREFIX: &str = "attachment-";
const NAME_BYTES: usize = 16;
const MAX_AGE: Duration = Duration::from_secs(48 * 60 * 60);
const MAX_BYTES: u64 = 4 * MAX_BACKUP_FILE_BYTES;
const MAX_COPIES: usize = 64;
static CACHE: Mutex<()> = Mutex::new(());

/// The desktop is single-instance. Serialize reservation and publication within it.
pub(super) fn prepare(
    cache: &Path,
    filename: &str,
    bytes: u64,
    write: impl FnOnce(&Path) -> Result<(), Error>,
) -> Result<PathBuf, Error> {
    let _guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    fs::create_dir_all(cache)?;
    let root = fs::symlink_metadata(cache)?;
    if !root.is_dir() || !ordinary(&root) {
        return Err(Error::Attachment(
            "The temporary Open folder is unavailable.".into(),
        ));
    }
    let (copies, used) = prune(cache, SystemTime::now())?;
    if copies >= MAX_COPIES || used.saturating_add(bytes) > MAX_BYTES {
        return Err(Error::Attachment(
            "The temporary Open folder is full. Export this file and open the exported copy."
                .into(),
        ));
    }
    let directory = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(NAME_BYTES)
        .tempdir_in(cache)?;
    write(&directory.path().join(filename))?;
    // Only old copies are pruned. The external app may open this path asynchronously.
    Ok(directory.keep().join(filename))
}

fn prune(cache: &Path, now: SystemTime) -> Result<(usize, u64), Error> {
    let mut copies = 0;
    let mut used = 0_u64;
    for directory in fs::read_dir(cache)?.flatten() {
        let name = directory.file_name();
        let owned_name = name
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX))
            .is_some_and(|name| {
                name.len() == NAME_BYTES && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
            });
        if !owned_name
            || !directory
                .metadata()
                .is_ok_and(|info| info.is_dir() && ordinary(&info))
        {
            continue;
        }
        let path = directory.path();
        let (remaining, bytes) = inspect_copy(&path, now);
        copies += usize::from(remaining);
        used = used.saturating_add(bytes);
    }
    Ok((copies, used))
}

fn inspect_copy(directory: &Path, now: SystemTime) -> (bool, u64) {
    let Ok(mut entries) = fs::read_dir(directory) else {
        return (true, MAX_BYTES);
    };
    let Some(entry) = entries.next() else {
        return (fs::remove_dir(directory).is_err(), 0);
    };
    let Ok(file) = entry else {
        return (true, MAX_BYTES);
    };
    let Ok(info) = file.metadata() else {
        return (true, MAX_BYTES);
    };
    if let Some(extra) = entries.next() {
        let bytes = std::iter::once(extra).chain(entries).try_fold(
            info.len(),
            |used, entry| -> std::io::Result<u64> {
                let info = entry?.metadata()?;
                if info.is_dir() || !ordinary(&info) {
                    return Ok(MAX_BYTES);
                }
                Ok(used.saturating_add(info.len()))
            },
        );
        return (true, bytes.unwrap_or(MAX_BYTES));
    }
    if info.is_file()
        && ordinary(&info)
        && aged(&info, now)
        && remove_unlocked(&file.path(), now).is_ok()
    {
        return (fs::remove_dir(directory).is_err(), 0);
    }
    (true, info.len())
}

fn aged(info: &Metadata, now: SystemTime) -> bool {
    let older = |timestamp| {
        now.duration_since(timestamp)
            .is_ok_and(|age| age >= MAX_AGE)
    };
    info.modified().is_ok_and(older) && info.accessed().map_or(true, older)
}

fn ordinary(info: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if info.file_attributes() & REPARSE_POINT != 0 {
            return false;
        }
    }
    !info.file_type().is_symlink()
}

fn remove_unlocked(path: &Path, now: SystemTime) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 4;
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        // Refuse if another program still has the file open, even without an advisory lock.
        options
            .share_mode(FILE_SHARE_DELETE)
            .custom_flags(OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let file: File = options.open(path)?;
    FileExt::try_lock_exclusive(&file)?;
    let info = file.metadata()?;
    if !info.is_file() || !ordinary(&info) || !aged(&info, now) {
        return Err(std::io::Error::other("expected an old cached file"));
    }
    fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prunes_only_old_unlocked_copies_and_bounds_new_allocations() {
        let cache = tempfile::tempdir().unwrap();
        let copy = || {
            prepare(cache.path(), "Review.txt", 4, |path| {
                fs::write(path, b"copy")?;
                Ok(())
            })
            .unwrap()
        };
        let old = copy();
        let locked = copy();
        let changed = copy();
        let fresh = copy();
        let past = SystemTime::now() - MAX_AGE - Duration::from_secs(60);
        for file in [&old, &locked, &changed] {
            File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(past).set_accessed(past))
                .unwrap();
        }
        fs::write(changed.with_file_name("user-notes.txt"), b"edits").unwrap();
        let in_use = File::options().write(true).open(&locked).unwrap();
        FileExt::try_lock_exclusive(&in_use).unwrap();

        let blocked = prepare(cache.path(), "Too large.txt", MAX_BYTES, |_| {
            panic!("full cache must reject before writing a copy");
        });
        assert!(blocked.is_err());
        assert!(!old.exists());
        assert!(fresh.exists());
        assert!(locked.exists());
        assert!(changed.exists());
        assert!(changed.with_file_name("user-notes.txt").exists());

        drop(in_use);
        copy();
        assert!(!locked.exists());
    }
}
