//! Safe local `brain/` path resolution and validation for Antigravity Chats.
//!
//! Only read-only access to `<root>/<conversationId>/.system_generated/{logs/transcript.jsonl,
//! subagents/<childId>.json, swarm/members.json}` is ever permitted. Credentials, tokens, and
//! other Antigravity state outside those paths are never accessed.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::install::LaunchEnvironment;

const SYSTEM_DIR: &str = ".system_generated";
const LOGS_DIR: &str = "logs";
const TRANSCRIPT_FILE: &str = "transcript.jsonl";
const SUBAGENTS_DIR: &str = "subagents";
const SWARM_DIR: &str = "swarm";
const SWARM_MEMBERS_FILE: &str = "members.json";
const MAX_CONVERSATION_ID_LEN: usize = 128;

/// Maximum bytes read from a single `subagents/<childId>.json` metadata file.
pub(crate) const MAX_SUBAGENT_META_BYTES: usize = 256 * 1024;
/// Maximum bytes read from `swarm/members.json`.
pub(crate) const MAX_SWARM_MEMBERS_BYTES: usize = 1024 * 1024;
/// Maximum `subagents/` directory entries inspected per parent in a single poll.
pub(crate) const MAX_SUBAGENT_DIR_ENTRIES_PER_POLL: usize = 256;
/// Maximum unseen candidate child IDs collected per parent in a single poll.
pub(crate) const MAX_SUBAGENT_CANDIDATES_PER_POLL: usize = 64;

/// Validates an Antigravity conversation ID (`^[A-Za-z0-9][A-Za-z0-9-]{0,127}$`).
///
/// Rejects path traversal segments, separators, leading hyphens, empty values, and overly long IDs.
pub(crate) fn is_valid_conversation_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    let Some((&first, rest)) = bytes.split_first() else {
        return false;
    };
    if bytes.len() > MAX_CONVERSATION_ID_LEN || !first.is_ascii_alphanumeric() {
        return false;
    }
    rest.iter()
        .all(|&byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Resolves the default Antigravity `brain/` directory (`GEMINI_HOME` or `$HOME/.gemini`).
pub(crate) fn default_brain_root() -> Option<PathBuf> {
    let gemini_dir = std::env::var_os("GEMINI_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            LaunchEnvironment::current()
                .home
                .map(|home| home.join(".gemini"))
        })?;
    Some(gemini_dir.join("antigravity-cli").join("brain"))
}

fn system_generated_dir(root: &Path, conversation_id: &str) -> Option<PathBuf> {
    if !is_valid_conversation_id(conversation_id) {
        return None;
    }
    Some(root.join(conversation_id).join(SYSTEM_DIR))
}

/// Returns `<root>/<id>/.system_generated/logs/transcript.jsonl` when `id` is valid.
pub(crate) fn transcript_path(root: &Path, conversation_id: &str) -> Option<PathBuf> {
    Some(
        system_generated_dir(root, conversation_id)?
            .join(LOGS_DIR)
            .join(TRANSCRIPT_FILE),
    )
}

/// Returns `<root>/<id>/.system_generated/subagents` when `id` is valid.
pub(crate) fn subagents_dir(root: &Path, conversation_id: &str) -> Option<PathBuf> {
    Some(system_generated_dir(root, conversation_id)?.join(SUBAGENTS_DIR))
}

/// Returns `<root>/<parentId>/.system_generated/subagents/<childId>.json` when both IDs are valid.
pub(crate) fn subagent_meta_path(root: &Path, parent_id: &str, child_id: &str) -> Option<PathBuf> {
    if !is_valid_conversation_id(child_id) {
        return None;
    }
    Some(subagents_dir(root, parent_id)?.join(format!("{child_id}.json")))
}

/// Returns `<root>/<rootId>/.system_generated/swarm/members.json` when `root_id` is valid.
pub(crate) fn swarm_members_path(root: &Path, root_id: &str) -> Option<PathBuf> {
    Some(
        system_generated_dir(root, root_id)?
            .join(SWARM_DIR)
            .join(SWARM_MEMBERS_FILE),
    )
}

/// Canonicalized `brain/` root cached for one observer poll so repeated path safety checks
/// do not re-run `fs::canonicalize` or re-open the root directory on every file and directory.
pub(crate) struct CanonicalRoot {
    raw: PathBuf,
    canonical: PathBuf,
    #[cfg(unix)]
    dir_fd: File,
}

impl CanonicalRoot {
    pub(crate) fn resolve(root: &Path) -> Option<Self> {
        let canonical = fs::canonicalize(root).ok()?;
        #[cfg(unix)]
        let dir_fd = {
            use rustix::fs::{Mode, OFlags, open};
            const ROOT_DIR: OFlags = OFlags::RDONLY
                .union(OFlags::DIRECTORY)
                .union(OFlags::CLOEXEC);
            File::from(open(&canonical, ROOT_DIR, Mode::empty()).ok()?)
        };
        Some(Self {
            raw: root.to_path_buf(),
            canonical,
            #[cfg(unix)]
            dir_fd,
        })
    }

    pub(crate) fn raw(&self) -> &Path {
        &self.raw
    }
}

/// How long after a change its timestamp could still be shared with another change. Windows
/// moves its file clock in steps of about 16 ms, and FAT drives in steps of two seconds.
pub(crate) const SHARED_TIMESTAMP_WINDOW: Duration = Duration::from_secs(2);

/// File metadata snapshot used to skip re-reading and re-parsing unchanged small JSON files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStat {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    #[cfg(unix)]
    mtime: (i64, i64),
    #[cfg(unix)]
    ctime: (i64, i64),
    #[cfg(not(unix))]
    mtime: SystemTime,
}

impl FileStat {
    /// Returns `None` when the snapshot cannot rule out a later change with the same timestamp,
    /// so the caller looks again. `now` must be no later than the read this snapshot stands for.
    pub(crate) fn from_metadata(meta: &fs::Metadata, now: SystemTime) -> Option<Self> {
        let modified = meta.modified().ok()?;
        if now.duration_since(modified).ok()? <= SHARED_TIMESTAMP_WINDOW {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let mtime = (meta.mtime(), meta.mtime_nsec());
            let ctime = (meta.ctime(), meta.ctime_nsec());
            // Coarse-mtime safety guard: filesystems with 1-second timestamp granularity
            // can observe two distinct writes within the same second with equal mtime/ctime.
            if mtime.1 == 0 && ctime.1 == 0 {
                return None;
            }
            Some(Self {
                dev: meta.dev(),
                ino: meta.ino(),
                len: meta.len(),
                mtime,
                ctime,
            })
        }
        #[cfg(not(unix))]
        {
            let nanos = modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .subsec_nanos();
            if nanos == 0 {
                return None;
            }
            Some(Self {
                len: meta.len(),
                mtime: modified,
            })
        }
    }
}

/// Result of reading a bounded UTF-8 file relative to a cached [`FileStat`].
pub(crate) enum ReadIfChanged {
    Unchanged,
    Missing,
    Changed {
        content: String,
        stat: Option<FileStat>,
    },
}

fn relative_normal_components<'a>(
    root: &Path,
    canonical_root: &Path,
    path: &'a Path,
) -> Option<Vec<&'a std::ffi::OsStr>> {
    let rel = path
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(canonical_root))
        .ok()?;
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(name) => parts.push(name),
            _ => return None,
        }
    }
    (!parts.is_empty()).then_some(parts)
}

#[cfg(unix)]
fn open_verified_dir_chain(root: &CanonicalRoot, dirs: &[&std::ffi::OsStr]) -> Option<File> {
    use rustix::fs::{Mode, OFlags, openat};

    const STEP_DIR: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);

    let Some((&first, rest)) = dirs.split_first() else {
        return root.dir_fd.try_clone().ok();
    };
    let mut current = openat(&root.dir_fd, first, STEP_DIR, Mode::empty()).ok()?;
    for name in rest {
        current = openat(&current, *name, STEP_DIR, Mode::empty()).ok()?;
    }
    Some(File::from(current))
}

#[cfg(unix)]
fn open_regular_under_root(root: &CanonicalRoot, path: &Path) -> Option<(File, fs::Metadata)> {
    use rustix::fs::{Mode, OFlags, openat};

    const REGULAR: OFlags = OFlags::RDONLY
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK)
        .union(OFlags::CLOEXEC);

    let parts = relative_normal_components(&root.raw, &root.canonical, path)?;
    let (&leaf, parents) = parts.split_last()?;
    let fd = if parents.is_empty() {
        openat(&root.dir_fd, leaf, REGULAR, Mode::empty()).ok()?
    } else {
        let parent_dir = open_verified_dir_chain(root, parents)?;
        openat(&parent_dir, leaf, REGULAR, Mode::empty()).ok()?
    };
    let file = File::from(fd);
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((file, meta))
}

#[cfg(unix)]
fn verify_safe_dir(root: &CanonicalRoot, dir: &Path) -> Option<(PathBuf, File)> {
    let parts = relative_normal_components(&root.raw, &root.canonical, dir)?;
    let dir_handle = open_verified_dir_chain(root, &parts)?;
    let mut expected = root.canonical.clone();
    for part in parts {
        expected.push(part);
    }
    Some((expected, dir_handle))
}

#[cfg(windows)]
fn open_windows_dir_chain(canonical_root: &Path, dirs: &[&std::ffi::OsStr]) -> Option<Vec<File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const REPARSE: u32 = 0x400;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const SHARE_READ_WRITE: u32 = 3;

    let mut handles = Vec::with_capacity(dirs.len());
    let mut current = canonical_root.to_path_buf();
    for name in dirs {
        current.push(name);
        let dir = File::options()
            .access_mode(0)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
            .open(&current)
            .ok()?;
        let meta = dir.metadata().ok()?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE != 0 {
            return None;
        }
        handles.push(dir);
    }
    Some(handles)
}

#[cfg(windows)]
fn open_regular_under_root(root: &CanonicalRoot, path: &Path) -> Option<(File, fs::Metadata)> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const REPARSE: u32 = 0x400;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const SHARE_ALL: u32 = 7;

    let parts = relative_normal_components(&root.raw, &root.canonical, path)?;
    let (&leaf, parents) = parts.split_last()?;
    let _dirs = open_windows_dir_chain(&root.canonical, parents)?;
    let mut full = root.canonical.clone();
    for part in parents {
        full.push(part);
    }
    full.push(leaf);
    let file = File::options()
        .read(true)
        .share_mode(SHARE_ALL)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(&full)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 {
        return None;
    }
    Some((file, meta))
}

#[cfg(windows)]
fn verify_safe_dir(root: &CanonicalRoot, dir: &Path) -> Option<(PathBuf, File)> {
    let parts = relative_normal_components(&root.raw, &root.canonical, dir)?;
    let mut dirs = open_windows_dir_chain(&root.canonical, &parts)?;
    let dir_handle = dirs.pop()?;
    let mut expected = root.canonical.clone();
    for part in parts {
        expected.push(part);
    }
    Some((expected, dir_handle))
}

/// Opens `path` read-only after walking every component beneath `root` without following symlinks,
/// returning both the verified `File` handle and the `Metadata` already queried during validation.
pub(crate) fn open_safe_regular_file_with_metadata(
    root: &CanonicalRoot,
    path: &Path,
) -> Option<(File, fs::Metadata)> {
    open_regular_under_root(root, path)
}

/// Opens `path` read-only after walking every component beneath `root` without following symlinks.
///
/// All callers read metadata and content through the returned `File` handle so concurrent path
/// swaps cannot redirect reads after validation.
pub(crate) fn open_safe_regular_file(root: &CanonicalRoot, path: &Path) -> Option<File> {
    open_regular_under_root(root, path).map(|(file, _)| file)
}

/// Checks that `path` exists as a non-symlink regular file confined inside `root`.
pub(crate) fn is_safe_regular_file_under_root(root: &CanonicalRoot, path: &Path) -> bool {
    open_safe_regular_file(root, path).is_some()
}

/// Checks that `path` exists as a non-symlink regular file confined inside `root`.
#[cfg(all(test, unix))]
pub(crate) fn is_safe_regular_file(root: &Path, path: &Path) -> bool {
    CanonicalRoot::resolve(root)
        .is_some_and(|canonical| is_safe_regular_file_under_root(&canonical, path))
}

/// Bounded scan result for a parent's `subagents/` directory.
pub(crate) struct SubagentDirScan {
    pub(crate) ids: Vec<String>,
    pub(crate) next_offset: usize,
    pub(crate) stat: Option<FileStat>,
}

/// Lists up to `candidate_budget` unseen valid child conversation IDs from
/// `<root>/<parentId>/.system_generated/subagents/*.json`, inspecting at most `entry_budget`
/// directory entries starting at `skip_offset`.
///
/// When `skip_offset == 0` and the verified directory's [`FileStat`] matches `cached_stat`,
/// skips `fs::read_dir` altogether.
pub(crate) fn list_subagent_ids_bounded(
    root: &CanonicalRoot,
    parent_id: &str,
    skip_offset: usize,
    entry_budget: usize,
    candidate_budget: usize,
    cached_stat: Option<FileStat>,
    skip_id: impl Fn(&str) -> bool,
) -> SubagentDirScan {
    let Some(dir) = subagents_dir(root.raw(), parent_id) else {
        return SubagentDirScan {
            ids: Vec::new(),
            next_offset: 0,
            stat: None,
        };
    };
    let Some((safe_dir, dir_handle)) = verify_safe_dir(root, &dir) else {
        return SubagentDirScan {
            ids: Vec::new(),
            next_offset: 0,
            stat: None,
        };
    };
    let dir_stat = dir_handle
        .metadata()
        .ok()
        .and_then(|meta| FileStat::from_metadata(&meta, SystemTime::now()));
    if skip_offset == 0
        && let (Some(prev), Some(curr)) = (cached_stat, dir_stat)
        && prev == curr
    {
        return SubagentDirScan {
            ids: Vec::new(),
            next_offset: 0,
            stat: dir_stat,
        };
    }
    let (ids, next_offset, saw_any_after_skip) = scan_subagent_dir_slice(
        &safe_dir,
        skip_offset,
        entry_budget,
        candidate_budget,
        &skip_id,
    );
    if !saw_any_after_skip && skip_offset > 0 {
        let (wrapped_ids, wrapped_next, _) =
            scan_subagent_dir_slice(&safe_dir, 0, entry_budget, candidate_budget, &skip_id);
        return SubagentDirScan {
            ids: wrapped_ids,
            next_offset: wrapped_next,
            stat: dir_stat,
        };
    }
    SubagentDirScan {
        ids,
        next_offset,
        stat: dir_stat,
    }
}

fn scan_subagent_dir_slice(
    safe_dir: &Path,
    skip_offset: usize,
    entry_budget: usize,
    candidate_budget: usize,
    skip_id: &impl Fn(&str) -> bool,
) -> (Vec<String>, usize, bool) {
    let Ok(entries) = fs::read_dir(safe_dir) else {
        return (Vec::new(), 0, false);
    };
    let mut ids = Vec::new();
    let mut inspected = 0usize;
    let mut saw_any_after_skip = false;
    let mut reached_end = true;

    for (idx, entry) in entries.enumerate() {
        if idx < skip_offset {
            continue;
        }
        saw_any_after_skip = true;
        if inspected >= entry_budget || ids.len() >= candidate_budget {
            reached_end = false;
            break;
        }
        inspected = inspected.saturating_add(1);
        let Ok(entry) = entry else {
            continue;
        };
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        if !is_valid_conversation_id(stem) || skip_id(stem) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        ids.push(stem.to_owned());
    }

    let next_offset = if reached_end {
        0
    } else {
        skip_offset.saturating_add(inspected)
    };
    (ids, next_offset, saw_any_after_skip)
}

/// Lists all valid child conversation IDs from `<root>/<parentId>/.system_generated/subagents/*.json`.
///
/// Used in tests; both resume seeding and steady-state polling use [`list_subagent_ids_bounded`].
#[cfg(all(test, unix))]
pub(crate) fn list_subagent_ids(root: &Path, parent_id: &str) -> Vec<String> {
    let Some(canonical) = CanonicalRoot::resolve(root) else {
        return Vec::new();
    };
    let Some(dir) = subagents_dir(root, parent_id) else {
        return Vec::new();
    };
    let Some((safe_dir, _dir_handle)) = verify_safe_dir(&canonical, &dir) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&safe_dir) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        if is_valid_conversation_id(stem) {
            ids.push(stem.to_owned());
        }
    }
    ids.sort();
    ids
}

fn read_bounded_handle(file: File, max_bytes: usize) -> Option<String> {
    let limit = u64::try_from(max_bytes).ok()?.saturating_add(1);
    let mut buf = Vec::new();
    let mut reader = file.take(limit);
    if io::Read::read_to_end(&mut reader, &mut buf).is_err() || buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// Reads a bounded UTF-8 file after opening it through the verified handle beneath `root`.
///
/// Returns `None` if the file is missing, unsafe, invalid UTF-8, or exceeds `max_bytes`.
pub(crate) fn read_bounded_file_under_root(
    root: &CanonicalRoot,
    path: &Path,
    max_bytes: usize,
) -> Option<String> {
    let file = open_safe_regular_file(root, path)?;
    read_bounded_handle(file, max_bytes)
}

/// Reads a bounded UTF-8 file only if its [`FileStat`] differs from `cached` (or cannot be cached).
pub(crate) fn read_bounded_file_if_changed(
    root: &CanonicalRoot,
    path: &Path,
    max_bytes: usize,
    cached: Option<FileStat>,
) -> ReadIfChanged {
    let Some((file, meta)) = open_safe_regular_file_with_metadata(root, path) else {
        return ReadIfChanged::Missing;
    };
    let stat = FileStat::from_metadata(&meta, SystemTime::now());
    if let (Some(prev), Some(curr)) = (cached, stat)
        && prev == curr
    {
        return ReadIfChanged::Unchanged;
    }
    match read_bounded_handle(file, max_bytes) {
        Some(content) => ReadIfChanged::Changed { content, stat },
        None => ReadIfChanged::Missing,
    }
}

/// Reads a bounded UTF-8 file after opening it through the verified handle beneath `root`.
///
/// Returns `None` if the file is missing, unsafe, invalid UTF-8, or exceeds `max_bytes`.
#[cfg(all(test, unix))]
pub(crate) fn read_bounded_file(root: &Path, path: &Path, max_bytes: usize) -> Option<String> {
    let canonical = CanonicalRoot::resolve(root)?;
    read_bounded_file_under_root(&canonical, path, max_bytes)
}
