use std::{
    collections::BTreeSet,
    fs::{self, File, Metadata},
    io::{self, BufReader},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::store::package_entry;

const FILES: &str = "files.json";

#[derive(Serialize, Deserialize)]
pub(super) struct Entry {
    relative: PathBuf,
    #[cfg(unix)]
    mode: u32,
    file: Option<Stamp>,
    #[serde(default)]
    origin: Option<Stamp>,
}

#[derive(Serialize, Deserialize)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64),
    hash: [u8; 32],
}

fn hash(path: &Path) -> io::Result<[u8; 32]> {
    let mut digest = Sha256::new();
    io::copy(&mut File::open(path)?, &mut digest)?;
    Ok(digest.finalize().into())
}

fn entries(root: &Path, origin: &Path, relative: &Path, result: &mut Vec<Entry>) -> io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    let path = root.join(relative);
    let meta = path.symlink_metadata()?;
    package_entry(&meta)?;
    let mut entry = Entry {
        relative: relative.to_path_buf(),
        #[cfg(unix)]
        mode: meta.mode(),
        file: meta
            .is_file()
            .then(|| Stamp::read(&path, &meta))
            .transpose()?,
        origin: None,
    };
    if let Some(file) = &entry.file
        && let Ok(path) = super::paths::inside(origin, relative)
        && let Ok(meta) = path.symlink_metadata()
        && meta.is_file()
        && meta.len() == file.size
        && let Ok(stamp) = Stamp::read(&path, &meta)
        && stamp.hash == file.hash
    {
        entry.origin = Some(stamp);
    }
    result.push(entry);
    if meta.is_dir() {
        for child in fs::read_dir(path)? {
            entries(root, origin, &relative.join(child?.file_name()), result)?;
        }
    }
    Ok(())
}

pub(super) fn write(package: &Path, installed: &Path, origin: &Path) -> io::Result<[u8; 32]> {
    let mut stamps = Vec::new();
    entries(installed, origin, Path::new(""), &mut stamps)?;
    let path = package.join(FILES);
    let file = File::create_new(&path)?;
    serde_json::to_writer(&file, &stamps).map_err(io::Error::other)?;
    file.sync_all()?;
    hash(&path)
}

pub(super) fn read(package: &Path, expected: [u8; 32]) -> io::Result<Vec<Entry>> {
    let bytes = fs::read(package.join(FILES))?;
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    if hash != expected {
        return Err(io::Error::other("the approved file list changed"));
    }
    serde_json::from_reader(BufReader::new(bytes.as_slice())).map_err(io::Error::other)
}

pub(super) fn matches(
    package: &Path,
    installed: &Path,
    origin: Option<&Path>,
    expected: [u8; 32],
) -> io::Result<bool> {
    let entries = read(package, expected)?;
    for entry in &entries {
        if !entry.matches(installed, false)? {
            return Ok(false);
        }
    }
    let Some(origin) = origin else {
        return Ok(true);
    };
    match origin.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
        Ok(meta) => package_entry(&meta)?,
    }
    for entry in &entries {
        if !entry.matches(origin, true)? {
            return Ok(false);
        }
    }
    let approved = entries.into_iter().map(|entry| entry.relative).collect();
    count_new(origin, Path::new(""), &approved).map(|count| count == 0)
}

pub(super) fn changed_files(
    package: &Path,
    candidate: &Path,
    installed: &Path,
    expected: [u8; 32],
) -> io::Result<usize> {
    let mut approved = BTreeSet::new();
    let mut changed = 0;
    for entry in read(package, expected)? {
        if entry.file.is_some()
            && (!entry.matches(candidate, false).unwrap_or(false)
                || !entry.matches(installed, false).unwrap_or(false))
        {
            changed += 1;
        }
        approved.insert(entry.relative);
    }
    Ok(changed + count_new(candidate, Path::new(""), &approved)?)
}

fn count_new(root: &Path, relative: &Path, approved: &BTreeSet<PathBuf>) -> io::Result<usize> {
    let mut count = 0;
    for child in fs::read_dir(root.join(relative))? {
        let child = child?;
        let path = relative.join(child.file_name());
        let known = approved.contains(&path);
        if !known && super::paths::ignored_addition(&path) {
            continue;
        }
        let kind = child.file_type();
        // An already recorded nondirectory cannot add a file or contain one.
        // Its approval was checked above, so the additions walk needn't resolve it again.
        if known && kind.as_ref().is_ok_and(|kind| !kind.is_dir()) {
            continue;
        }
        let Ok(resolved) = super::paths::inside(root, &path) else {
            continue;
        };
        let kind = kind?;
        if kind.is_dir() {
            count += count_new(root, &path, approved)?;
        } else if !known && resolved.is_file() {
            count += 1;
        }
    }
    Ok(count)
}

impl Entry {
    fn matches(&self, root: &Path, origin: bool) -> io::Result<bool> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        if self
            .relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Ok(false);
        }
        let path = if origin {
            super::paths::inside(root, &self.relative)?
        } else {
            root.join(&self.relative)
        };
        let meta = path.symlink_metadata()?;
        package_entry(&meta)?;
        match &self.file {
            None => Ok(meta.is_dir() && (origin || self.current_mode(&meta))),
            Some(stamp) => {
                #[cfg(unix)]
                if self.mode != meta.mode() {
                    return Ok(false);
                }
                Ok(meta.is_file()
                    && meta.len() == stamp.size
                    && (if origin {
                        self.origin
                            .as_ref()
                            .is_some_and(|stamp| stamp.unchanged(&meta))
                    } else {
                        stamp.unchanged(&meta)
                    } || stamp.hash == hash(&path)?))
            }
        }
    }

    fn current_mode(&self, _meta: &Metadata) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            self.mode == _meta.mode()
        }
        #[cfg(not(unix))]
        true
    }
}

impl Stamp {
    fn read(path: &Path, meta: &Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            size: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
            hash: hash(path)?,
        })
    }

    fn unchanged(&self, meta: &Metadata) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if self.changed != (meta.ctime(), meta.ctime_nsec()) {
                return false;
            }
        }
        self.modified
            .is_some_and(|modified| meta.modified().is_ok_and(|current| modified == current))
    }
}
