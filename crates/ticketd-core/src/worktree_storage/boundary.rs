//! Visit a checkout's own entries without descending through filesystem boundaries.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

use sha2::{Digest, Sha256};

pub(crate) enum Entry {
    Directory,
    File {
        bytes: u64,
        modified: Option<(i64, u32)>,
        contents: Option<[u8; 32]>,
    },
    Symlink,
    #[cfg(windows)]
    ReparsePoint,
    Mount,
    Special,
    Unreadable,
}

#[cfg(unix)]
mod native {
    use super::*;
    use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
    use std::{
        ffi::{CStr, OsStr},
        os::unix::ffi::OsStrExt,
    };

    fn scan(
        dir: &std::fs::File,
        relative: &Path,
        boundary: &Mount,
        include: &impl Fn(&Path) -> bool,
        hash_file: &impl Fn(&Path) -> bool,
        visit: &mut impl FnMut(&Path, Entry),
    ) -> io::Result<()> {
        for entry in Dir::read_from(dir)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    visit(relative, Entry::Unreadable);
                    break;
                }
            };
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            let path = relative.join(OsStr::from_bytes(name.to_bytes()));
            if !include(&path) {
                continue;
            }
            let mut kind = classify(dir, name, boundary).unwrap_or(Entry::Unreadable);
            if let Entry::File {
                bytes,
                ref mut contents,
                ..
            } = kind
                && hash_file(&path)
            {
                match open_regular(dir, name, boundary)
                    .and_then(|mut file| digest_contents(&mut file, bytes))
                {
                    Ok(digest) => *contents = Some(digest),
                    Err(_) => kind = Entry::Unreadable,
                }
            }
            if matches!(kind, Entry::Directory) {
                match child_directory(dir, name, boundary) {
                    Ok(Some(child)) => {
                        visit(&path, kind);
                        if scan(&child, &path, boundary, include, hash_file, visit).is_err() {
                            visit(&path, Entry::Unreadable);
                        }
                    }
                    Ok(None) => visit(&path, Entry::Mount),
                    Err(_) => visit(&path, Entry::Unreadable),
                }
            } else {
                visit(&path, kind);
            }
        }
        Ok(())
    }

    pub(super) fn is_on_parent_mount(root: &Path) -> io::Result<bool> {
        let (parent, name) = super::parent_and_name(root)?;
        let name = std::ffi::CString::new(name.as_bytes())?;
        let parent = std::fs::File::from(fs::open(parent, DIRECTORY_FLAGS, Mode::empty())?);
        Ok(child_directory(&parent, &name, &root_mount(&parent)?)?.is_some())
    }

    const FILE_FLAGS: OFlags = OFlags::RDONLY
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK)
        .union(OFlags::CLOEXEC);

    const DIRECTORY_FLAGS: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);

    pub(super) fn walk(
        root: &Path,
        include: impl Fn(&Path) -> bool,
        hash_file: impl Fn(&Path) -> bool,
        mut visit: impl FnMut(&Path, Entry),
    ) -> io::Result<()> {
        let dir = std::fs::File::from(fs::open(root, DIRECTORY_FLAGS, Mode::empty())?);
        let mount = root_mount(&dir)?;
        scan(
            &dir,
            Path::new(""),
            &mount,
            &include,
            &hash_file,
            &mut visit,
        )
    }

    #[cfg(target_os = "linux")]
    type Mount = u64;

    #[cfg(target_os = "linux")]
    fn mount_id(stat: &fs::Statx) -> io::Result<Mount> {
        if stat.stx_mask & fs::StatxFlags::MNT_ID.bits() == 0 {
            return Err(io::Error::other(
                "the filesystem mount could not be identified",
            ));
        }
        Ok(stat.stx_mnt_id)
    }

    #[cfg(target_os = "linux")]
    fn root_mount(dir: &std::fs::File) -> io::Result<Mount> {
        mount_id(&fs::statx(
            dir,
            c"",
            AtFlags::EMPTY_PATH,
            fs::StatxFlags::MNT_ID,
        )?)
    }

    #[cfg(target_os = "linux")]
    fn classify(dir: &std::fs::File, name: &CStr, mount: &Mount) -> io::Result<Entry> {
        use fs::StatxFlags as Flags;
        let wanted = Flags::MNT_ID | Flags::TYPE | Flags::SIZE | Flags::MTIME;
        let stat = fs::statx(dir, name, AtFlags::SYMLINK_NOFOLLOW, wanted)?;
        if mount_id(&stat)? != *mount {
            return Ok(Entry::Mount);
        }
        if stat.stx_mask & Flags::TYPE.bits() == 0 {
            return Ok(Entry::Unreadable);
        }
        Ok(match FileType::from_raw_mode(stat.stx_mode.into()) {
            FileType::RegularFile if stat.stx_mask & Flags::SIZE.bits() != 0 => Entry::File {
                bytes: stat.stx_size,
                contents: None,
                modified: (stat.stx_mask & Flags::MTIME.bits() != 0)
                    .then_some((stat.stx_mtime.tv_sec, stat.stx_mtime.tv_nsec)),
            },
            FileType::RegularFile => Entry::Unreadable,
            FileType::Directory => Entry::Directory,
            FileType::Symlink => Entry::Symlink,
            _ => Entry::Special,
        })
    }

    #[cfg(target_os = "linux")]
    fn open_regular(dir: &File, name: &CStr, _mount: &Mount) -> io::Result<File> {
        Ok(fs::openat2(
            dir,
            name,
            FILE_FLAGS,
            Mode::empty(),
            fs::ResolveFlags::NO_XDEV | fs::ResolveFlags::NO_SYMLINKS,
        )?
        .into())
    }

    #[cfg(target_os = "linux")]
    fn child_directory(
        dir: &std::fs::File,
        name: &CStr,
        _mount: &Mount,
    ) -> io::Result<Option<std::fs::File>> {
        // Recheck on open in case the entry was replaced after statx.
        match fs::openat2(
            dir,
            name,
            DIRECTORY_FLAGS,
            Mode::empty(),
            fs::ResolveFlags::NO_XDEV | fs::ResolveFlags::NO_SYMLINKS,
        ) {
            Ok(child) => Ok(Some(child.into())),
            Err(rustix::io::Errno::XDEV) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    #[cfg(target_os = "macos")]
    struct Mount {
        filesystem: nix::sys::statfs::Statfs,
        device: i32,
    }

    #[cfg(target_os = "macos")]
    fn root_mount(dir: &std::fs::File) -> io::Result<Mount> {
        Ok(Mount {
            filesystem: nix::sys::statfs::fstatfs(dir)?,
            device: fs::fstat(dir)?.st_dev,
        })
    }

    #[cfg(target_os = "macos")]
    fn classify(dir: &std::fs::File, name: &CStr, mount: &Mount) -> io::Result<Entry> {
        let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if stat.st_dev != mount.device {
            return Ok(Entry::Mount);
        }
        Ok(match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => Entry::File {
                bytes: u64::try_from(stat.st_size).map_err(io::Error::other)?,
                contents: None,
                modified: u32::try_from(stat.st_mtime_nsec)
                    .ok()
                    .map(|nanos| (stat.st_mtime, nanos)),
            },
            FileType::Directory => Entry::Directory,
            FileType::Symlink => Entry::Symlink,
            _ => Entry::Special,
        })
    }

    #[cfg(target_os = "macos")]
    fn open_regular(dir: &File, name: &CStr, mount: &Mount) -> io::Result<File> {
        let file = File::from(fs::openat(dir, name, FILE_FLAGS, Mode::empty())?);
        let file_mount = root_mount(&file)?;
        if file_mount.filesystem.filesystem_id() != mount.filesystem.filesystem_id() {
            return Err(io::Error::other("the file crossed a filesystem boundary"));
        }
        Ok(file)
    }

    #[cfg(target_os = "macos")]
    fn child_directory(
        dir: &std::fs::File,
        name: &CStr,
        mount: &Mount,
    ) -> io::Result<Option<std::fs::File>> {
        let child = std::fs::File::from(fs::openat(dir, name, DIRECTORY_FLAGS, Mode::empty())?);
        let child_mount = root_mount(&child)?;
        Ok(
            (child_mount.filesystem.filesystem_id() == mount.filesystem.filesystem_id())
                .then_some(child),
        )
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        fs::{self, File, Metadata},
        os::windows::fs::{MetadataExt, OpenOptionsExt},
    };

    const REPARSE_POINT: u32 = 0x400;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_SHARE_READ: u32 = 1;

    fn volume(path: &Path) -> io::Result<u64> {
        match file_id::get_high_res_file_id(path)? {
            file_id::FileId::HighRes {
                volume_serial_number,
                ..
            } => Ok(volume_serial_number),
            _ => Err(io::Error::other(
                "the filesystem volume could not be identified",
            )),
        }
    }

    pub(super) fn is_on_parent_mount(root: &Path) -> io::Result<bool> {
        let (parent, _) = super::parent_and_name(root)?;
        let _parent = open_directory(parent)?;
        let _root = open_directory(root)?;
        Ok(volume(parent)? == volume(root)?)
    }

    fn open_directory(path: &Path) -> io::Result<File> {
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_SHARE_WRITE: u32 = 2;
        // Keep a handle without FILE_SHARE_DELETE while enumerating the path,
        // so its ancestor cannot be renamed and replaced by a junction.
        let dir = File::options()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let metadata = dir.metadata()?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other("expected an ordinary directory"));
        }
        Ok(dir)
    }

    fn open_regular(path: &Path) -> io::Result<File> {
        let file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if file.metadata()?.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other("expected an ordinary file"));
        }
        Ok(file)
    }

    fn classify(metadata: &Metadata) -> Entry {
        if metadata.file_type().is_symlink() {
            Entry::Symlink
        } else if metadata.file_attributes() & REPARSE_POINT != 0 {
            Entry::ReparsePoint
        } else if metadata.is_dir() {
            Entry::Directory
        } else if metadata.is_file() {
            Entry::File {
                bytes: metadata.len(),
                contents: None,
                modified: metadata.modified().ok().and_then(|_| {
                    // FILETIME uses 100 ns ticks since 1601, including times before 1970.
                    const UNIX_EPOCH_SECONDS: i64 = 11_644_473_600;
                    let ticks = metadata.last_write_time();
                    let seconds = i64::try_from(ticks / 10_000_000).ok()? - UNIX_EPOCH_SECONDS;
                    let nanoseconds = u32::try_from((ticks % 10_000_000) * 100).ok()?;
                    Some((seconds, nanoseconds))
                }),
            }
        } else {
            Entry::Special
        }
    }

    fn scan(
        root: &Path,
        relative: &Path,
        mounted_volume: u64,
        include: &impl Fn(&Path) -> bool,
        hash_file: &impl Fn(&Path) -> bool,
        visit: &mut impl FnMut(&Path, Entry),
    ) -> io::Result<()> {
        let path = root.join(relative);
        let _dir = open_directory(&path)?;
        if volume(&path)? != mounted_volume {
            visit(relative, Entry::Mount);
            return Ok(());
        }
        for entry in fs::read_dir(&path)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    visit(relative, Entry::Unreadable);
                    continue;
                }
            };
            let child = relative.join(entry.file_name());
            if !include(&child) {
                continue;
            }
            match fs::symlink_metadata(entry.path()).as_ref().map(classify) {
                Ok(Entry::Directory) => {
                    visit(&child, Entry::Directory);
                    if scan(root, &child, mounted_volume, include, hash_file, visit).is_err() {
                        visit(&child, Entry::Unreadable);
                    }
                }
                Ok(Entry::File {
                    bytes, modified, ..
                }) if hash_file(&child) => {
                    let kind = open_regular(&entry.path())
                        .and_then(|mut file| digest_contents(&mut file, bytes))
                        .map_or(Entry::Unreadable, |digest| Entry::File {
                            bytes,
                            modified,
                            contents: Some(digest),
                        });
                    visit(&child, kind);
                }
                Ok(kind) => visit(&child, kind),
                Err(_) => visit(&child, Entry::Unreadable),
            }
        }
        Ok(())
    }

    pub(super) fn walk(
        root: &Path,
        include: impl Fn(&Path) -> bool,
        hash_file: impl Fn(&Path) -> bool,
        mut visit: impl FnMut(&Path, Entry),
    ) -> io::Result<()> {
        let _dir = open_directory(root)?;
        let mounted_volume = volume(root)?;
        scan(
            root,
            Path::new(""),
            mounted_volume,
            &include,
            &hash_file,
            &mut visit,
        )
    }
}

pub(crate) fn walk(
    root: &Path,
    include: impl Fn(&Path) -> bool,
    hash_file: impl Fn(&Path) -> bool,
    visit: impl FnMut(&Path, Entry),
) -> io::Result<()> {
    native::walk(root, include, hash_file, visit)
}

fn digest_contents(file: &mut File, length: u64) -> io::Result<[u8; 32]> {
    let before = file.metadata()?;
    if !before.is_file() || before.len() != length {
        return Err(io::Error::other("the file changed before it could be read"));
    }
    let mut digest = Sha256::new();
    let count = io::copy(&mut file.take(length.saturating_add(1)), &mut digest)?;
    let after = file.metadata()?;
    if count != length || before.modified()? != after.modified()? {
        return Err(io::Error::other("the file changed while it was being read"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (before.ctime(), before.ctime_nsec()) != (after.ctime(), after.ctime_nsec()) {
            return Err(io::Error::other("the file changed while it was being read"));
        }
    }
    Ok(digest.finalize().into())
}

fn parent_and_name(root: &Path) -> io::Result<(&Path, &std::ffi::OsStr)> {
    root.parent()
        .zip(root.file_name())
        .ok_or_else(|| io::Error::other("expected a checkout inside a parent folder"))
}

/// An owned checkout can itself become a mount after its initial registration.
pub(crate) fn is_on_parent_mount(root: &Path) -> io::Result<bool> {
    native::is_on_parent_mount(root)
}
