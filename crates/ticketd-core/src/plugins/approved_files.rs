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

fn entries(
    root: &Path,
    origin: Option<&Path>,
    relative: &Path,
    result: &mut Vec<Entry>,
) -> io::Result<()> {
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
    if let Some(origin) = origin
        && let Some(file) = &entry.file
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

pub(super) fn write(
    package: &Path,
    installed: &Path,
    origin: Option<&Path>,
) -> io::Result<[u8; 32]> {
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
    count_new(origin, Path::new(""), &approved, false).map(|count| count == 0)
}

pub(super) fn changed_files(
    package: &Path,
    candidate: &Path,
    installed: &Path,
    expected: [u8; 32],
    bundle: bool,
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
        // In a bundle, a file replacing an empty directory is also a new file.
        if !bundle || entry.file.is_some() {
            approved.insert(entry.relative);
        }
    }
    Ok(changed + count_new(candidate, Path::new(""), &approved, bundle)?)
}

fn count_new(
    root: &Path,
    relative: &Path,
    approved: &BTreeSet<PathBuf>,
    bundle: bool,
) -> io::Result<usize> {
    let mut count = 0;
    for child in fs::read_dir(root.join(relative))? {
        let child = child?;
        let path = relative.join(child.file_name());
        let known = approved.contains(&path);
        if !bundle && !known && super::paths::ignored_addition(&path) {
            continue;
        }
        let kind = child.file_type();
        // An already recorded nondirectory cannot add a file or contain one.
        // Its approval was checked above, so the additions walk needn't resolve it again.
        if known && kind.as_ref().is_ok_and(|kind| !kind.is_dir()) {
            continue;
        }
        let resolved = match super::paths::inside(root, &path) {
            Ok(path) => path,
            Err(error) if bundle => return Err(error),
            Err(_) => continue,
        };
        let kind = kind?;
        if kind.is_dir() {
            count += count_new(root, &path, approved, bundle)?;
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

/// A successful full verification can be reused while the checked files and
/// the origin's directory topology have the same metadata. File edits may
/// leave the parent untouched, so individual file stamps still matter.
#[cfg(unix)]
pub(super) struct VerifiedFiles {
    expected: [u8; 32],
    origin: Option<PathBuf>,
    package: PathBuf,
    paths: Vec<(PathBuf, Option<MetadataStamp>)>,
}

#[cfg(unix)]
#[derive(PartialEq, Eq)]
struct MetadataStamp {
    device: u64,
    inode: u64,
    mode: u32,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[cfg(unix)]
impl MetadataStamp {
    fn read(path: &Path) -> io::Result<Option<Self>> {
        use std::os::unix::fs::MetadataExt;

        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        package_entry(&metadata)?;
        Ok(Some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode(),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }))
    }
}

#[cfg(unix)]
impl VerifiedFiles {
    /// Snapshot before the full check and confirm it afterward. A concurrent
    /// modification or a tree containing aliases falls back to full validation.
    pub(super) fn capture(
        package: &Path,
        installed: &Path,
        origin: Option<&Path>,
        expected: [u8; 32],
    ) -> io::Result<Self> {
        let mut paths = BTreeSet::new();
        paths.insert(package.to_owned());
        paths.insert(package.join(FILES));
        let approved: BTreeSet<_> = read(package, expected)?
            .into_iter()
            .map(|entry| entry.relative)
            .collect();
        for relative in &approved {
            if relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
            {
                return Err(io::Error::other("invalid approved file path"));
            }
            paths.insert(installed.join(relative));
        }
        let mut directory_stamps = Vec::new();
        if let Some(origin) = origin {
            let root_stamp = MetadataStamp::read(origin)?;
            if root_stamp.is_some() {
                for relative in &approved {
                    paths.insert(origin.join(relative));
                }
                let mut directories = vec![(PathBuf::new(), root_stamp)];
                while let Some((relative, stamp)) = directories.pop() {
                    let directory = origin.join(&relative);
                    // Capture before enumerating. A directory added during a
                    // scan must invalidate the snapshot even if it was empty.
                    paths.remove(&directory);
                    directory_stamps.push((directory.clone(), stamp));
                    for child in fs::read_dir(directory)? {
                        let child = child?;
                        let relative = relative.join(child.file_name());
                        if !approved.contains(&relative)
                            && super::paths::ignored_addition(&relative)
                        {
                            continue;
                        }
                        let kind = child.file_type()?;
                        if kind.is_symlink() {
                            return Err(io::Error::other("a plugin alias needs full verification"));
                        }
                        if kind.is_dir() {
                            let stamp = MetadataStamp::read(&child.path())?;
                            directories.push((relative, stamp));
                        }
                    }
                }
            } else {
                directory_stamps.push((origin.to_owned(), None));
            }
        }
        let paths = paths
            .into_iter()
            .map(|path| MetadataStamp::read(&path).map(|stamp| (path, stamp)))
            .chain(directory_stamps.into_iter().map(Ok))
            .collect::<io::Result<_>>()?;
        Ok(Self {
            expected,
            package: package.to_owned(),
            origin: origin.map(Path::to_owned),
            paths,
        })
    }

    pub(super) fn is_for(&self, package: &Path, origin: Option<&Path>, expected: [u8; 32]) -> bool {
        self.package == package && self.origin.as_deref() == origin && self.expected == expected
    }

    pub(super) fn unchanged(
        &self,
        package: &Path,
        origin: Option<&Path>,
        expected: [u8; 32],
    ) -> bool {
        self.is_for(package, origin, expected)
            && origin.is_none_or(|origin| match origin.canonicalize() {
                Ok(path) => path == origin,
                Err(error) => error.kind() == io::ErrorKind::NotFound,
            })
            && self.paths.iter().all(|(path, stamp)| {
                MetadataStamp::read(path).is_ok_and(|current| &current == stamp)
            })
    }
}
