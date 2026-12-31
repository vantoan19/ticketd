//! Managed writes publish immutable payloads. The stamp also catches in-place edits
//! when size and modification time match.

use std::{fs::File, path::Path};

#[cfg(unix)]
#[derive(PartialEq, Eq)]
pub(super) struct SnapshotStamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: std::time::SystemTime,
    changed: (i64, i64),
}

#[cfg(unix)]
impl SnapshotStamp {
    pub(super) fn pin(_path: &Path, file: &File) -> std::io::Result<Self> {
        Self::read(file)
    }

    pub(super) fn matches(&self, file: &File) -> std::io::Result<bool> {
        Ok(*self == Self::read(file)?)
    }

    fn read(file: &File) -> std::io::Result<Self> {
        use std::os::unix::fs::MetadataExt;

        let metadata = file.metadata()?;
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified: metadata.modified()?,
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

#[cfg(windows)]
pub(super) struct SnapshotStamp {
    id: fs_id::FileID,
    // Share delete access for managed rename and cleanup. Holding this handle
    // excludes writers and writable mappings on this exact file.
    _pinned: File,
}

#[cfg(windows)]
impl SnapshotStamp {
    pub(super) fn pin(path: &Path, file: &File) -> std::io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        let pinned = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(path)?;
        let id = fs_id::FileID::new(&pinned)?;
        if id.internal_file_id() == 0 || id != fs_id::FileID::new(file)? {
            return Err(std::io::Error::other(
                "Cannot establish the preview snapshot identity.",
            ));
        }
        Ok(Self {
            id,
            _pinned: pinned,
        })
    }

    pub(super) fn matches(&self, file: &File) -> std::io::Result<bool> {
        Ok(self.id == fs_id::FileID::new(file)?)
    }
}

#[cfg(not(any(unix, windows)))]
pub(super) struct SnapshotStamp;

#[cfg(not(any(unix, windows)))]
impl SnapshotStamp {
    pub(super) fn pin(_path: &Path, _file: &File) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub(super) fn matches(&self, _file: &File) -> std::io::Result<bool> {
        Ok(false)
    }
}

/// What tells that a retained file checked earlier is still the one at its path. Unlike
/// [`SnapshotStamp`] it holds no handle, so a preview of many files blocks nothing, and it
/// ignores the change time, which a restore point moves by linking a kept file.
#[derive(PartialEq, Eq)]
pub(super) struct FileStamp {
    length: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(windows)]
    identity: fs_id::FileID,
}

impl FileStamp {
    pub(super) fn read(file: &File) -> std::io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (metadata.dev(), metadata.ino())
            },
            #[cfg(windows)]
            identity: fs_id::FileID::new(file)?,
        })
    }
}
