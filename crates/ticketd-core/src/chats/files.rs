//! Reads files named in a Chat through its own execution-folder boundary.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};

use crate::{Error, Workspace, attachment_previews};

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
        if !candidate.starts_with(folder) && !candidate.starts_with(&root) {
            return Err(outside());
        }
        let resolved = match candidate.canonicalize() {
            Ok(resolved) => resolved,
            // A diff may describe a deleted file. The remaining parent must still
            // resolve inside the Chat, and a dangling link is not a deletion.
            Err(error) if allow_missing && error.kind() == io::ErrorKind::NotFound => {
                let parent = candidate.parent().ok_or_else(outside)?;
                let name = candidate.file_name().ok_or_else(outside)?;
                match fs::symlink_metadata(&candidate) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    _ => return Err(outside()),
                }
                parent.canonicalize()?.join(name)
            }
            Err(error) => return Err(error.into()),
        };
        let path = resolved.strip_prefix(&root).map_err(|_| outside())?;
        if path.as_os_str().is_empty() {
            return Err(invalid("Choose a file inside the Chat's folder."));
        }
        Ok(Self {
            root,
            path: path.to_owned(),
        })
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

/// Open each canonical directory by its own handle so a concurrent replacement with
/// a symlink cannot redirect a preview after its path was checked.
#[cfg(unix)]
fn open_regular(path: &Path) -> io::Result<File> {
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

#[cfg(windows)]
fn open_regular(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    const REPARSE: u32 = 0x400;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const SHARE_READ_WRITE: u32 = 3;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent folder"))?;
    let mut directories = Vec::new();
    let mut prefix = PathBuf::new();
    for part in parent.components() {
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
    let file = File::options()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_attributes() & REPARSE != 0 {
        return Err(io::Error::other("expected an ordinary file"));
    }
    Ok(file)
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

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatFileDiff {
    pub path: String,
    pub binary: bool,
    pub hunks: Vec<ChatDiffHunk>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatDiffHunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub lines: Vec<ChatDiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatDiffLine {
    pub kind: ChatDiffLineKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDiffLineKind {
    Context,
    Add,
    Remove,
}

impl Workspace {
    /// A bounded unified diff for one file. An exact Codex or Antigravity Step patch
    /// takes priority when one is recorded; otherwise compare the current file to HEAD.
    pub fn chat_file_diff(
        &self,
        chat_id: &str,
        path: &Path,
        tool_id: Option<&str>,
    ) -> Result<ChatFileDiff, Error> {
        let chat = self.chat(chat_id)?;
        let folder = Path::new(&chat.execution_folder);
        let scoped = ScopedPath::new(folder, path, true)?;
        let name = scoped
            .path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if let Some(tool_id) = tool_id {
            let Some(super::ChatItem::Tool(tool)) = self.chat_history_item(chat_id, tool_id)?
            else {
                return Err(invalid("This step could not be found in the Chat."));
            };
            if let Some(diff) = recorded_diff(&chat.harness, folder, &scoped, &name, &tool)? {
                return Ok(diff);
            }
        }
        let current = match scoped.read(DIFF_FILE_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(Error::Directory(error)) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let before = head_file(&scoped.root, &name)?;
        if current.is_none() && before.is_none() {
            return Err(invalid("This file is no longer in the Chat's folder."));
        }
        diff_bytes(&name, before.as_deref(), current.as_deref())
    }
}

fn recorded_diff(
    harness: &str,
    folder: &Path,
    scoped: &ScopedPath,
    name: &str,
    tool: &super::ChatTool,
) -> Result<Option<ChatFileDiff>, Error> {
    if tool.state != super::ChatToolState::Completed {
        return Ok(None);
    }
    let Ok(input) = serde_json::from_str::<serde_json::Value>(&tool.input) else {
        return Ok(None);
    };
    let matches_path = |path: Option<&str>| {
        path.and_then(|path| ScopedPath::new(folder, Path::new(path), true).ok())
            .is_some_and(|other| other.path == scoped.path)
    };
    match harness {
        "claude-code"
            if matches_path(
                input
                    .pointer("/ticketd_patch/path")
                    .and_then(serde_json::Value::as_str),
            ) =>
        {
            if let Some(patch) = input
                .pointer("/ticketd_patch/diff")
                .and_then(serde_json::Value::as_str)
            {
                let parsed = read_patch(name, patch);
                if parsed.binary || !parsed.hunks.is_empty() {
                    return Ok(Some(parsed));
                }
            }
        }
        "codex" if input["type"] == "fileChange" => {
            for change in input["changes"].as_array().into_iter().flatten() {
                if !matches_path(change["path"].as_str()) {
                    continue;
                }
                if let Some(patch) = change["diff"].as_str() {
                    let parsed = read_patch(name, patch);
                    if parsed.binary || !parsed.hunks.is_empty() {
                        return Ok(Some(parsed));
                    }
                    let kind = change["kind"]["type"].as_str().or(change["kind"].as_str());
                    match kind {
                        Some("add") => {
                            return diff_bytes(name, None, Some(patch.as_bytes())).map(Some);
                        }
                        Some("delete") => {
                            return diff_bytes(name, Some(patch.as_bytes()), None).map(Some);
                        }
                        _ => {}
                    }
                }
            }
        }
        "antigravity" => {
            for change in input["content"].as_array().into_iter().flatten() {
                if change["type"] != "diff" || !matches_path(change["path"].as_str()) {
                    continue;
                }
                let before = change["oldText"].as_str().map(str::as_bytes);
                let after = change["newText"].as_str().map(str::as_bytes);
                if before.is_some() || after.is_some() {
                    return diff_bytes(name, before, after).map(Some);
                }
            }
        }
        _ => {}
    }
    Ok(None)
}

fn head_file(root: &Path, name: &str) -> Result<Option<Vec<u8>>, Error> {
    use crate::managed_worktrees::git_command;

    // Read Git objects, never git-diff's working tree input. This keeps existing
    // checkout attributes, filters and custom diff commands out of the byte read.
    let tree = git_command(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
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
    if !tree.status.success() || tree.stdout.is_empty() {
        // A scratch folder, new repository, or untracked file has no HEAD version.
        return Ok(None);
    }
    let record = String::from_utf8_lossy(&tree.stdout);
    let Some((header, _)) = record.split_once('\t') else {
        return Err(invalid("Git did not return the file's HEAD version."));
    };
    let mut fields = header.split_whitespace();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some("100644" | "100755"), Some("blob"), Some(object), Some(size))
            if size
                .parse::<u64>()
                .is_ok_and(|size| size <= DIFF_FILE_BYTES) =>
        {
            let bytes = git_command(root)
                .args(["cat-file", "blob", object])
                .output()?;
            if !bytes.status.success() || bytes.stdout.len() as u64 > DIFF_FILE_BYTES {
                return Err(invalid("Git could not read a bounded copy of the file."));
            }
            Ok(Some(bytes.stdout))
        }
        (Some("100644" | "100755"), Some("blob"), _, _) => {
            Err(invalid("The original file is too large to diff."))
        }
        _ => Err(invalid("The original path is not an ordinary file.")),
    }
}

fn diff_bytes(
    name: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<ChatFileDiff, Error> {
    use crate::managed_worktrees::git_command;

    if before
        .into_iter()
        .chain(after)
        .any(|bytes| bytes.len() as u64 > DIFF_FILE_BYTES)
    {
        return Err(invalid("This file is too large to diff."));
    }
    if before == after {
        return Ok(read_patch(name, ""));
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
    let output = git_command(copies.path())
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
            "--",
            before_path,
            after_path,
        ])
        .output()?;
    if !matches!(output.status.code(), Some(0 | 1)) {
        return Err(invalid("Git could not compare this file."));
    }
    Ok(read_patch(name, &String::from_utf8_lossy(&output.stdout)))
}

fn read_patch(name: &str, patch: &str) -> ChatFileDiff {
    let mut result = ChatFileDiff {
        path: name.to_owned(),
        binary: false,
        hunks: Vec::new(),
    };
    for line in patch.lines() {
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            result.binary = true;
        } else if let Some(hunk) = hunk_header(line) {
            result.hunks.push(hunk);
        } else if let Some(hunk) = result.hunks.last_mut() {
            let (kind, text) = match line.as_bytes().first() {
                Some(b' ') => (ChatDiffLineKind::Context, &line[1..]),
                Some(b'+') => (ChatDiffLineKind::Add, &line[1..]),
                Some(b'-') => (ChatDiffLineKind::Remove, &line[1..]),
                _ => continue,
            };
            hunk.lines.push(ChatDiffLine {
                kind,
                text: text.to_owned(),
            });
        }
    }
    result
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
