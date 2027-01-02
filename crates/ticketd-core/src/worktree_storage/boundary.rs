//! Visit a checkout's own entries without descending through filesystem boundaries.

use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, PoisonError},
};

use sha2::{Digest, Sha256};

pub(crate) enum Entry {
    Directory,
    File {
        bytes: u64,
        modified: Option<(i64, u32)>,
        contents: Option<[u8; 32]>,
    },
    Link(PathBuf),
    #[cfg(windows)]
    Junction(PathBuf),
    Mount,
    Special,
    Unreadable,
}

/// Finds Git repositories that have no `.git` entry, such as a bare mirror or a
/// separate Git directory: folders that hold `HEAD`, `objects` and `refs`.
#[derive(Default)]
pub(crate) struct BareRepositories(HashMap<PathBuf, u8>);

const REPOSITORY_PARTS: [&str; 3] = ["HEAD", "objects", "refs"];
const WHOLE_REPOSITORY: u8 = 0b111;

/// The bit of `REPOSITORY_PARTS` that this entry stands for, or zero.
fn repository_part(name: &std::ffi::OsStr, entry: &Entry) -> u8 {
    let mut parts = REPOSITORY_PARTS.iter();
    let Some(index) = parts.position(|part| name.eq_ignore_ascii_case(part)) else {
        return 0;
    };
    // HEAD is a file or a link; objects and refs are folders, possibly linked.
    let fits = match entry {
        Entry::Directory => index != 0,
        Entry::File { .. } => index == 0,
        _ => true,
    };
    u8::from(fits) << index
}

impl BareRepositories {
    pub(crate) fn see(&mut self, path: &Path, entry: &Entry) {
        let Some(name) = path.file_name() else {
            return;
        };
        let part = repository_part(name, entry);
        if part != 0 {
            let folder = path.parent().unwrap_or(Path::new(""));
            *self.0.entry(folder.to_owned()).or_default() |= part;
        }
    }

    pub(crate) fn found(&self) -> bool {
        self.0.values().any(|&parts| parts == WHOLE_REPOSITORY)
    }
}

fn walk_workers() -> usize {
    std::thread::available_parallelism().map_or(4, |count| count.get().clamp(2, 8))
}

struct WorkQueue<T> {
    pending: VecDeque<T>,
    active: usize,
    aborted: bool,
}

struct ActiveGuard<'a, T> {
    state: &'a Mutex<WorkQueue<T>>,
    condvar: &'a Condvar,
    finished: bool,
}

impl<T> Drop for ActiveGuard<'_, T> {
    fn drop(&mut self) {
        if !self.finished {
            let mut queue = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            queue.active = queue.active.saturating_sub(1);
            queue.aborted = true;
            self.condvar.notify_all();
        }
    }
}

fn run_parallel_queue<T: Send>(
    initial: Vec<T>,
    process: impl Fn(&T, &mut Vec<(PathBuf, Entry)>, &mut Vec<T>) + Sync,
) -> Vec<(PathBuf, Entry)> {
    let workers = walk_workers();
    let state = Mutex::new(WorkQueue {
        pending: VecDeque::from(initial),
        active: 0,
        aborted: false,
    });
    let condvar = Condvar::new();
    let (chunks, worker_panicked) = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let state = &state;
                let condvar = &condvar;
                let process = &process;
                scope.spawn(move || {
                    let mut local = Vec::new();
                    let mut children = Vec::new();
                    loop {
                        let task = {
                            let mut queue = state.lock().unwrap_or_else(PoisonError::into_inner);
                            loop {
                                if queue.aborted {
                                    break None;
                                }
                                // LIFO bounds open parent directory handles to O(workers * depth).
                                if let Some(item) = queue.pending.pop_back() {
                                    queue.active += 1;
                                    break Some(item);
                                }
                                if queue.active == 0 {
                                    break None;
                                }
                                queue = condvar.wait(queue).unwrap_or_else(PoisonError::into_inner);
                            }
                        };
                        let Some(item) = task else {
                            break;
                        };
                        let mut guard = ActiveGuard {
                            state,
                            condvar,
                            finished: false,
                        };
                        children.clear();
                        process(&item, &mut local, &mut children);
                        guard.finished = true;
                        let mut queue = state.lock().unwrap_or_else(PoisonError::into_inner);
                        let pushed = !children.is_empty();
                        queue.pending.extend(children.drain(..));
                        queue.active = queue.active.saturating_sub(1);
                        if pushed || (queue.pending.is_empty() && queue.active == 0) {
                            condvar.notify_all();
                        }
                    }
                    local
                })
            })
            .collect();
        let mut chunks = Vec::with_capacity(handles.len());
        let mut panicked = false;
        for handle in handles {
            match handle.join() {
                Ok(chunk) => chunks.push(chunk),
                Err(_) => {
                    panicked = true;
                    tracing::warn!("worktree storage walk worker panicked");
                }
            }
        }
        (chunks, panicked)
    });
    let total: usize = chunks.iter().map(Vec::len).sum();
    let mut merged = Vec::with_capacity(total + usize::from(worker_panicked));
    for chunk in chunks {
        merged.extend(chunk);
    }
    if worker_panicked {
        merged.push((PathBuf::new(), Entry::Unreadable));
    }
    merged
}

#[cfg(unix)]
mod native {
    use super::*;
    use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
    use std::{
        ffi::{CStr, CString, OsStr},
        os::unix::ffi::OsStrExt,
    };

    struct DirTask {
        parent: Arc<File>,
        name: CString,
        relative: PathBuf,
    }

    fn scan_open_dir(
        dir: Arc<File>,
        relative: &Path,
        boundary: &Mount,
        include: &impl Fn(&Path) -> bool,
        hash_file: &impl Fn(&Path) -> bool,
        out: &mut Vec<(PathBuf, Entry)>,
        children: &mut Vec<DirTask>,
    ) -> io::Result<()> {
        for entry in Dir::read_from(&*dir)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    out.push((relative.to_path_buf(), Entry::Unreadable));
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
            let mut kind = classify(&dir, name, boundary).unwrap_or(Entry::Unreadable);
            if matches!(kind, Entry::Link(_)) {
                kind = fs::readlinkat(&*dir, name, Vec::new())
                    .map_or(Entry::Unreadable, |target| {
                        Entry::Link(PathBuf::from(OsStr::from_bytes(target.to_bytes())))
                    });
            }
            if let Entry::File {
                bytes,
                ref mut contents,
                ..
            } = kind
                && hash_file(&path)
            {
                match open_regular(&dir, name, boundary)
                    .and_then(|mut file| digest_contents(&mut file, bytes))
                {
                    Ok(digest) => *contents = Some(digest),
                    Err(_) => kind = Entry::Unreadable,
                }
            }
            if matches!(kind, Entry::Directory) {
                children.push(DirTask {
                    parent: Arc::clone(&dir),
                    name: name.to_owned(),
                    relative: path,
                });
            } else {
                out.push((path, kind));
            }
        }
        Ok(())
    }

    pub(super) fn is_on_parent_mount(root: &Path) -> io::Result<bool> {
        let (parent, name) = super::parent_and_name(root)?;
        let name = CString::new(name.as_bytes())?;
        let parent = std::fs::File::from(fs::open(parent, DIRECTORY_FLAGS, Mode::empty())?);
        Ok(child_directory(&parent, &name, &root_mount(&parent)?)?.is_some())
    }

    pub(super) fn remove_tree(root: &Path, relative: &Path, checkout: bool) -> io::Result<()> {
        let (parent, name) = super::parent_and_name(root)?;
        let parent = File::from(fs::open(parent, DIRECTORY_FLAGS, Mode::empty())?);
        let name = CString::new(name.as_bytes())?;
        let mount = root_mount(&parent)?;
        let root = child_directory(&parent, &name, &mount)?
            .ok_or_else(|| io::Error::other("the folder crosses a mount"))?;
        let mut directory = root;
        let mut names = relative.iter().peekable();
        while let Some(component) = names.next() {
            let name = CString::new(component.as_bytes())?;
            if names.peek().is_none() {
                return remove_child_tree(&directory, &name, &mount, checkout);
            }
            directory = child_directory(&directory, &name, &mount)?
                .ok_or_else(|| io::Error::other("the folder crosses a mount"))?;
        }
        Err(io::Error::other("expected a child folder"))
    }

    fn remove_child_tree(
        parent: &File,
        name: &CStr,
        mount: &Mount,
        checkout: bool,
    ) -> io::Result<()> {
        let dir = child_directory(parent, name, mount)?
            .ok_or_else(|| io::Error::other("the folder crosses a mount"))?;
        if is_bare_repository(&dir, mount)? {
            return Err(io::Error::other("a nested Git repository appeared"));
        }
        for entry in Dir::read_from(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            let entry = classify(&dir, name, mount)?;
            if name.to_bytes().eq_ignore_ascii_case(b".git")
                && !(checkout && name.to_bytes() == b".git" && matches!(entry, Entry::File { .. }))
            {
                return Err(io::Error::other("nested Git metadata appeared"));
            }
            match entry {
                Entry::Directory => remove_child_tree(&dir, name, mount, false)?,
                Entry::File { .. } | Entry::Link(_) => fs::unlinkat(&dir, name, AtFlags::empty())?,
                _ => return Err(io::Error::other("an unsupported filesystem entry appeared")),
            }
        }
        fs::unlinkat(parent, name, AtFlags::REMOVEDIR)?;
        Ok(())
    }

    fn is_bare_repository(dir: &File, mount: &Mount) -> io::Result<bool> {
        let mut parts = 0;
        for name in REPOSITORY_PARTS {
            match classify(dir, &CString::new(name)?, mount) {
                Ok(entry) => parts |= repository_part(OsStr::new(name), &entry),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(parts == WHOLE_REPOSITORY)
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
        include: impl Fn(&Path) -> bool + Sync,
        hash_file: impl Fn(&Path) -> bool + Sync,
        mut visit: impl FnMut(&Path, Entry),
    ) -> io::Result<()> {
        let dir = Arc::new(std::fs::File::from(fs::open(
            root,
            DIRECTORY_FLAGS,
            Mode::empty(),
        )?));
        let mount = root_mount(&dir)?;
        let mut entries = Vec::new();
        let mut initial_dirs = Vec::new();
        scan_open_dir(
            dir,
            Path::new(""),
            &mount,
            &include,
            &hash_file,
            &mut entries,
            &mut initial_dirs,
        )?;
        if !initial_dirs.is_empty() {
            let child_entries =
                run_parallel_queue(initial_dirs, |task, local, children| match child_directory(
                    &task.parent,
                    &task.name,
                    &mount,
                ) {
                    Ok(Some(child)) => {
                        local.push((task.relative.clone(), Entry::Directory));
                        if scan_open_dir(
                            Arc::new(child),
                            &task.relative,
                            &mount,
                            &include,
                            &hash_file,
                            local,
                            children,
                        )
                        .is_err()
                        {
                            local.push((task.relative.clone(), Entry::Unreadable));
                        }
                    }
                    Ok(None) => local.push((task.relative.clone(), Entry::Mount)),
                    Err(_) => local.push((task.relative.clone(), Entry::Unreadable)),
                });
            entries.extend(child_entries);
        }
        for (path, entry) in entries {
            visit(&path, entry);
        }
        Ok(())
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
            FileType::Symlink => Entry::Link(PathBuf::new()),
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
            FileType::Symlink => Entry::Link(PathBuf::new()),
            _ => Entry::Special,
        })
    }

    #[cfg(target_os = "macos")]
    fn open_regular(dir: &File, name: &CStr, mount: &Mount) -> io::Result<File> {
        let file = File::from(fs::openat(dir, name, FILE_FLAGS, Mode::empty())?);
        if nix::sys::statfs::fstatfs(&file)?.filesystem_id() != mount.filesystem.filesystem_id() {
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
        Ok(
            (nix::sys::statfs::fstatfs(&child)?.filesystem_id()
                == mount.filesystem.filesystem_id())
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

    struct AncestorHandle {
        _dir: File,
        _parent: Option<Arc<AncestorHandle>>,
    }

    struct DirTask {
        relative: PathBuf,
        parent: Arc<AncestorHandle>,
    }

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

    pub(super) fn remove_tree(root: &Path, relative: &Path, _checkout: bool) -> io::Result<()> {
        let (parent, _) = super::parent_and_name(root)?;
        let _parent = open_directory(parent)?;
        let _root = open_directory(root)?;
        if volume(root)? != volume(parent)? {
            return Err(io::Error::other("the folder crosses a mounted volume"));
        }
        let path = root.join(relative);
        let mut ancestors = Vec::new();
        let mut current = root.to_owned();
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            current.push(component);
            if components.peek().is_some() {
                ancestors.push(open_directory(&current)?);
            }
        }
        // The Windows implementation of remove_dir_all opens each child without
        // following reparse points. The open ancestors pin the path to that child.
        fs::remove_dir_all(path)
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

    fn classify(path: &Path, metadata: &Metadata) -> Entry {
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            match fs::read_link(path) {
                // Volume mounts use a volume GUID. Ordinary NTFS junctions and
                // symlinks are safe to unlink without entering their targets.
                Ok(target) => {
                    let name = target.to_string_lossy().to_ascii_lowercase();
                    if name.starts_with(r"\\?\volume{") || name.starts_with(r"\??\volume{") {
                        Entry::Mount
                    } else if metadata.file_type().is_symlink() {
                        Entry::Link(target)
                    } else {
                        Entry::Junction(target)
                    }
                }
                Err(_) => Entry::Unreadable,
            }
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

    // Internal directory-walk helper passing borrowed filters and output buffers directly.
    #[allow(clippy::too_many_arguments)]
    fn scan_open_dir(
        path: &Path,
        relative: &Path,
        handle: Arc<AncestorHandle>,
        include: &impl Fn(&Path) -> bool,
        hash_file: &impl Fn(&Path) -> bool,
        out: &mut Vec<(PathBuf, Entry)>,
        children: &mut Vec<DirTask>,
    ) -> io::Result<()> {
        for entry in fs::read_dir(path)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    out.push((relative.to_path_buf(), Entry::Unreadable));
                    continue;
                }
            };
            let child = relative.join(entry.file_name());
            if !include(&child) {
                continue;
            }
            let entry_path = entry.path();
            match fs::symlink_metadata(&entry_path)
                .as_ref()
                .map(|metadata| classify(&entry_path, metadata))
            {
                Ok(Entry::Directory) => {
                    out.push((child.clone(), Entry::Directory));
                    children.push(DirTask {
                        relative: child,
                        parent: Arc::clone(&handle),
                    });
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
                    out.push((child, kind));
                }
                Ok(kind) => out.push((child, kind)),
                Err(_) => out.push((child, Entry::Unreadable)),
            }
        }
        Ok(())
    }

    pub(super) fn walk(
        root: &Path,
        include: impl Fn(&Path) -> bool + Sync,
        hash_file: impl Fn(&Path) -> bool + Sync,
        mut visit: impl FnMut(&Path, Entry),
    ) -> io::Result<()> {
        let dir = open_directory(root)?;
        let mounted_volume = volume(root)?;
        let root_handle = Arc::new(AncestorHandle {
            _dir: dir,
            _parent: None,
        });
        let mut entries = Vec::new();
        let mut initial_dirs = Vec::new();
        scan_open_dir(
            root,
            Path::new(""),
            root_handle,
            &include,
            &hash_file,
            &mut entries,
            &mut initial_dirs,
        )?;
        if !initial_dirs.is_empty() {
            let child_entries = run_parallel_queue(initial_dirs, |task, local, children| {
                let path = root.join(&task.relative);
                let Ok(dir) = open_directory(&path) else {
                    local.push((task.relative.clone(), Entry::Unreadable));
                    return;
                };
                match volume(&path) {
                    Ok(vol) if vol == mounted_volume => {
                        let handle = Arc::new(AncestorHandle {
                            _dir: dir,
                            _parent: Some(Arc::clone(&task.parent)),
                        });
                        if scan_open_dir(
                            &path,
                            &task.relative,
                            handle,
                            &include,
                            &hash_file,
                            local,
                            children,
                        )
                        .is_err()
                        {
                            local.push((task.relative.clone(), Entry::Unreadable));
                        }
                    }
                    Ok(_) => local.push((task.relative.clone(), Entry::Mount)),
                    Err(_) => local.push((task.relative.clone(), Entry::Unreadable)),
                }
            });
            entries.extend(child_entries);
        }
        for (path, entry) in entries {
            visit(&path, entry);
        }
        Ok(())
    }
}

pub(crate) fn walk(
    root: &Path,
    include: impl Fn(&Path) -> bool + Sync,
    hash_file: impl Fn(&Path) -> bool + Sync,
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

/// Removes a reviewed child without following links during traversal.
pub(crate) fn remove_tree(root: &Path, relative: &Path) -> io::Result<()> {
    remove_child(root, relative, false)
}

/// Removes a retired checkout, allowing only its one top-level Git link.
pub(crate) fn remove_retired_checkout(root: &Path, name: &str) -> io::Result<()> {
    remove_child(root, Path::new(name), true)
}

fn remove_child(root: &Path, relative: &Path, checkout: bool) -> io::Result<()> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|entry| !matches!(entry, std::path::Component::Normal(_)))
    {
        return Err(io::Error::other("expected a relative child folder"));
    }
    native::remove_tree(root, relative, checkout)
}
