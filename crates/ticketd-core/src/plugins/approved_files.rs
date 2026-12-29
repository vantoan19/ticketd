use std::{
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
struct Entry {
    relative: PathBuf,
    #[cfg(unix)]
    mode: u32,
    file: Option<Stamp>,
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

fn entries(root: &Path, relative: &Path, result: &mut Vec<Entry>) -> io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    let path = root.join(relative);
    let meta = path.symlink_metadata()?;
    package_entry(&meta)?;
    let entry = Entry {
        relative: relative.to_path_buf(),
        #[cfg(unix)]
        mode: meta.mode(),
        file: if meta.is_file() {
            Some(Stamp {
                size: meta.len(),
                modified: meta.modified().ok(),
                #[cfg(unix)]
                changed: (meta.ctime(), meta.ctime_nsec()),
                hash: hash(&path)?,
            })
        } else {
            None
        },
    };
    result.push(entry);
    if meta.is_dir() {
        for child in fs::read_dir(path)? {
            entries(root, &relative.join(child?.file_name()), result)?;
        }
    }
    Ok(())
}

pub(super) fn write(package: &Path, installed: &Path) -> io::Result<[u8; 32]> {
    let mut stamps = Vec::new();
    entries(installed, Path::new(""), &mut stamps)?;
    let path = package.join(FILES);
    let file = File::create_new(&path)?;
    serde_json::to_writer(&file, &stamps).map_err(io::Error::other)?;
    file.sync_all()?;
    hash(&path)
}

pub(super) fn matches(package: &Path, installed: &Path, expected: [u8; 32]) -> io::Result<bool> {
    let path = package.join(FILES);
    let bytes = fs::read(path)?;
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    if hash != expected {
        return Ok(false);
    }
    let entries: Vec<Entry> =
        serde_json::from_reader(BufReader::new(bytes.as_slice())).map_err(io::Error::other)?;
    for entry in entries {
        if !entry.matches(installed)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Entry {
    fn matches(self, installed: &Path) -> io::Result<bool> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        if self
            .relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Ok(false);
        }
        let path = installed.join(self.relative);
        let meta = path.symlink_metadata()?;
        package_entry(&meta)?;
        #[cfg(unix)]
        if meta.mode() != self.mode {
            return Ok(false);
        }
        match self.file {
            None => Ok(meta.is_dir()),
            Some(stamp) => Ok(meta.is_file()
                && meta.len() == stamp.size
                && (stamp.unchanged(&meta) || stamp.hash == hash(&path)?)),
        }
    }
}

impl Stamp {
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
