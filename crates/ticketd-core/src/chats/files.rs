//! Reads files named in a Chat through its own execution-folder boundary.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

use base64::{Engine, engine::general_purpose::STANDARD};

use crate::{Error, Workspace, attachment_previews, managed_worktrees::FileIdentity};

use super::invalid;

pub(super) const LOCAL_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

struct ScopedPath {
    root: PathBuf,
    path: PathBuf,
}

impl ScopedPath {
    fn new(folder: &Path, path: &Path, allow_missing: bool) -> Result<Self, Error> {
        let outside = || invalid("That file is outside the Chat's folder.");
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return Err(outside());
        }
        let root = folder.canonicalize()?;
        let candidate = folder.join(path);
        let requested = candidate
            .strip_prefix(folder)
            .or_else(|_| candidate.strip_prefix(&root))
            .map_err(|_| outside())?;
        let resolved = if allow_missing {
            canonical_path_for_diff(&candidate)?
        } else {
            candidate.canonicalize()?
        };
        let path = resolved.strip_prefix(&root).map_err(|_| outside())?;
        if path.as_os_str().is_empty() {
            return Err(invalid("Choose a file inside the Chat's folder."));
        }
        let path = if allow_missing {
            // Git and captured patches name the requested file, not a link's target.
            // Keep its lexical identity and refuse aliases that a text diff cannot show.
            refuse_symlink(&root, requested)?;
            requested.to_owned()
        } else {
            path.to_owned()
        };
        Ok(Self { root, path })
    }

    fn read(&self, limit: u64) -> Result<Vec<u8>, Error> {
        let file = open_regular(&self.root.join(&self.path))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(invalid("Choose an ordinary file inside the Chat's folder."));
        }
        if metadata.len() > limit {
            return Err(invalid("This file is too large to preview."));
        }
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(invalid("This file is too large to preview."));
        }
        Ok(bytes)
    }
}

fn refuse_symlink(root: &Path, requested: &Path) -> Result<(), Error> {
    let mut current = root.to_path_buf();
    for component in requested.components() {
        current.push(component.as_os_str());
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.into()),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(invalid("Cannot show a diff for a symbolic link."));
            }
        }
        if metadata.is_symlink() {
            return Err(invalid("Cannot show a diff for a symbolic link."));
        }
    }
    Ok(())
}

/// A tracked file and its parent directories may already be deleted. Resolve the
/// nearest existing ancestor, while treating a dangling link as an error.
fn canonical_path_for_diff(candidate: &Path) -> Result<PathBuf, Error> {
    let mut path = candidate;
    let mut missing = Vec::new();
    loop {
        match path.canonicalize() {
            Ok(mut resolved) => {
                resolved.extend(missing.into_iter().rev());
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::symlink_metadata(path) {
                    Err(metadata) if metadata.kind() == io::ErrorKind::NotFound => {}
                    _ => return Err(error.into()),
                }
                let Some((parent, name)) = path.parent().zip(path.file_name()) else {
                    return Err(error.into());
                };
                missing.push(name);
                path = parent;
            }
            Err(error) => return Err(error.into()),
        }
    }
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
fn open_directories(path: &Path) -> io::Result<Vec<File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const REPARSE: u32 = 0x400;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const SHARE_READ_WRITE: u32 = 3;
    let mut directories = Vec::new();
    let mut prefix = PathBuf::new();
    for part in path.components() {
        prefix.push(part.as_os_str());
        if matches!(part, Component::Normal(_)) {
            let directory = File::options()
                .access_mode(0)
                .share_mode(SHARE_READ_WRITE)
                .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
                .open(&prefix)?;
            let info = directory.metadata()?;
            if !info.is_dir() || info.file_attributes() & REPARSE != 0 {
                return Err(io::Error::other("expected an ordinary directory"));
            }
            // No delete sharing while opening descendants, so these directories
            // cannot be exchanged for a reparse point during the open.
            directories.push(directory);
        }
    }
    Ok(directories)
}

#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[cfg(windows)]
pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    open_regular_with_sharing(path, 3)
}

#[cfg(windows)]
pub(super) fn open_selected_file(path: &Path) -> io::Result<File> {
    // Permit renaming the selected file while the drop holds its original handle.
    open_regular_with_sharing(path, 7)
}

#[cfg(windows)]
fn open_regular_with_sharing(path: &Path, share_mode: u32) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const REPARSE: u32 = 0x400;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent folder"))?;
    let _directories = open_directories(parent)?;
    let file = File::options()
        .read(true)
        .share_mode(share_mode)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_attributes() & REPARSE != 0 {
        return Err(io::Error::other("expected an ordinary file"));
    }
    Ok(file)
}

/// The bytes of an ordinary file inside a Chat's folder.
pub(super) fn read_in_folder(folder: &Path, path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    ScopedPath::new(folder, path, false)?.read(limit)
}

impl Workspace {
    /// A passive image by header, bounded independently of the workspace upload limit.
    pub fn chat_read_local_image(&self, chat_id: &str, path: &Path) -> Result<String, Error> {
        let chat = self.chat(chat_id)?;
        let scoped = ScopedPath::new(Path::new(&chat.execution_folder), path, false)?;
        let bytes = scoped.read(LOCAL_IMAGE_BYTES)?;
        let media = attachment_previews::classify(&bytes[..bytes.len().min(16)])
            .filter(|media| media.starts_with("image/"))
            .ok_or_else(|| invalid("This file is not a supported image."))?;
        Ok(format!("data:{media};base64,{}", STANDARD.encode(bytes)))
    }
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
    Added(String),
    Deleted(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatFileDiff {
    pub path: String,
    pub binary: bool,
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
        let scoped = ScopedPath::new(folder, path, true)?;
        let name = scoped
            .path
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| invalid("The file path is not valid Unicode."))?
            .join("/");
        let mut matching = patches.iter().filter(|patch| {
            ScopedPath::new(folder, Path::new(&patch.path), true)
                .is_ok_and(|other| other.path == scoped.path)
        });
        // Several different patches for the same file are not a single report diff.
        if let Some(patch) = matching.next()
            && matching.all(|other| other.change == patch.change)
        {
            match &patch.change {
                ChatPatch::Unified(patch) => {
                    let diff = read_patch(&name, patch)?;
                    if diff.binary || !diff.hunks.is_empty() {
                        return Ok(diff);
                    }
                }
                ChatPatch::Added(after) => {
                    return diff_bytes(&name, None, Some(after.as_bytes()));
                }
                ChatPatch::Deleted(before) => {
                    return diff_bytes(&name, Some(before.as_bytes()), None);
                }
            }
        }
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
        let directories = open_directories(root)?;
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

fn read_git(root: &Path) -> Command {
    let mut git = crate::managed_worktrees::git_command(root);
    git.env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("LC_ALL", "C");
    git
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
    let context = read_git(root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()?;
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
    let tree = read_git(root)
        .args([
            "--literal-pathspecs",
            "ls-tree",
            "-l",
            "-z",
            "HEAD",
            "--",
            name,
        ])
        .output()?;
    if !tree.status.success() {
        let reason = String::from_utf8_lossy(&tree.stderr);
        if reason.starts_with("fatal: Not a valid object name HEAD") {
            let head = read_git(root)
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
    let mut child = read_git(root)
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
    Ok(HeadFile::Tracked(bytes))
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
    let output = read_git(copies.path())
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
            baseline_missing: false,
            change: None,
            hunks: Vec::new(),
        },
    };
    diff.change = match (before, after) {
        (None, Some(_)) => Some(ChatFileDiffKind::Added),
        (Some(_), None) => Some(ChatFileDiffKind::Deleted),
        _ => None,
    };
    Ok(diff)
}

fn read_patch(name: &str, patch: &str) -> Result<ChatFileDiff, Error> {
    if patch.len() > DIFF_PATCH_BYTES {
        return Err(invalid("This patch is too large to preview."));
    }
    let mut result = ChatFileDiff {
        path: name.to_owned(),
        binary: false,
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
