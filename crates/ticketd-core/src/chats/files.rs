//! Reads files named in a Chat through its own execution-folder boundary.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use crate::{
    Error, Workspace, attachment_previews,
    git::{Hooks, command},
    managed_worktrees::FileIdentity,
    office,
};

use super::invalid;

mod archive;
pub use archive::{ChatArchive, ZipPreviewEntry, read_zip_entry, read_zip_listing};
mod comparison;
mod heic;
pub(crate) use comparison::GitChangeFile;
pub use comparison::{ChatGitComparison, GitChanges, GitComparisonScope};
pub use heic::preview_heic;
mod log_page;
mod recording;
mod refresh;
pub use log_page::ChatLogPage;
pub use recording::ChatRecording;
pub(super) use refresh::read_line_comment_file;

/// Read the revision of a scoped file, or recheck an already authorized receipt.
pub fn chat_file_comment_revision(
    folder: &Path,
    path: &Path,
    receipt: Option<&ChatFilePreviewReceipt>,
) -> Result<Option<String>, Error> {
    refresh::read_comment_file(folder, path, receipt)
        .map(|read| read.map(|(source, _)| source.comment_revision()))
}
pub use refresh::{
    ChatFilePreviewReceipt, ChatFileRefreshError, RefreshableChatFilePreview,
    preview_local_chat_file_with_refresh,
};

pub(super) const LOCAL_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

struct ScopedPath {
    root: PathBuf,
    path: PathBuf,
}

#[derive(Debug)]
struct OpenedLocalFile {
    file: File,
    #[cfg(windows)]
    _download_pin: Option<File>,
    directories: Vec<File>,
}

fn not_regular_file() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Choose an ordinary file.")
}

impl ScopedPath {
    fn new(folder: &Path, path: &Path) -> Result<Self, Error> {
        let outside = || invalid("That file is outside the Chat's folder.");
        let root = local_path_syntax(folder)?;
        let path = local_path_syntax(path)?;
        if !root.is_absolute() {
            return Err(outside());
        }
        let candidate = root.join(path);
        let requested = candidate.strip_prefix(&root).map_err(|_| outside())?;
        if requested.as_os_str().is_empty() {
            return Err(invalid("Choose a file inside the Chat's folder."));
        }
        Ok(Self {
            root,
            path: requested.to_owned(),
        })
    }

    fn read(&self, limit: u64) -> Result<Vec<u8>, Error> {
        open_local(&self.root, &self.root.join(&self.path), false, true)?.read(limit)
    }
}

impl OpenedLocalFile {
    fn read(&self, limit: u64) -> Result<Vec<u8>, Error> {
        self.read_bounded(limit)?
            .ok_or_else(|| invalid("This file is too large to preview."))
    }

    fn read_bounded(&self, limit: u64) -> Result<Option<Vec<u8>>, Error> {
        let metadata = self.file.metadata()?;
        if !metadata.is_file() {
            return Err(not_regular_file().into());
        }
        if metadata.len() > limit {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        (&self.file).take(limit + 1).read_to_end(&mut bytes)?;
        Ok((bytes.len() as u64 <= limit).then_some(bytes))
    }
}

fn local_path_syntax(path: &Path) -> Result<PathBuf, Error> {
    let invalid_path = || invalid("Choose an ordinary local file inside the Chat's folder.");
    let raw = path.to_str().ok_or_else(invalid_path)?;
    // Older Chats may store a canonical Windows disk path. Recognize just this
    // spelling and apply the same checks as for an ordinary drive-letter path.
    #[cfg(windows)]
    let raw = match raw.strip_prefix(r"\\?\") {
        Some(verbatim) if verbatim.as_bytes().get(1..3) == Some(b":\\") => verbatim,
        Some(_) => return Err(invalid_path()),
        None => raw,
    };
    if raw.starts_with("//") || raw.starts_with('\\') || raw.contains('\0') {
        return Err(invalid_path());
    }
    let path = Path::new(raw);
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => return Err(invalid_path()),
            Component::CurDir => continue,
            #[cfg(windows)]
            Component::Prefix(prefix) => {
                use std::path::Prefix;
                let Prefix::Disk(drive) = prefix.kind() else {
                    return Err(invalid_path());
                };
                if !path.has_root() {
                    return Err(invalid_path());
                }
                normalized.push(format!("{}:", char::from(drive)));
                continue;
            }
            #[cfg(windows)]
            Component::Normal(name) => {
                let name = name.to_str().ok_or_else(invalid_path)?;
                let device = name
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .trim_end()
                    .to_ascii_uppercase();
                if name.contains([':', '*', '?', '<', '>', '|', '"'])
                    || name.chars().any(char::is_control)
                    || name.ends_with([' ', '.'])
                    || matches!(
                        device.as_str(),
                        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                    )
                    || ["COM", "LPT"].iter().any(|prefix| {
                        device.strip_prefix(prefix).is_some_and(|suffix| {
                            matches!(
                                suffix,
                                "1" | "2"
                                    | "3"
                                    | "4"
                                    | "5"
                                    | "6"
                                    | "7"
                                    | "8"
                                    | "9"
                                    | "¹"
                                    | "²"
                                    | "³"
                            )
                        })
                    })
                {
                    return Err(invalid_path());
                }
            }
            _ => {}
        }
        normalized.push(part.as_os_str());
    }
    #[cfg(windows)]
    if normalized.has_root() && !normalized.is_absolute() {
        return Err(invalid_path());
    }
    Ok(normalized)
}

#[cfg(target_os = "macos")]
fn open_local(
    _scope: &Path,
    path: &Path,
    directory: bool,
    read: bool,
) -> io::Result<OpenedLocalFile> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, fstat, open, openat, statat};
    // Darwin's O_EVTONLY obtains a descriptor without an ordinary content open.
    const EVENT_ONLY: OFlags = OFlags::from_bits_retain(0x0000_8000);
    const DATALESS: u32 = 0x4000_0000;
    const NO_FOLLOW: OFlags = OFlags::NOFOLLOW.union(OFlags::CLOEXEC);
    const DIRECTORY: OFlags = OFlags::DIRECTORY.union(EVENT_ONLY).union(NO_FOLLOW);

    // macOS gives applications temporary paths below /var. Recognize only the
    // system aliases with their exact expected link targets.
    let mut system_path = None;
    for alias in ["/etc", "/tmp", "/var"] {
        if let Ok(rest) = path.strip_prefix(alias) {
            let expected = Path::new("/private").join(alias.trim_start_matches('/'));
            let link = fs::read_link(alias)?;
            if link != expected && link != Path::new("private").join(alias.trim_start_matches('/'))
            {
                return Err(io::Error::other(
                    "The system folder no longer points to its expected location.",
                ));
            }
            system_path = Some(expected.join(rest));
            break;
        }
    }
    let actual = system_path.as_deref().unwrap_or(path);
    // mount without a target lists the kernel mount table without opening the candidate.
    let mounts = Command::new("/sbin/mount").output()?;
    if !mounts.status.success() {
        return Err(io::Error::other("Could not check which folders are local."));
    }
    let mounts = std::str::from_utf8(&mounts.stdout).map_err(io::Error::other)?;
    if mounts.is_empty() {
        return Err(io::Error::other("Could not check which folders are local."));
    }
    for line in mounts.lines() {
        let (_, mounted) = line
            .split_once(" on ")
            .ok_or_else(|| io::Error::other("Unknown mount"))?;
        let (mount, options) = mounted
            .rsplit_once(" (")
            .ok_or_else(|| io::Error::other("Unknown mount"))?;
        if options
            .trim_end_matches(')')
            .split(", ")
            .any(|flag| flag == "local")
        {
            continue;
        }
        let target = actual
            .to_str()
            .ok_or_else(|| io::Error::other("Unknown path spelling"))?;
        // APFS can resolve names case-insensitively. Refuse comparisons where
        // escaping or Unicode variants make the mount's spelling ambiguous.
        if !mount.starts_with('/')
            || mount.contains('\\')
            || !mount.is_ascii()
            || !target.is_ascii()
            || Path::new(&target.to_ascii_lowercase()).starts_with(mount.to_ascii_lowercase())
        {
            return Err(io::Error::other(
                "This location could be on another computer.",
            ));
        }
    }
    let mut directories = vec![File::from(open("/", DIRECTORY, Mode::empty())?)];
    let no_parent = || io::Error::other("missing parent folder");
    let refused = || io::Error::other("This location needs a download before it can be previewed.");
    let open_entry = |parent: &File, name: &std::ffi::OsStr, expected, flags| -> io::Result<File> {
        let checked = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if checked.st_flags & DATALESS != 0 {
            return Err(refused());
        }
        if FileType::from_raw_mode(checked.st_mode) != expected {
            return Err(not_regular_file());
        }
        let file = File::from(openat(parent, name, flags, Mode::empty())?);
        let opened = fstat(&file)?;
        if opened.st_flags & DATALESS != 0 {
            return Err(refused());
        }
        if checked.st_ino != opened.st_ino || checked.st_dev != opened.st_dev {
            return Err(io::Error::other("The file changed while opening it."));
        }
        Ok(file)
    };
    let descend = if directory {
        actual
    } else {
        actual.parent().ok_or_else(no_parent)?
    };
    for part in descend.components() {
        if let Component::Normal(name) = part {
            let parent = directories.last().ok_or_else(no_parent)?;
            directories.push(open_entry(parent, name, FileType::Directory, DIRECTORY)?);
        }
    }
    let file = if directory {
        directories.pop().ok_or_else(no_parent)?
    } else {
        let parent = directories.last().ok_or_else(no_parent)?;
        let name = actual.file_name().ok_or_else(no_parent)?;
        let access = if read {
            OFlags::RDONLY | OFlags::NONBLOCK
        } else {
            EVENT_ONLY
        };
        open_entry(parent, name, FileType::RegularFile, access | NO_FOLLOW)?
    };
    Ok(OpenedLocalFile { file, directories })
}

#[cfg(target_os = "linux")]
const MOUNT_REFUSAL: &str = "This location crosses a mount outside the Chat's local folder.";

#[cfg(target_os = "linux")]
fn local_mounts<'a>(
    table: &'a crate::managed_worktrees::linux_mounts::LinuxMounts,
    scope: &Path,
    path: &Path,
) -> io::Result<std::collections::HashMap<&'a Path, u64>> {
    let mut mounts = std::collections::HashMap::new();
    for (point, filesystem, id) in table.containing(path) {
        let local = match filesystem {
            b"overlay" => point == Path::new("/"),
            // Only traverse devtmpfs on the way to a distinct, ID-checked tmpfs.
            b"devtmpfs" => {
                point == Path::new("/dev")
                    && table
                        .containing(path)
                        .any(|(mount, kind, _)| mount == Path::new("/dev/shm") && kind == b"tmpfs")
            }
            b"ext2" | b"ext3" | b"ext4" | b"xfs" | b"btrfs" | b"f2fs" | b"zfs" | b"tmpfs"
            | b"rootfs" | b"vfat" | b"exfat" | b"ntfs3" => true,
            _ => false,
        };
        if !scope.starts_with(point) || !local || mounts.insert(point, id).is_some() {
            return Err(io::Error::other(MOUNT_REFUSAL));
        }
    }
    Ok(mounts)
}

#[cfg(target_os = "linux")]
fn open_local(
    scope: &Path,
    path: &Path,
    directory: bool,
    read: bool,
) -> io::Result<OpenedLocalFile> {
    let table = crate::managed_worktrees::linux_mounts::LinuxMounts::read()?;
    open_on_mounts(&table, scope, path, directory, read)
}

#[cfg(target_os = "linux")]
fn open_on_mounts(
    table: &crate::managed_worktrees::linux_mounts::LinuxMounts,
    scope: &Path,
    path: &Path,
    directory: bool,
    read: bool,
) -> io::Result<OpenedLocalFile> {
    use rustix::fs::{AtFlags, Mode, OFlags, ResolveFlags, StatxFlags, open, openat2, statx};

    let denied = || io::Error::other(MOUNT_REFUSAL);
    let relative = path.strip_prefix("/").map_err(io::Error::other)?;
    let mounts = local_mounts(table, scope, path)?;
    let verify_mount = |file: &File, expected: u64| -> io::Result<()> {
        let stat = statx(file, c"", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID)?;
        if stat.stx_mask & StatxFlags::MNT_ID.bits() == 0 || stat.stx_mnt_id != expected {
            return Err(denied());
        }
        Ok(())
    };
    let root_mount = *mounts.get(Path::new("/")).ok_or_else(denied)?;
    let metadata = OFlags::PATH | OFlags::CLOEXEC;
    let root = File::from(open("/", metadata | OFlags::DIRECTORY, Mode::empty())?);
    verify_mount(&root, root_mount)?;
    let mut directories = vec![root];
    let mut current_path = PathBuf::from("/");
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let name = part.as_os_str();
        current_path.push(name);
        let expected = mounts.get(current_path.as_path());
        let mut resolve = ResolveFlags::NO_SYMLINKS;
        if expected.is_none() {
            resolve |= ResolveFlags::NO_XDEV;
        }
        let flags = if directory || parts.peek().is_some() {
            metadata | OFlags::DIRECTORY
        } else {
            metadata
        };
        let parent = directories.last().ok_or_else(denied)?;
        let next = File::from(openat2(parent, name, flags, Mode::empty(), resolve)?);
        if let Some(id) = expected {
            verify_mount(&next, *id)?;
        }
        directories.push(next);
    }
    let file = directories.pop().ok_or_else(denied)?;
    let info = file.metadata()?;
    if if directory {
        !info.is_dir()
    } else {
        !info.is_file()
    } {
        return Err(not_regular_file());
    }
    let file = if read {
        use std::os::fd::AsRawFd;
        File::from(open(
            format!("/proc/self/fd/{}", file.as_raw_fd()),
            OFlags::RDONLY | OFlags::CLOEXEC,
            Mode::empty(),
        )?)
    } else {
        file
    };
    Ok(OpenedLocalFile { file, directories })
}

/// Open each canonical directory by its own handle so a concurrent replacement with
/// a symlink cannot redirect a preview after its path was checked.
#[cfg(unix)]
pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open, openat};

    const DIRECTORY: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);
    const REGULAR: OFlags = OFlags::RDONLY
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK)
        .union(OFlags::CLOEXEC);
    let mut at = open("/", DIRECTORY, Mode::empty())?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent folder"))?;
    for component in parent.components() {
        if let Component::Normal(name) = component {
            at = openat(&at, name, DIRECTORY, Mode::empty())?;
        }
    }
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("missing file name"))?;
    Ok(File::from(openat(&at, name, REGULAR, Mode::empty())?))
}

#[cfg(unix)]
pub(super) use open_regular as open_selected_file;

#[cfg(windows)]
fn open_directories(path: &Path, pin: bool) -> io::Result<Vec<File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const FILE_TRAVERSE: u32 = 0x20;
    const SHARE_READ_WRITE: u32 = 3;
    let mut directories = Vec::new();
    let mut prefix = PathBuf::new();
    for part in path.components() {
        prefix.push(part.as_os_str());
        if matches!(part, Component::RootDir | Component::Normal(_)) {
            let open = |access| {
                File::options()
                    .access_mode(access)
                    .share_mode(SHARE_READ_WRITE)
                    .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT | OPEN_NO_RECALL)
                    .open(&prefix)
            };
            let directory = open(0)?;
            let info = directory.metadata()?;
            if info.file_type().is_symlink() {
                return Err(windows_link(&prefix, directory, directories));
            }
            if !info.is_dir() || info.file_attributes() & UNSAFE_FILE_ATTRIBUTES != 0 {
                return Err(io::Error::other("expected an ordinary directory"));
            }
            let directory = if pin {
                // Traversal enforces deny-delete sharing without requiring
                // permission to list every ancestor of the Chat folder.
                let pinned = open(FILE_TRAVERSE)?;
                let info = pinned.metadata()?;
                if !info.is_dir()
                    || info.file_attributes() & UNSAFE_FILE_ATTRIBUTES != 0
                    || !same_file(&directory, &pinned)?
                {
                    return Err(io::Error::other("The folder changed while opening it."));
                }
                pinned
            } else {
                directory
            };
            directories.push(directory);
        }
    }
    Ok(directories)
}

#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[cfg(windows)]
const OPEN_NO_RECALL: u32 = 0x0010_0000;

#[cfg(windows)]
const BACKUP_SEMANTICS: u32 = 0x0200_0000;

#[cfg(windows)]
const UNSAFE_FILE_ATTRIBUTES: u32 = 0x400 | 0x1000 | 0x4_0000 | 0x40_0000;

#[cfg(windows)]
#[derive(Debug, thiserror::Error)]
#[error("This file path crosses a link.")]
struct WindowsLink {
    path: PathBuf,
    file: File,
    _directories: Vec<File>,
}

#[cfg(windows)]
fn windows_link(path: &Path, file: File, directories: Vec<File>) -> io::Error {
    io::Error::other(WindowsLink {
        path: path.to_owned(),
        file,
        _directories: directories,
    })
}

#[cfg(windows)]
impl WindowsLink {
    fn target(&self) -> io::Result<PathBuf> {
        use std::os::windows::fs::OpenOptionsExt;

        let target = fs::read_link(&self.path)?;
        let current = File::options()
            .access_mode(0)
            .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT | OPEN_NO_RECALL)
            .open(&self.path)?;
        if !same_file(&self.file, &current)? || !current.metadata()?.file_type().is_symlink() {
            return Err(io::Error::other("The link changed while opening it."));
        }
        Ok(target)
    }
}

#[cfg(windows)]
fn open_local(
    _scope: &Path,
    path: &Path,
    directory: bool,
    read: bool,
) -> io::Result<OpenedLocalFile> {
    use std::path::Prefix;

    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(io::Error::other("This location has no local drive."));
    };
    let Prefix::Disk(drive) = prefix.kind() else {
        return Err(io::Error::other("This location has no local drive."));
    };
    let local = mounted_windows_path(path, drive)?;
    open_windows(&local, directory, read, None)?.ok_or_else(|| {
        io::Error::other("This location needs a download before it can be previewed.")
    })
}

#[cfg(windows)]
fn open_windows(
    path: &Path,
    directory: bool,
    read: bool,
    consent: Option<&mut dyn FnMut(ClickedChatFileConsent<'_>) -> bool>,
) -> io::Result<Option<OpenedLocalFile>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    if directory {
        let mut directories = open_directories(path, true)?;
        let file = directories
            .pop()
            .ok_or_else(|| io::Error::other("Choose a folder within the drive."))?;
        return Ok(Some(OpenedLocalFile {
            file,
            directories,
            _download_pin: None,
        }));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent folder"))?;
    let directories = open_directories(parent, true)?;
    let file = File::options()
        .access_mode(0)
        .share_mode(3)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT | OPEN_NO_RECALL)
        .open(path)?;
    let info = file.metadata()?;
    if info.file_type().is_symlink() {
        return Err(windows_link(path, file, directories));
    }
    if !info.is_file() {
        return Err(not_regular_file());
    }
    let attrs = info.file_attributes() & UNSAFE_FILE_ATTRIBUTES;
    // Rust's safe metadata exposes the symlink bit, not the general reparse
    // tag. An offline attribute cannot identify a reparse provider.
    if attrs & 0x400 != 0 {
        return Err(io::Error::other(
            "This file provider cannot be previewed safely.",
        ));
    }
    let download = attrs != 0;
    let pinned_download = if download {
        let Some(consent) = consent else {
            return Ok(None);
        };
        const FILE_EXECUTE: u32 = 0x20;
        let pinned = File::options()
            .access_mode(FILE_EXECUTE)
            .share_mode(1)
            .custom_flags(OPEN_REPARSE_POINT | OPEN_NO_RECALL)
            .open(path)?;
        let pinned_info = pinned.metadata()?;
        if !same_file(&file, &pinned)?
            || pinned_info.file_type().is_symlink()
            || pinned_info.file_attributes() & UNSAFE_FILE_ATTRIBUTES != attrs
        {
            return Err(io::Error::other("The file changed while opening it."));
        }
        if pinned_info.len() > LOCAL_IMAGE_BYTES {
            return Err(io::Error::other("This file is too large to preview."));
        }
        if !consent(ClickedChatFileConsent::Download(path)) {
            return Ok(None);
        }
        Some(pinned)
    } else {
        None
    };
    let file = if read {
        let flags = if download {
            OPEN_REPARSE_POINT
        } else {
            OPEN_REPARSE_POINT | OPEN_NO_RECALL
        };
        let readable = File::options()
            .read(true)
            .share_mode(3)
            .custom_flags(flags)
            .open(path)?;
        let opened = readable.metadata()?;
        if !same_file(&file, &readable)?
            || !opened.is_file()
            || opened.file_type().is_symlink()
            || (!download && opened.file_attributes() & UNSAFE_FILE_ATTRIBUTES != 0)
        {
            return Err(io::Error::other("The file changed while opening it."));
        }
        readable
    } else {
        file
    };
    // The placeholder pins the download but is not a parent directory.
    Ok(Some(OpenedLocalFile {
        file,
        directories,
        _download_pin: pinned_download,
    }))
}

#[cfg(windows)]
pub(super) fn open_selected_file(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const REPARSE: u32 = 0x400;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent folder"))?;
    let _directories = open_directories(parent, false)?;
    let file = File::options()
        .read(true)
        // Permit renaming the selected file while the drop holds its original handle.
        .share_mode(7)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_attributes() & REPARSE != 0 {
        return Err(io::Error::other("expected an ordinary file"));
    }
    Ok(file)
}

/// One comparison shares mount discovery, never the permission to open a file.
struct LocalFileBatch {
    root: PathBuf,
    #[cfg(windows)]
    mounted: PathBuf,
    #[cfg(target_os = "linux")]
    mounts: crate::managed_worktrees::linux_mounts::LinuxMounts,
}

impl LocalFileBatch {
    fn new(root: &Path) -> Result<Self, Error> {
        let root = local_path_syntax(root)?;
        #[cfg(windows)]
        let mounted = {
            let Some(Component::Prefix(prefix)) = root.components().next() else {
                return Err(invalid("Choose a local folder."));
            };
            let std::path::Prefix::Disk(drive) = prefix.kind() else {
                return Err(invalid("Choose a local folder."));
            };
            mounted_windows_path(&root, drive)?
        };
        Ok(Self {
            root,
            #[cfg(windows)]
            mounted,
            #[cfg(target_os = "linux")]
            mounts: crate::managed_worktrees::linux_mounts::LinuxMounts::read()?,
        })
    }

    fn open(&self, path: &Path, read: bool) -> Result<OpenedLocalFile, Error> {
        let file = ScopedPath::new(&self.root, path)?;
        #[cfg(windows)]
        let opened = open_windows(&self.mounted.join(file.path), false, read, None)?
            .ok_or_else(|| invalid("This file needs a download."))?;
        #[cfg(target_os = "linux")]
        let opened = open_on_mounts(
            &self.mounts,
            &self.root,
            &self.root.join(file.path),
            false,
            read,
        )?;
        #[cfg(target_os = "macos")]
        let opened = open_local(&self.root, &self.root.join(file.path), false, read)?;
        Ok(opened)
    }

    fn metadata(&self, path: &Path) -> Result<std::fs::Metadata, Error> {
        Ok(self.open(path, false)?.file.metadata()?)
    }

    fn read(&self, path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
        self.open(path, true)?.read(limit)
    }
}

/// The bytes of an ordinary file inside a Chat's folder.
pub(super) fn read_in_folder(folder: &Path, path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    ScopedPath::new(folder, path)?.read(limit)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatLocalFilePreview {
    Recording {
        media_type: &'static str,
        total_bytes: u64,
    },
    Text {
        text: String,
    },
    Log {
        #[serde(flatten)]
        page: ChatLogPage,
    },
    Image {
        src: String,
    },
    Svg {
        text: String,
    },
    Html {
        text: String,
    },
    Csv {
        text: String,
    },
    Pdf {
        data_base64: String,
    },
    Spreadsheet {
        content: office::SpreadsheetContent,
    },
    Presentation {
        content: office::PresentationContent,
    },
    Word {
        page: office::WordPage,
    },
    Archive {
        entries: Vec<ZipPreviewEntry>,
    },
    Unreadable {
        reason: String,
    },
    Unsupported,
}

fn local_image(bytes: &[u8]) -> Option<String> {
    let media = attachment_previews::classify(&bytes[..bytes.len().min(16)])
        .filter(|media| media.starts_with("image/"))?;
    Some(format!("data:{media};base64,{}", STANDARD.encode(bytes)))
}

/// A scoped file whose identity remains bound until the desktop hands it off.
#[derive(Debug)]
pub struct CheckedChatFile {
    root: PathBuf,
    path: PathBuf,
    opened: OpenedLocalFile,
}

impl CheckedChatFile {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_executable(&self) -> io::Result<bool> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            Ok(self.opened.file.metadata()?.permissions().mode() & 0o111 != 0)
        }
        #[cfg(windows)]
        Ok(false)
    }

    /// The system opener uses a path, so verify it still names the held file
    /// immediately before dispatch. Keep this value alive through the dispatch.
    pub fn revalidate(&self) -> Result<(), Error> {
        #[cfg(windows)]
        let current = if matches!(self.path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::UNC(..)))
        {
            // Only a picked file with fresh network consent can hold a share handle.
            open_windows(&self.path, false, false, None)?.ok_or_else(not_regular_file)?
        } else {
            open_local(&self.root, &self.path, false, false)?
        };
        #[cfg(not(windows))]
        let current = open_local(&self.root, &self.path, false, false)?;
        let changed = || invalid("The file changed while opening it.");
        if !same_file(&self.opened.file, &current.file)?
            || self.opened.directories.len() != current.directories.len()
        {
            return Err(changed());
        }
        for (first, second) in self.opened.directories.iter().zip(&current.directories) {
            if !same_file(first, second)? {
                return Err(changed());
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn same_file(first: &File, second: &File) -> io::Result<bool> {
    fs_id::compare_ids(first, second)
}

#[cfg(unix)]
fn same_file(first: &File, second: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let first = first.metadata()?;
    let second = second.metadata()?;
    Ok(first.dev() == second.dev() && first.ino() == second.ino())
}

pub fn checked_chat_file(folder: &Path, path: &Path) -> Result<CheckedChatFile, Error> {
    let scoped = ScopedPath::new(folder, path)?;
    let path = scoped.root.join(scoped.path);
    // Windows requires a data access right to keep the path pinned through the
    // external opener. open_local checks metadata and identity before returning it.
    let opened = open_local(&scoped.root, &path, false, cfg!(windows))?;
    Ok(CheckedChatFile {
        root: scoped.root,
        path,
        opened,
    })
}

impl Workspace {
    /// A passive image by header, bounded independently of the workspace upload limit.
    pub fn chat_read_local_image(&self, chat_id: &str, path: &Path) -> Result<String, Error> {
        let chat = self.chat(chat_id)?;
        let scoped = ScopedPath::new(Path::new(&chat.execution_folder), path)?;
        let bytes = scoped.read(LOCAL_IMAGE_BYTES)?;
        local_image(&bytes).ok_or_else(|| invalid("This file is not a supported image."))
    }

    /// Recheck the same scoped image representation used for the comment preview.
    pub fn chat_local_image_has_digest(
        &self,
        chat_id: &str,
        path: &Path,
        digest: &str,
    ) -> Result<bool, Error> {
        use sha2::{Digest, Sha256};

        let url = self.chat_read_local_image(chat_id, path)?;
        Ok(format!("{:x}", Sha256::digest(url.as_bytes())) == digest)
    }

    pub fn chat_has_local_file(&self, chat_id: &str, path: &Path) -> Result<bool, Error> {
        Ok(self.chat_local_file_presence(chat_id, path)? == Some(true))
    }

    /// An inconclusive passive check permits a separate deliberate Open action.
    pub fn chat_local_file_presence(
        &self,
        chat_id: &str,
        path: &Path,
    ) -> Result<Option<bool>, Error> {
        let chat = self.chat(chat_id)?;
        let Ok(scoped) = ScopedPath::new(Path::new(&chat.execution_folder), path) else {
            return Ok(None);
        };
        Ok(
            match open_local(&scoped.root, &scoped.root.join(&scoped.path), false, false) {
                Ok(_) => Some(true),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Some(false),
                Err(_) => None,
            },
        )
    }

    pub fn chat_preview_local_file(
        &self,
        chat_id: &str,
        path: &Path,
    ) -> Result<ChatLocalFilePreview, Error> {
        let chat = self.chat(chat_id)?;
        let scoped = ScopedPath::new(Path::new(&chat.execution_folder), path)?;
        let file = open_local(&scoped.root, &scoped.root.join(&scoped.path), false, true)?;
        preview_local_file(path, &file)
    }
}

fn preview_local_file(path: &Path, file: &OpenedLocalFile) -> Result<ChatLocalFilePreview, Error> {
    if local_preview_extension(path) == "zip" {
        return Ok(
            match attachment_previews::zip_bundle::ZipBundle::inspect_working(
                std::io::BufReader::new(&file.file),
                file.file.metadata()?.len(),
            ) {
                Ok(directory) => ChatLocalFilePreview::Archive {
                    entries: archive::listing(&directory),
                },
                Err(failure) => local_unreadable(&failure.message),
            },
        );
    }
    if ChatRecording::recognizes(path) {
        return Ok(ChatRecording::probe(file)?.map_or_else(
            || local_unreadable("This recording format could not be recognized."),
            |recording| recording.preview(),
        ));
    }
    if let Some(page) = log_page::preview(path, file)? {
        return Ok(ChatLocalFilePreview::Log { page });
    }
    Ok(match file.read_bounded(local_preview_limit(path))? {
        Some(bytes) => preview_local_bytes(path, bytes),
        None => local_unreadable("This file is too large to preview."),
    })
}

fn local_preview_extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub(crate) fn local_preview_limit(path: &Path) -> u64 {
    match local_preview_extension(path).as_str() {
        "pdf" => attachment_previews::PDF_PREVIEW_BYTES,
        "html" | "htm" => attachment_previews::HTML_STILL_BYTES,
        "csv" | "tsv" => DIFF_FILE_BYTES,
        "xlsx" | "xlsm" | "pptx" | "pptm" | "docx" => office::FILE_BYTES,
        "zip" => attachment_previews::MAX_PREVIEW_BYTES,
        _ => LOCAL_IMAGE_BYTES,
    }
}

fn local_unreadable(reason: &str) -> ChatLocalFilePreview {
    ChatLocalFilePreview::Unreadable {
        reason: reason.into(),
    }
}

pub(crate) fn preview_local_bytes(path: &Path, bytes: Vec<u8>) -> ChatLocalFilePreview {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let extension = local_preview_extension(path);
    let extension = extension.as_str();
    use ChatLocalFilePreview as Preview;

    match extension {
        "docx" => {
            return match office::read_word(bytes) {
                Ok(page) => Preview::Word { page },
                Err(reason) => local_unreadable(reason),
            };
        }
        "doc" => return local_unreadable("This is a legacy Word document. ticketd reads DOCX."),
        "heic" | "heif" => return preview_heic(&bytes),
        "xlsx" | "xlsm" => {
            return Preview::Spreadsheet {
                content: office::read_spreadsheet(name, bytes),
            };
        }
        "pptx" | "pptm" => {
            return Preview::Presentation {
                content: office::read_presentation(name, bytes),
            };
        }
        _ => {}
    }
    if extension == "pdf" {
        return if attachment_previews::has_pdf_marker(&bytes) {
            Preview::Pdf {
                data_base64: STANDARD.encode(bytes),
            }
        } else {
            local_unreadable("This PDF may be damaged or password-protected.")
        };
    }
    if matches!(extension, "html" | "htm" | "csv" | "tsv") {
        return match String::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => match extension {
                "html" | "htm" => Preview::Html { text },
                _ => Preview::Csv { text },
            },
            _ => local_unreadable("This file needs to be saved as UTF-8 to preview it."),
        };
    }
    if let Some(src) = local_image(&bytes) {
        return Preview::Image { src };
    }
    if extension == "svg"
        && let Ok(text) = std::str::from_utf8(&bytes)
        && super::attachments::is_svg(text)
    {
        return Preview::Svg {
            text: text.to_owned(),
        };
    }
    if bytes.len() as u64 > DIFF_FILE_BYTES {
        return local_unreadable("This text file is too large to preview.");
    }
    if !bytes.contains(&0)
        && let Ok(text) = String::from_utf8(bytes)
    {
        return Preview::Text { text };
    }
    Preview::Unsupported
}

/// Consent applies only to this invocation and cannot be serialized or reused.
#[derive(Debug, Clone, Copy)]
pub enum ClickedChatFileConsent<'a> {
    Network(&'a Path),
    Download(&'a Path),
}

/// One deliberate desktop activation, with consent requested before protected I/O.
pub fn preview_clicked_chat_file(
    folder: &Path,
    path: &Path,
    consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
) -> Result<Option<ChatLocalFilePreview>, Error> {
    Ok(
        preview_clicked_chat_file_with_refresh(folder, path, consent)?
            .map(|(preview, _, _, _)| preview),
    )
}

pub fn preview_clicked_chat_file_with_refresh(
    folder: &Path,
    path: &Path,
    consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
) -> Result<Option<RefreshableChatFilePreview>, Error> {
    with_clicked_file(
        folder,
        path,
        consent,
        |parent, path, file, direct, prompted| {
            refresh::preview_with_refresh(parent, path, file, direct && !prompted)
        },
    )
}

pub struct PickedLocalFilePreview {
    pub preview: RefreshableChatFilePreview,
    pub original: Option<ChatFilePreviewReceipt>,
}

/// Bind external opening to the same local file and directories checked for the picker preview.
pub fn preview_picked_file(
    path: &Path,
    consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
) -> Result<Option<PickedLocalFilePreview>, Error> {
    with_clicked_file(
        Path::new(""),
        path,
        consent,
        |parent, path, file, direct, prompted| {
            let original = direct
                .then(|| ChatFilePreviewReceipt::capture(parent, path, &file).ok())
                .flatten();
            let preview = refresh::preview_with_refresh(parent, path, file, direct && !prompted)?;
            Ok(PickedLocalFilePreview { preview, original })
        },
    )
}

fn with_clicked_file<T>(
    folder: &Path,
    path: &Path,
    mut consent: impl FnMut(ClickedChatFileConsent<'_>) -> bool,
    read: impl FnOnce(&Path, &Path, OpenedLocalFile, bool, bool) -> Result<T, Error>,
) -> Result<Option<T>, Error> {
    let mut path = path;
    let mut base = if path.is_absolute() {
        PathBuf::new()
    } else {
        clicked_path_syntax(folder)?
    };
    while let Ok(rest) = path.strip_prefix("..") {
        if !base.pop() {
            return Err(not_regular_file().into());
        }
        path = rest;
    }
    let path = base.join(clicked_path_syntax(path).map_err(|_| not_regular_file())?);
    let parent = path
        .parent()
        .filter(|_| path.is_absolute())
        .ok_or_else(not_regular_file)?;
    let mut needed_consent = false;
    let opened = open_clicked(parent, &path, &mut |request| {
        needed_consent = true;
        consent(request)
    })?;
    opened
        .map(|(file, direct)| read(parent, &path, file, direct, needed_consent))
        .transpose()
}

#[cfg(not(windows))]
fn clicked_path_syntax(path: &Path) -> Result<PathBuf, Error> {
    local_path_syntax(path)
}

#[cfg(not(windows))]
fn open_clicked(
    parent: &Path,
    path: &Path,
    _consent: &mut dyn FnMut(ClickedChatFileConsent<'_>) -> bool,
) -> io::Result<Option<(OpenedLocalFile, bool)>> {
    open_local(parent, path, false, true).map(|opened| Some((opened, true)))
}

#[cfg(windows)]
fn clicked_path_syntax(path: &Path) -> Result<PathBuf, Error> {
    use std::path::Prefix;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return local_path_syntax(path);
    };
    let Prefix::UNC(server, share) = prefix.kind() else {
        return local_path_syntax(path);
    };
    let bad = || invalid("Choose an ordinary file on a named network share.");
    let server = server.to_str().ok_or_else(bad)?;
    let share = share.to_str().ok_or_else(bad)?;
    let valid_name = |name: &str| {
        !name.is_empty()
            && !name.starts_with('.')
            && !name.ends_with('.')
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_$".contains(&c))
    };
    if !valid_name(server)
        || !valid_name(share)
        || ["pipe", "mailslot", "ipc$"]
            .iter()
            .any(|name| share.eq_ignore_ascii_case(name))
    {
        return Err(bad());
    }
    let mut components = path.components();
    components.next();
    components.next();
    let tail = local_path_syntax(components.as_path())?;
    if tail.as_os_str().is_empty() || tail.is_absolute() {
        return Err(bad());
    }
    Ok(PathBuf::from(format!(r"\\{server}\{share}\")).join(tail))
}

#[cfg(windows)]
fn open_approved_network<T>(
    path: &Path,
    consent: &mut dyn FnMut(ClickedChatFileConsent<'_>) -> bool,
    open: impl FnOnce(&mut dyn FnMut(ClickedChatFileConsent<'_>) -> bool) -> io::Result<Option<T>>,
) -> io::Result<Option<T>> {
    if !consent(ClickedChatFileConsent::Network(path)) {
        return Ok(None);
    }
    open(consent)
}

#[cfg(windows)]
fn mounted_windows_path(path: &Path, drive: u8) -> io::Result<PathBuf> {
    use std::os::windows::process::CommandExt;

    let unavailable = || {
        io::Error::other(
            "This drive's location could not be verified. Use the file's direct network path.",
        )
    };
    let system = winsafe::GetSystemDirectory().map_err(io::Error::other)?;
    // With no arguments mountvol lists the local Mount Manager's volume paths.
    // It never receives the drive from the Chat or resolves a mapped drive.
    let list = Command::new(Path::new(&system).join("mountvol.exe"))
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .output()?;
    if !list.status.success() {
        return Err(unavailable());
    }
    path_on_listed_volume(path, drive, &String::from_utf8_lossy(&list.stdout))
        .ok_or_else(unavailable)
}

#[cfg(windows)]
fn path_on_listed_volume(path: &Path, drive: u8, mounts: &str) -> Option<PathBuf> {
    let root = format!("{}:\\", char::from(drive));
    let mut volume = None;
    for line in mounts.lines().map(str::trim) {
        if let Some(guid) = line
            .strip_prefix(r"\\?\Volume{")
            .and_then(|line| line.strip_suffix(r"}\"))
        {
            volume = uuid::Uuid::parse_str(guid).ok();
        } else if line.eq_ignore_ascii_case(&root) {
            let volume = volume?;
            let relative = path.strip_prefix(&root).ok()?;
            return Some(PathBuf::from(format!(r"\\?\Volume{{{volume}}}\")).join(relative));
        }
    }
    None
}

#[cfg(windows)]
fn open_clicked(
    _parent: &Path,
    path: &Path,
    consent: &mut dyn FnMut(ClickedChatFileConsent<'_>) -> bool,
) -> io::Result<Option<(OpenedLocalFile, bool)>> {
    use std::path::Prefix;

    let mut path = path.to_owned();
    let mut links = Vec::<(WindowsLink, PathBuf)>::new();
    for _ in 0..8 {
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(io::Error::other("This location has no local drive."));
        };
        let mut confirm = |request: ClickedChatFileConsent<'_>| {
            let request = match request {
                ClickedChatFileConsent::Download(_) => ClickedChatFileConsent::Download(&path),
                other => other,
            };
            consent(request)
                && links
                    .iter()
                    .all(|(link, target)| link.target().is_ok_and(|actual| actual == *target))
        };
        let (result, opened_path) = match prefix.kind() {
            Prefix::UNC(..) => (
                open_approved_network(&path, &mut confirm, |consent| {
                    open_windows(&path, false, true, Some(consent))
                }),
                path.clone(),
            ),
            Prefix::Disk(drive) => {
                let opened_path = mounted_windows_path(&path, drive)?;
                (
                    open_windows(&opened_path, false, true, Some(&mut confirm)),
                    opened_path,
                )
            }
            _ => return Err(io::Error::other("Choose an ordinary file.")),
        };
        let link = match result {
            Ok(result) => return Ok(result.map(|opened| (opened, links.is_empty()))),
            Err(error) => error.downcast::<WindowsLink>()?,
        };
        let target = link.target()?;
        let suffix = opened_path
            .strip_prefix(&link.path)
            .map_err(io::Error::other)?;
        let parent = path
            .ancestors()
            .nth(suffix.components().count())
            .and_then(Path::parent)
            .ok_or_else(|| io::Error::other("The link has no parent folder."))?;
        let actual = if let Some(path) = target
            .to_str()
            .and_then(|path| path.strip_prefix(r"\\?\UNC\"))
        {
            PathBuf::from(format!(r"\\{path}"))
        } else {
            parent.join(&target)
        };
        path = clicked_path_syntax(&actual.join(suffix)).map_err(io::Error::other)?;
        links.push((link, target));
    }
    Err(io::Error::other("This file path crosses too many links."))
}

const DIFF_FILE_BYTES: u64 = 1024 * 1024;
const DIFF_PATCH_BYTES: usize = 4 * 1024 * 1024;
const DIFF_RECORDS: usize = 20_000;

/// A Step's native evidence, projected by the harness adapter into a file patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatFilePatch {
    pub path: String,
    pub change: ChatPatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatPatch {
    Unified(String),
    /// A compacted record can retain the move after dropping the edit text.
    Renamed {
        to: String,
        diff: Option<String>,
    },
    Snapshot {
        before: String,
        after: String,
    },
    Added(String),
    Deleted(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatFileDiff {
    pub path: String,
    pub binary: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub baseline_missing: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<ChatFileDiffKind>,
    pub hunks: Vec<ChatDiffHunk>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatFileDiffKind {
    Added,
    Deleted,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatDiffHunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub lines: Vec<ChatDiffLine>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatDiffLine {
    pub kind: ChatDiffLineKind,
    pub text: String,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_newline: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDiffLineKind {
    Context,
    Add,
    Remove,
}

impl Workspace {
    /// A bounded unified diff for one file. A matching Step patch takes priority
    /// when one is recorded; otherwise compare the current file to HEAD.
    pub fn chat_file_diff(
        &self,
        chat_id: &str,
        path: &Path,
        patches: &[ChatFilePatch],
    ) -> Result<ChatFileDiff, Error> {
        let chat = self.chat(chat_id)?;
        let folder = Path::new(&chat.execution_folder);
        let scoped = ScopedPath::new(folder, path)?;
        let name = scoped
            .path
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| invalid("The file path is not valid Unicode."))?
            .join("/");
        let mut matching = patches.iter().filter(|patch| {
            ScopedPath::new(folder, Path::new(&patch.path))
                .is_ok_and(|other| other.path == scoped.path)
        });
        // Several different patches for the same file are not a single report diff.
        if let Some(patch) = matching.next()
            && matching.all(|other| other.change == patch.change)
        {
            match &patch.change {
                ChatPatch::Renamed { diff: None, .. } => {
                    return Ok(ChatFileDiff {
                        path: name,
                        binary: false,
                        revision: None,
                        baseline_missing: true,
                        change: None,
                        hunks: Vec::new(),
                    });
                }
                ChatPatch::Unified(patch)
                | ChatPatch::Renamed {
                    diff: Some(patch), ..
                } => {
                    let diff = read_patch(&name, patch)?;
                    if diff.binary || !diff.hunks.is_empty() {
                        return Ok(diff);
                    }
                }
                ChatPatch::Snapshot { before, after } => {
                    return diff_bytes(&name, Some(before.as_bytes()), Some(after.as_bytes()));
                }
                ChatPatch::Added(after) => {
                    return diff_bytes(&name, None, Some(after.as_bytes()));
                }
                ChatPatch::Deleted(before) => {
                    return diff_bytes(&name, Some(before.as_bytes()), None);
                }
            }
        }
        let _root = open_local(&scoped.root, &scoped.root, true, false)?;
        let folder = DiffFolder::bind(&scoped.root)?;
        let current = match scoped.read(DIFF_FILE_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(Error::Directory(error)) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        folder.verify(&scoped.root)?;
        let before = head_file(&scoped.root, &name);
        folder.verify(&scoped.root)?;
        let before = match before? {
            HeadFile::Tracked(before) => Some(before),
            HeadFile::Untracked => None,
            HeadFile::NoWorktree => {
                return Ok(ChatFileDiff {
                    path: name,
                    binary: false,
                    revision: None,
                    baseline_missing: true,
                    change: None,
                    hunks: Vec::new(),
                });
            }
        };
        if current.is_none() && before.is_none() {
            return Err(invalid("This file is no longer in the Chat's folder."));
        }
        diff_bytes(&name, before.as_deref(), current.as_deref())
    }
}

/// Bind a filesystem read and Git lookup to one canonical Chat folder.
struct DiffFolder {
    identity: FileIdentity,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    _directories: Vec<File>,
}

impl DiffFolder {
    fn bind(root: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        let directories = open_directories(root, true)?;
        Ok(Self {
            identity: FileIdentity::read(root)?,
            #[cfg(unix)]
            changed: directory_change_time(root)?,
            #[cfg(windows)]
            _directories: directories,
        })
    }

    fn verify(&self, root: &Path) -> Result<(), Error> {
        let changed = || invalid("The Chat's folder changed while reading this diff. Try again.");
        if !self.identity.matches(root) {
            return Err(changed());
        }
        // A directory moved away and back can retain its identity. On Windows
        // the held handles prevent renames; on Unix they change the directory's ctime.
        #[cfg(unix)]
        if directory_change_time(root).ok() != Some(self.changed) {
            return Err(changed());
        }
        Ok(())
    }
}

#[cfg(unix)]
fn directory_change_time(path: &Path) -> io::Result<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.ctime(), metadata.ctime_nsec()))
}

fn read_git(root: &Path) -> io::Result<Command> {
    let mut git = command(root, Hooks::On)?;
    git.env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("LC_ALL", "C");
    Ok(git)
}

fn git_failure(action: &str, output: &Output) -> Error {
    let reason = String::from_utf8_lossy(&output.stderr);
    let reason = reason.trim();
    if reason.is_empty() {
        invalid(format!("Git could not {action} ({}).", output.status))
    } else {
        invalid(format!("Git could not {action}: {reason}"))
    }
}

enum HeadFile {
    Tracked(Vec<u8>),
    Untracked,
    NoWorktree,
}

fn head_file(root: &Path, name: &str) -> Result<HeadFile, Error> {
    // ls-tree can read a checkout's HEAD from inside its .git directory. Only a
    // Chat folder inside an actual worktree has a baseline scoped to the folder.
    // Spawn both read-only lookups concurrently; both outputs are tiny (a few bytes
    // for rev-parse and at most one tree entry for ls-tree).
    let context_child = read_git(root)?
        .args(["rev-parse", "--is-inside-work-tree"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let tree_child = read_git(root)?
        .args([
            "--literal-pathspecs",
            "ls-tree",
            "-l",
            "-z",
            "HEAD",
            "--",
            name,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let context = context_child.wait_with_output();
    let tree = tree_child.and_then(|child| child.wait_with_output());
    let context = context?;
    if !context.status.success() {
        if context.stderr.starts_with(b"fatal: not a git repository") {
            return Ok(HeadFile::NoWorktree);
        }
        return Err(git_failure("identify the Chat's worktree", &context));
    }
    match String::from_utf8_lossy(&context.stdout).trim() {
        "false" => return Ok(HeadFile::NoWorktree),
        "true" => {}
        _ => return Err(invalid("Git did not identify the Chat's worktree.")),
    }
    // Read Git objects, never git-diff's working tree input. This keeps existing
    // checkout attributes, filters and custom diff commands out of the byte read.
    let tree = tree?;
    if !tree.status.success() {
        let reason = String::from_utf8_lossy(&tree.stderr);
        if reason.starts_with("fatal: Not a valid object name HEAD") {
            let head = read_git(root)?
                .args(["rev-parse", "--verify", "--quiet", "HEAD"])
                .output()?;
            if head.status.code() == Some(1) && head.stderr.is_empty() {
                // A new Git repository can have an unborn HEAD.
                return Ok(HeadFile::Untracked);
            }
        }
        return Err(git_failure("read the file's HEAD version", &tree));
    }
    if tree.stdout.is_empty() {
        return Ok(HeadFile::Untracked);
    }
    let record = String::from_utf8_lossy(&tree.stdout);
    let Some((header, _)) = record.split_once('\t') else {
        return Err(invalid("Git did not return the file's HEAD version."));
    };
    let mut fields = header.split_whitespace();
    let (Some("100644" | "100755"), Some("blob"), Some(object), Some(size)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(invalid("The original path is not an ordinary file."));
    };
    let size = size
        .parse::<u64>()
        .map_err(|_| invalid("Git did not report the file's HEAD size."))?;
    if size > DIFF_FILE_BYTES {
        return Err(invalid("The original file is too large to diff."));
    }
    read_blob(root, object, size).map(HeadFile::Tracked)
}

fn read_blob(root: &Path, object: &str, size: u64) -> Result<Vec<u8>, Error> {
    let mut child = read_git(root)?
        .args(["cat-file", "blob", object])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Git output unavailable"))
        .and_then(|stdout| stdout.take(size + 1).read_to_end(&mut bytes));
    if read.is_err() || bytes.len() as u64 > size {
        let _ = child.kill();
    }
    let output = child.wait_with_output()?;
    if read? as u64 > size {
        return Err(invalid(
            "Git returned more than the file's reported HEAD size.",
        ));
    }
    if !output.status.success() {
        return Err(git_failure("read the original file", &output));
    }
    if bytes.len() as u64 != size {
        return Err(invalid(
            "Git returned an incomplete copy of the original file.",
        ));
    }
    Ok(bytes)
}

const DIFF_BINARY_PROBE_BYTES: usize = 8000;
const DIFF_CONTEXT_LINES: usize = 3;
const MAX_MYERS_EDIT_DISTANCE: usize = 512;

fn diff_revision<'a>(kind: &[u8], parts: impl IntoIterator<Item = Option<&'a [u8]>>) -> String {
    let mut digest = Sha256::new();
    digest.update(kind);
    for part in parts {
        let length = part.map_or(u64::MAX, |bytes| bytes.len() as u64);
        digest.update(length.to_le_bytes());
        if let Some(bytes) = part {
            digest.update(bytes);
        }
    }
    format!("{:x}", digest.finalize())
}

fn diff_bytes(
    name: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<ChatFileDiff, Error> {
    if before
        .into_iter()
        .chain(after)
        .any(|bytes| bytes.len() as u64 > DIFF_FILE_BYTES)
    {
        return Err(invalid("This file is too large to diff."));
    }
    if before == after {
        return read_patch(name, "");
    }
    let change = match (before, after) {
        (None, Some(_)) => Some(ChatFileDiffKind::Added),
        (Some(_), None) => Some(ChatFileDiffKind::Deleted),
        _ => None,
    };
    let is_binary_prefix =
        |bytes: &[u8]| bytes[..bytes.len().min(DIFF_BINARY_PROBE_BYTES)].contains(&0);
    if before.is_some_and(is_binary_prefix) || after.is_some_and(is_binary_prefix) {
        return Ok(ChatFileDiff {
            path: name.to_owned(),
            binary: true,
            revision: None,
            baseline_missing: false,
            change,
            hunks: Vec::new(),
        });
    }
    let has_later_nul = |bytes: &[u8]| bytes.contains(&0);
    if !before.is_some_and(has_later_nul)
        && !after.is_some_and(has_later_nul)
        && let (Ok(before_text), Ok(after_text)) = (
            before.map_or(Ok(""), std::str::from_utf8),
            after.map_or(Ok(""), std::str::from_utf8),
        )
        && let Some(mut diff) = diff_text_in_process(name, before_text, after_text, change)?
    {
        diff.revision = Some(diff_revision(b"contents", [before, after]));
        return Ok(diff);
    }
    let mut diff = diff_bytes_git(name, before, after, change)?;
    if !diff.binary {
        diff.revision = Some(diff_revision(b"contents", [before, after]));
    }
    Ok(diff)
}

#[derive(Clone, Copy)]
enum DiffOp {
    Equal(usize),
    Remove(usize),
    Add(usize),
}

fn diff_line(kind: ChatDiffLineKind, raw: &str) -> ChatDiffLine {
    match raw.strip_suffix('\n') {
        Some(text) => ChatDiffLine {
            kind,
            text: text.to_owned(),
            no_newline: false,
        },
        None => ChatDiffLine {
            kind,
            text: raw.to_owned(),
            no_newline: true,
        },
    }
}

fn diff_text_in_process(
    name: &str,
    before_text: &str,
    after_text: &str,
    change: Option<ChatFileDiffKind>,
) -> Result<Option<ChatFileDiff>, Error> {
    let before_lines: Vec<&str> = before_text.split_inclusive('\n').collect();
    let after_lines: Vec<&str> = after_text.split_inclusive('\n').collect();

    if before_lines.is_empty() && after_lines.is_empty() {
        return Ok(Some(ChatFileDiff {
            path: name.to_owned(),
            binary: false,
            revision: None,
            baseline_missing: false,
            change,
            hunks: Vec::new(),
        }));
    }

    let prefix = before_lines
        .iter()
        .zip(after_lines.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let mut suffix = 0;
    while prefix + suffix < before_lines.len()
        && prefix + suffix < after_lines.len()
        && before_lines[before_lines.len() - 1 - suffix]
            == after_lines[after_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &before_lines[prefix..before_lines.len() - suffix];
    let new_mid = &after_lines[prefix..after_lines.len() - suffix];
    let Some(mut mid_ops) = myers_diff_ops(old_mid, new_mid, prefix, prefix) else {
        return Ok(None);
    };

    // Match unified diff ordering: within each contiguous change run, removals precede additions.
    normalize_change_runs(&mut mid_ops);

    let mut ops = Vec::with_capacity(prefix + mid_ops.len() + suffix);
    for idx in 0..prefix {
        ops.push(DiffOp::Equal(idx));
    }
    ops.extend(mid_ops);
    let old_suffix_start = before_lines.len() - suffix;
    for offset in 0..suffix {
        ops.push(DiffOp::Equal(old_suffix_start + offset));
    }

    let hunks = build_unified_hunks(&ops, &before_lines, &after_lines, DIFF_CONTEXT_LINES)?;
    Ok(Some(ChatFileDiff {
        path: name.to_owned(),
        binary: false,
        revision: None,
        baseline_missing: false,
        change,
        hunks,
    }))
}

fn myers_diff_ops(
    a: &[&str],
    b: &[&str],
    old_offset: usize,
    new_offset: usize,
) -> Option<Vec<DiffOp>> {
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return Some((0..m).map(|j| DiffOp::Add(new_offset + j)).collect());
    }
    if m == 0 {
        return Some((0..n).map(|i| DiffOp::Remove(old_offset + i)).collect());
    }
    let max_d = MAX_MYERS_EDIT_DISTANCE.min(n + m);
    let v_offset = max_d + 1;
    let mut v = vec![0usize; 2 * max_d + 3];
    let mut trace: Vec<Vec<u32>> = Vec::new();
    let mut found_d: Option<usize> = None;

    'search: for d in 0..=max_d {
        let d_isize = d as isize;
        let mut k = -d_isize;
        while k <= d_isize {
            let k_idx = (k + v_offset as isize) as usize;
            let mut x = if k == -d_isize || (k != d_isize && v[k_idx - 1] < v[k_idx + 1]) {
                v[k_idx + 1]
            } else {
                v[k_idx - 1] + 1
            };
            let mut y = usize::try_from(x as isize - k).ok()?;
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[k_idx] = x;
            if x >= n && y >= m {
                found_d = Some(d);
                break 'search;
            }
            k += 2;
        }
        let slice = &v[v_offset - d..=v_offset + d];
        let mut snapshot = Vec::with_capacity(slice.len());
        for &val in slice {
            snapshot.push(u32::try_from(val).ok()?);
        }
        trace.push(snapshot);
    }

    let final_d = found_d?;
    let mut ops = Vec::with_capacity(n + m);
    let mut x = n;
    let mut y = m;
    for d in (1..=final_d).rev() {
        let prev_v = trace.get(d - 1)?;
        let prev_offset = (d - 1) as isize;
        let d_isize = d as isize;
        let k = x as isize - y as isize;
        let prev_k = if k == -d_isize
            || (k != d_isize
                && prev_v[(k - 1 + prev_offset) as usize] < prev_v[(k + 1 + prev_offset) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev_v[(prev_k + prev_offset) as usize] as usize;
        let prev_y = usize::try_from(prev_x as isize - prev_k).ok()?;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(DiffOp::Equal(old_offset + x));
        }
        if x == prev_x {
            y -= 1;
            ops.push(DiffOp::Add(new_offset + y));
        } else {
            x -= 1;
            ops.push(DiffOp::Remove(old_offset + x));
        }
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        ops.push(DiffOp::Equal(old_offset + x));
    }
    ops.reverse();
    Some(ops)
}

fn normalize_change_runs(ops: &mut [DiffOp]) {
    let mut index = 0;
    while index < ops.len() {
        if matches!(ops[index], DiffOp::Equal(_)) {
            index += 1;
            continue;
        }
        let start = index;
        while index < ops.len() && !matches!(ops[index], DiffOp::Equal(_)) {
            index += 1;
        }
        let run = &mut ops[start..index];
        let mut ordered = Vec::with_capacity(run.len());
        for &op in run.iter() {
            if matches!(op, DiffOp::Remove(_)) {
                ordered.push(op);
            }
        }
        for &op in run.iter() {
            if matches!(op, DiffOp::Add(_)) {
                ordered.push(op);
            }
        }
        run.copy_from_slice(&ordered);
    }
}

fn build_unified_hunks(
    ops: &[DiffOp],
    before_lines: &[&str],
    after_lines: &[&str],
    context_lines: usize,
) -> Result<Vec<ChatDiffHunk>, Error> {
    let mut change_runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < ops.len() {
        if matches!(ops[i], DiffOp::Equal(_)) {
            i += 1;
            continue;
        }
        let start = i;
        while i < ops.len() && !matches!(ops[i], DiffOp::Equal(_)) {
            i += 1;
        }
        change_runs.push((start, i));
    }
    if change_runs.is_empty() {
        return Ok(Vec::new());
    }

    let mut hunk_ranges: Vec<(usize, usize)> = Vec::new();
    let mut group_start = change_runs[0].0.saturating_sub(context_lines);
    let mut group_end = (change_runs[0].1 + context_lines).min(ops.len());
    for &(run_start, run_end) in &change_runs[1..] {
        let candidate_start = run_start.saturating_sub(context_lines);
        if candidate_start <= group_end {
            group_end = (run_end + context_lines).min(ops.len());
        } else {
            hunk_ranges.push((group_start, group_end));
            group_start = candidate_start;
            group_end = (run_end + context_lines).min(ops.len());
        }
    }
    hunk_ranges.push((group_start, group_end));

    let too_many = || invalid("This diff has too many lines to preview.");
    let mut hunks = Vec::with_capacity(hunk_ranges.len());
    let mut records = 0usize;
    let mut op_cursor = 0usize;
    let mut old_cursor = 0usize;
    let mut new_cursor = 0usize;

    for (hunk_start, hunk_end) in hunk_ranges {
        while op_cursor < hunk_start {
            match ops[op_cursor] {
                DiffOp::Equal(_) => {
                    old_cursor += 1;
                    new_cursor += 1;
                }
                DiffOp::Remove(_) => old_cursor += 1,
                DiffOp::Add(_) => new_cursor += 1,
            }
            op_cursor += 1;
        }
        let hunk_old_start_0 = old_cursor;
        let hunk_new_start_0 = new_cursor;
        let mut old_count = 0u32;
        let mut new_count = 0u32;
        let mut lines = Vec::with_capacity(hunk_end - hunk_start);
        records += 1;
        if records > DIFF_RECORDS {
            return Err(too_many());
        }
        while op_cursor < hunk_end {
            match ops[op_cursor] {
                DiffOp::Equal(old_idx) => {
                    lines.push(diff_line(ChatDiffLineKind::Context, before_lines[old_idx]));
                    old_count += 1;
                    new_count += 1;
                    old_cursor += 1;
                    new_cursor += 1;
                }
                DiffOp::Remove(old_idx) => {
                    lines.push(diff_line(ChatDiffLineKind::Remove, before_lines[old_idx]));
                    old_count += 1;
                    old_cursor += 1;
                }
                DiffOp::Add(new_idx) => {
                    lines.push(diff_line(ChatDiffLineKind::Add, after_lines[new_idx]));
                    new_count += 1;
                    new_cursor += 1;
                }
            }
            records += 1;
            if records > DIFF_RECORDS {
                return Err(too_many());
            }
            op_cursor += 1;
        }
        let old_start = u32::try_from(if old_count == 0 {
            hunk_old_start_0
        } else {
            hunk_old_start_0 + 1
        })
        .map_err(|_| too_many())?;
        let new_start = u32::try_from(if new_count == 0 {
            hunk_new_start_0
        } else {
            hunk_new_start_0 + 1
        })
        .map_err(|_| too_many())?;
        hunks.push(ChatDiffHunk {
            old_start,
            old_count,
            new_start,
            new_count,
            lines,
        });
    }
    Ok(hunks)
}

fn diff_bytes_git(
    name: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
    change: Option<ChatFileDiffKind>,
) -> Result<ChatFileDiff, Error> {
    // This Git invocation sees only private, bounded copies. Compare against a null
    // device for an addition or deletion so the hunk carries the right zero range.
    let copies = tempfile::tempdir()?;
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let before_path = if let Some(bytes) = before {
        fs::write(copies.path().join("before"), bytes)?;
        "before"
    } else {
        null
    };
    let after_path = if let Some(bytes) = after {
        fs::write(copies.path().join("after"), bytes)?;
        "after"
    } else {
        null
    };
    let output = read_git(copies.path())?
        .env_remove("GIT_DIFF_OPTS")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null)
        .args([
            "--no-pager",
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--unified=3",
            "--",
            before_path,
            after_path,
        ])
        .output()?;
    if !matches!(output.status.code(), Some(0 | 1)) {
        return Err(git_failure("compare this file", &output));
    }
    let mut diff = match std::str::from_utf8(&output.stdout) {
        Ok(patch) => read_patch(name, patch)?,
        Err(_) => ChatFileDiff {
            path: name.to_owned(),
            binary: true,
            revision: None,
            baseline_missing: false,
            change: None,
            hunks: Vec::new(),
        },
    };
    diff.change = change;
    Ok(diff)
}

pub(crate) fn read_patch(name: &str, patch: &str) -> Result<ChatFileDiff, Error> {
    if patch.len() > DIFF_PATCH_BYTES {
        return Err(invalid("This patch is too large to preview."));
    }
    let mut result = ChatFileDiff {
        path: name.to_owned(),
        binary: false,
        revision: Some(diff_revision(b"patch", [Some(patch.as_bytes())])),
        baseline_missing: false,
        change: None,
        hunks: Vec::new(),
    };
    let mut records = 0;
    for line in patch.split_terminator('\n') {
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            result.binary = true;
        } else if let Some(hunk) = hunk_header(line) {
            result.hunks.push(hunk);
            records += 1;
        } else if let Some(hunk) = result.hunks.last_mut() {
            if line == "\\ No newline at end of file" {
                if let Some(previous) = hunk.lines.last_mut() {
                    previous.no_newline = true;
                }
                continue;
            }
            let (kind, text) = match line.as_bytes().first() {
                Some(b' ') => (ChatDiffLineKind::Context, &line[1..]),
                Some(b'+') => (ChatDiffLineKind::Add, &line[1..]),
                Some(b'-') => (ChatDiffLineKind::Remove, &line[1..]),
                _ => continue,
            };
            hunk.lines.push(ChatDiffLine {
                kind,
                text: text.to_owned(),
                no_newline: false,
            });
            records += 1;
        }
        if records > DIFF_RECORDS {
            return Err(invalid("This diff has too many lines to preview."));
        }
    }
    Ok(result)
}

fn hunk_header(line: &str) -> Option<ChatDiffHunk> {
    fn range(value: &str) -> Option<(u32, u32)> {
        let (start, count) = value.split_once(',').unwrap_or((value, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    }
    let (header, _) = line.strip_prefix("@@ ")?.split_once(" @@")?;
    let (old, new) = header.split_once(' ')?;
    let (old_start, old_count) = range(old.strip_prefix('-')?)?;
    let (new_start, new_count) = range(new.strip_prefix('+')?)?;
    Some(ChatDiffHunk {
        old_start,
        old_count,
        new_start,
        new_count,
        lines: Vec::new(),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn devtmpfs_can_only_be_crossed_to_reach_a_separate_shared_memory_mount() {
        use crate::managed_worktrees::linux_mounts::LinuxMounts;

        let dev = "10 1 8:1 / / rw - ext4 /dev/sda1 rw\n11 10 0:2 / /dev rw - devtmpfs udev rw\n";
        let scope = Path::new("/dev/shm/chat");
        let path = scope.join("file.txt");
        for child in [
            "",
            "12 11 0:3 / /dev/shm rw - nfs remote:/share rw\n",
            "12 11 0:3 / /dev/shm/chat rw - tmpfs none rw\n",
            "12 11 0:3 / /dev/shm rw - tmpfs none rw\n13 12 0:4 / /dev/shm rw - tmpfs none rw\n",
        ] {
            let table = LinuxMounts::parse(format!("{dev}{child}").as_bytes()).unwrap();
            assert!(local_mounts(&table, scope, &path).is_err());
        }
        let mounts = format!("{dev}12 11 0:3 / /dev/shm rw - tmpfs none rw\n");
        let table = LinuxMounts::parse(mounts.as_bytes()).unwrap();
        let local = local_mounts(&table, scope, &path).unwrap();
        assert_eq!(local.get(Path::new("/dev")), Some(&11));
        assert_eq!(local.get(Path::new("/dev/shm")), Some(&12));
        assert!(local_mounts(&table, Path::new("/dev"), Path::new("/dev/null")).is_err());
        assert!(local_mounts(&table, Path::new("/dev"), &path).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_known_local_mounts_above_the_chat_folder_are_eligible_for_lookup() {
        use crate::managed_worktrees::linux_mounts::LinuxMounts;

        let mounts = LinuxMounts::parse(
            b"10 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
            11 10 8:2 / /home rw - xfs /dev/sdb1 rw\n\
            12 11 0:8 / /home/chat/share rw - nfs remote:/share rw\n\
            13 11 0:9 / /home/chat/extra rw - tmpfs none rw\n\
            14 10 0:10 / /elsewhere rw - fuse.some_provider none rw\n",
        )
        .unwrap();
        let scope = Path::new("/home/chat");
        let local = local_mounts(&mounts, scope, &scope.join("stall.ts")).unwrap();
        assert_eq!(local.get(Path::new("/")), Some(&10));
        assert_eq!(local.get(Path::new("/home")), Some(&11));
        for denied in [
            "/home/chat/share/stall.ts",
            "/home/chat/extra/stall.ts",
            "/elsewhere/stall.ts",
        ] {
            assert!(local_mounts(&mounts, scope, Path::new(denied)).is_err());
        }
        assert!(
            local_mounts(
                &mounts,
                Path::new("/home/chat/share"),
                Path::new("/home/chat/share/stall.ts")
            )
            .is_err()
        );
    }

    #[test]
    fn the_head_baseline_rejects_a_chat_folder_replaced_during_the_reads() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("chat");
        let moved = parent.path().join("moved");
        fs::create_dir(&folder).unwrap();
        let bound = DiffFolder::bind(&folder).unwrap();

        fs::rename(&folder, &moved).unwrap();
        fs::create_dir(&folder).unwrap();
        assert!(bound.verify(&folder).is_err());
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn only_a_listed_local_volume_can_resolve_a_drive_letter() {
        let mounts = r"\\?\Volume{49a9b2bb-557d-483e-85e5-a0859781ee95}\
            C:\
            C:\mounts\other\";
        assert_eq!(
            path_on_listed_volume(Path::new(r"C:\work\report.txt"), b'C', mounts),
            Some(PathBuf::from(
                r"\\?\Volume{49a9b2bb-557d-483e-85e5-a0859781ee95}\work\report.txt"
            ))
        );
        assert!(path_on_listed_volume(Path::new(r"Z:\report.txt"), b'Z', mounts).is_none());
        assert!(path_on_listed_volume(Path::new(r"Z:\report.txt"), b'Z', "Z:\\").is_none());
    }

    #[test]
    fn a_declined_network_path_does_not_reach_the_first_open() {
        let path = Path::new(r"\\file-server\share\scratch.txt");
        let probes = Cell::new(0);
        let inspect = |_: &mut dyn FnMut(ClickedChatFileConsent<'_>) -> bool| {
            probes.set(probes.get() + 1);
            Ok(Some(42))
        };
        for allowed in [false, true] {
            let opened = open_approved_network(
                path,
                &mut |request| {
                    assert_eq!(probes.get(), 0);
                    assert!(
                        matches!(request, ClickedChatFileConsent::Network(target) if target == path)
                    );
                    allowed
                },
                inspect,
            )
            .unwrap();
            assert_eq!(opened, allowed.then_some(42));
            assert_eq!(probes.get(), usize::from(allowed));
        }
    }

    #[test]
    fn an_offline_file_requires_separate_download_consent() {
        use winsafe::co::FILE_ATTRIBUTE;
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("offline.txt");
        fs::write(&path, "offline fixture").unwrap();
        winsafe::SetFileAttributes(path.to_str().unwrap(), FILE_ATTRIBUTE::OFFLINE).unwrap();
        for allowed in [false, true] {
            let asked = Cell::new(false);
            let result = preview_clicked_chat_file(fixture.path(), &path, |request| {
                assert!(!asked.replace(true));
                assert!(
                    matches!(request, ClickedChatFileConsent::Download(target) if target == path)
                );
                allowed
            })
            .unwrap();
            assert!(asked.get());
            assert_eq!(
                result,
                allowed.then(|| ChatLocalFilePreview::Text {
                    text: "offline fixture".into()
                })
            );
        }
        let picked = preview_picked_file(&path, |_| true).unwrap().unwrap();
        assert!(
            picked.preview.1.is_none(),
            "a download cannot grant refresh"
        );
        let receipt = picked.original.unwrap();
        let mut asked = false;
        assert!(
            receipt
                .checked_pick(|_| {
                    asked = true;
                    false
                })
                .is_none()
        );
        assert!(asked);
        winsafe::SetFileAttributes(path.to_str().unwrap(), FILE_ATTRIBUTE::NORMAL).unwrap();
        receipt
            .checked_pick(|_| false)
            .unwrap()
            .revalidate()
            .unwrap();
    }
}

#[path = "recorded_diffs.rs"]
mod recorded_diffs;
pub use recorded_diffs::recorded_diffs;
