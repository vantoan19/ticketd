//! Reading a background task's log for the log tab: the text ticketd stored (`rpc`), or,
//! for a Claude Code task that ended, the one file the harness named as its log (`file`).
//!
//! The file is the only thing here that touches the person's disk, and its path came from
//! a harness. So it is read only from the exact path recorded on the task's own row, never
//! from anything the interface sends, and then only as a bounded read of a regular file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path};

use serde::Serialize;
use ticketd_core::{BACKGROUND_TASK_OUTPUT_LIMIT, BackgroundTaskState, ChatBackgroundTask};

/// Bytes one read returns at most: the tail the core keeps for a stored log.
const READ_LIMIT: u64 = BACKGROUND_TASK_OUTPUT_LIMIT as u64;

/// One read of a task's log. `offset` and `next_offset` are byte offsets into the whole log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskOutput {
    pub text: String,
    pub offset: u64,
    pub next_offset: u64,
    pub size: u64,
    /// Earlier text than what the reader asked for was dropped to stay in bounds.
    pub truncated: bool,
    /// The task ended and `next_offset` is the end of the log.
    pub complete: bool,
}

impl TaskOutput {
    /// No output, for a task that has none yet (or never will).
    pub fn empty(ended: bool) -> Self {
        Self {
            text: String::new(),
            offset: 0,
            next_offset: 0,
            size: 0,
            truncated: false,
            complete: ended,
        }
    }
}

/// Where a task's log is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The text ticketd stored from the harness's stream.
    Rpc,
    /// The file the harness named, read bounded after the task ended.
    File,
    None,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Self::Rpc => "rpc",
            Self::File => "file",
            Self::None => "none",
        }
    }
}

/// Which source a task's log has, and whether there is anything to show now.
pub fn source(task: &ChatBackgroundTask, harness: &str) -> (Source, bool) {
    let support = ticketd_core::harnesses::descriptor(harness).map(|d| d.background_tasks);
    let running = task.state == BackgroundTaskState::Running;
    let file = support.is_some_and(|support| support.supported && support.output_file)
        && !running
        && task.output_file.is_some();
    if file {
        return (Source::File, true);
    }
    if !task.output_preview.is_empty() {
        return (Source::Rpc, true);
    }
    // Nothing yet, but a running task whose harness streams its output will have some.
    let streams = support.is_some_and(|support| support.supported && support.stream_output);
    if running && streams {
        (Source::Rpc, false)
    } else {
        (Source::None, false)
    }
}

/// A slice of the text ticketd stored: the retained tail of the log from `offset` on.
pub fn stored(task: &ChatBackgroundTask, offset: Option<u64>) -> TaskOutput {
    let preview = task.output_preview.as_str();
    let length = preview.len() as u64;
    let start = task.output_bytes().saturating_sub(length);
    let end = start + length;
    let wanted = offset.unwrap_or(0);
    let served = wanted.clamp(start, end);
    // Never begin inside a character: the stored text is whole, so move on to the next one.
    let mut at = (served - start) as usize;
    while at < preview.len() && !preview.is_char_boundary(at) {
        at += 1;
    }
    TaskOutput {
        text: preview[at..].to_owned(),
        offset: start + at as u64,
        next_offset: end,
        size: end,
        truncated: wanted < start,
        complete: task.state != BackgroundTaskState::Running,
    }
}

/// Why a log file was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// The task has no recorded path, or it is not one we read.
    NotReadable,
    /// The file could not be opened or read.
    Unreadable,
}

impl FileError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::NotReadable => "This task's log is not a file ticketd can read.",
            Self::Unreadable => "This task's log could not be read.",
        }
    }
}

/// Reads the tail of `recorded`, the exact path the harness named for a task that ended.
///
/// Only an absolute path with no `..` is read, opened read-only without following a
/// symlink at the end and without waiting on a pipe, and only if what was opened is a
/// regular file (checked on the open handle, so it cannot change in between). A file that
/// is gone reads as an empty, finished log. At most [`READ_LIMIT`] bytes are returned per
/// read, taken from the end of a larger file, and the text is cut on UTF-8 boundaries.
pub fn from_file(recorded: Option<&str>, offset: Option<u64>) -> Result<TaskOutput, FileError> {
    let path = Path::new(recorded.ok_or(FileError::NotReadable)?);
    // `Path` drops a `.` between names, so the text is checked as well.
    let plain = path.is_absolute()
        && !recorded.is_some_and(|text| text.split(['/', '\\']).any(|part| part == "."))
        && path
            .components()
            .all(|part| !matches!(part, Component::ParentDir | Component::CurDir));
    if !plain {
        return Err(FileError::NotReadable);
    }
    let mut file = match open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(TaskOutput::empty(true));
        }
        Err(_) => return Err(FileError::NotReadable),
    };
    let metadata = file.metadata().map_err(|_| FileError::Unreadable)?;
    if !metadata.is_file() {
        return Err(FileError::NotReadable);
    }
    let size = metadata.len();
    let start = size.saturating_sub(READ_LIMIT);
    let wanted = offset.unwrap_or(0);
    let served = wanted.clamp(start, size);
    file.seek(SeekFrom::Start(served))
        .map_err(|_| FileError::Unreadable)?;
    let mut bytes = Vec::new();
    file.take(READ_LIMIT)
        .read_to_end(&mut bytes)
        .map_err(|_| FileError::Unreadable)?;
    // The first byte may be inside a character (a tail cut, or an offset the reader kept).
    let skipped = bytes
        .iter()
        .take(3)
        .take_while(|byte| *byte & 0xC0 == 0x80)
        .count()
        .min(if served == 0 { 0 } else { 3 });
    // The window always reaches the end of the file (it starts at most one cap before
    // it), so no character is cut by its end.
    let end = bytes.len();
    Ok(TaskOutput {
        text: String::from_utf8_lossy(&bytes[skipped..end]).into_owned(),
        offset: served + skipped as u64,
        next_offset: served + end as u64,
        size,
        truncated: wanted < start,
        complete: served + end as u64 >= size,
    })
}

#[cfg(unix)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NOFOLLOW: a symlink at the end is refused. O_NONBLOCK: opening a pipe does not wait
    // for a writer (it is then refused as not a regular file).
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(windows)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_OPEN_REPARSE_POINT opens a link itself instead of its target, so the
    // regular-file check on the handle refuses it, with no gap between check and open.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn open(path: &Path) -> std::io::Result<File> {
    // No no-follow open here: refuse a link first, then check the opened handle.
    if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(std::io::Error::other("a link"));
    }
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticketd_core::{BackgroundTaskKind, BackgroundTaskState};

    fn task(state: BackgroundTaskState, preview: &str, bytes: u64) -> ChatBackgroundTask {
        ChatBackgroundTask {
            id: "bt-1".into(),
            native_id: "t1".into(),
            run_id: None,
            kind: BackgroundTaskKind::Command,
            owner: None,
            tool_id: None,
            turn_id: None,
            state,
            stopped_by: None,
            stop_reason: None,
            title: Some("run".into()),
            command: None,
            summary: None,
            output_file: None,
            output_preview: preview.into(),
            detail: None,
            exit_code: None,
            payload: format!("{{\"output_bytes\":{bytes}}}"),
            position: 1,
            started_at: "2026-12-05T10:00:00Z".into(),
            ended_at: None,
            updated_at: "2026-12-05T10:00:00Z".into(),
        }
    }

    fn read(path: &Path, offset: Option<u64>) -> Result<TaskOutput, FileError> {
        from_file(path.to_str(), offset)
    }

    #[test]
    fn a_stored_log_is_served_from_the_offset_and_pages_to_its_end() {
        let running = task(BackgroundTaskState::Running, "ok\nmore\n", 8);
        let first = stored(&running, None);
        assert_eq!(
            (
                first.text.as_str(),
                first.offset,
                first.next_offset,
                first.size
            ),
            ("ok\nmore\n", 0, 8, 8)
        );
        assert!(!first.complete && !first.truncated);
        let next = stored(&running, Some(first.next_offset));
        assert_eq!(
            (next.text.as_str(), next.offset, next.next_offset),
            ("", 8, 8)
        );
        let middle = stored(&running, Some(3));
        assert_eq!((middle.text.as_str(), middle.offset), ("more\n", 3));
        let ended = stored(&task(BackgroundTaskState::Completed, "ok\n", 3), Some(3));
        assert!(ended.complete && ended.text.is_empty());
    }

    #[test]
    fn a_stored_log_that_dropped_its_start_says_so_and_never_starts_mid_character() {
        // 10 bytes were written; the last 5 are kept: "é" is two bytes.
        let dropped = task(BackgroundTaskState::Running, "éabc", 9);
        let all = stored(&dropped, Some(0));
        assert_eq!(
            (all.text.as_str(), all.offset, all.truncated),
            ("éabc", 4, true)
        );
        let inside = stored(&dropped, Some(5));
        assert_eq!((inside.text.as_str(), inside.offset), ("abc", 6));
        let later = stored(&dropped, Some(6));
        assert!(!later.truncated);
    }

    #[test]
    fn a_recorded_file_is_read_whole_with_its_size_and_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b1.output");
        std::fs::write(&path, "line 1\nline 2\n").unwrap();
        let output = read(&path, None).unwrap();
        assert_eq!(
            output,
            TaskOutput {
                text: "line 1\nline 2\n".into(),
                offset: 0,
                next_offset: 14,
                size: 14,
                truncated: false,
                complete: true,
            }
        );
        let paged = read(&path, Some(7)).unwrap();
        assert_eq!(
            (paged.text.as_str(), paged.offset, paged.next_offset),
            ("line 2\n", 7, 14)
        );
        let past = read(&path, Some(999)).unwrap();
        assert_eq!(
            (past.text.as_str(), past.next_offset, past.complete),
            ("", 14, true)
        );
    }

    #[test]
    fn a_missing_file_is_an_empty_finished_log() {
        let dir = tempfile::tempdir().unwrap();
        let output = read(&dir.path().join("gone.output"), None).unwrap();
        assert_eq!(output, TaskOutput::empty(true));
    }

    #[test]
    fn only_an_absolute_path_without_dots_is_read() {
        assert_eq!(from_file(None, None), Err(FileError::NotReadable));
        assert_eq!(
            from_file(Some("tasks/b1.output"), None),
            Err(FileError::NotReadable)
        );
        assert_eq!(from_file(Some(""), None), Err(FileError::NotReadable));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("secret"), "x").unwrap();
        let escaped = format!("{}/tasks/../secret", dir.path().display());
        assert_eq!(from_file(Some(&escaped), None), Err(FileError::NotReadable));
        let dotted = format!("{}/./secret", dir.path().display());
        assert_eq!(from_file(Some(&dotted), None), Err(FileError::NotReadable));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_refused_even_when_it_points_at_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("secret");
        std::fs::write(&target, "do not read").unwrap();
        let link = dir.path().join("b1.output");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(read(&link, None), Err(FileError::NotReadable));
        // A dangling link is refused too, not read as a missing file.
        let dangling = dir.path().join("b2.output");
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &dangling).unwrap();
        assert_eq!(read(&dangling, None), Err(FileError::NotReadable));
    }

    #[test]
    fn a_directory_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path(), None), Err(FileError::NotReadable));
    }

    #[cfg(unix)]
    #[test]
    fn a_device_and_a_pipe_are_refused_without_waiting() {
        assert_eq!(
            read(Path::new("/dev/null"), None),
            Err(FileError::NotReadable)
        );
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        assert_eq!(read(&fifo, None), Err(FileError::NotReadable));
    }

    #[test]
    fn a_large_file_serves_its_tail_on_a_character_boundary_and_pages_forward() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.output");
        // Two-byte characters, so the tail's first byte lands inside one.
        let text = format!("{}z", "é".repeat(READ_LIMIT as usize / 2 + 1001));
        std::fs::write(&path, &text).unwrap();
        let size = text.len() as u64;
        let first = read(&path, None).unwrap();
        assert!(first.truncated);
        assert_eq!(first.size, size);
        assert!(first.text.len() as u64 <= READ_LIMIT);
        assert!(first.text.ends_with("éz") && first.text.starts_with('é'));
        assert_eq!(
            first.offset,
            size - READ_LIMIT + 1,
            "skipped the half character"
        );
        assert_eq!(first.next_offset, size);
        assert!(first.complete);
        // The reader that asks again from its own end gets nothing new and no truncation.
        let again = read(&path, Some(first.next_offset)).unwrap();
        assert!(!again.truncated && again.text.is_empty());
    }

    #[test]
    fn the_source_is_the_file_only_for_an_ended_claude_task_with_a_recorded_path() {
        let mut claude = task(BackgroundTaskState::Completed, "", 0);
        claude.output_file = Some("/tmp/x.output".into());
        assert_eq!(source(&claude, "claude-code"), (Source::File, true));
        // Running: the polled output, even when a path is known.
        claude.state = BackgroundTaskState::Running;
        assert_eq!(source(&claude, "claude-code"), (Source::Rpc, false));
        claude.output_preview = "hi".into();
        assert_eq!(source(&claude, "claude-code"), (Source::Rpc, true));
        // Codex records no file: stored text, or none.
        let mut codex = task(BackgroundTaskState::Completed, "", 0);
        codex.output_file = Some("/tmp/x.output".into());
        assert_eq!(source(&codex, "codex"), (Source::None, false));
        codex.output_preview = "done".into();
        assert_eq!(source(&codex, "codex"), (Source::Rpc, true));
    }
}
