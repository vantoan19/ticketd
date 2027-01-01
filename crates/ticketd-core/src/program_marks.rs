//! Marks beside the files ticketd owns that say a program it started may still run.
//!
//! A mark is reserved before the spawn, filled in right after and removed when the exit
//! is confirmed. What is left after a crash or a lost connection is evidence: a program
//! counts as gone only when the mark proves it. Anything unknown may be live.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension};
use uuid::Uuid;

use crate::{Error, Workspace};

const PROGRAM: &str = "program-";

/// One program's marks: the same name in every folder that has to know about it.
#[derive(Debug)]
pub struct ProgramMark {
    id: Uuid,
    markers: Vec<PathBuf>,
}

impl ProgramMark {
    /// Writes a conservative, empty marker in every folder before the program is spawned.
    pub(crate) fn reserve<'a>(
        directories: impl Iterator<Item = &'a Path>,
        prefix: &str,
    ) -> io::Result<Self> {
        let id = Uuid::new_v4();
        let mut mark = Self {
            id,
            markers: Vec::new(),
        };
        for marker in marker_paths(directories, prefix, id) {
            if let Err(cause) = File::options().write(true).create_new(true).open(&marker) {
                mark.confirm_exit();
                return Err(cause);
            }
            mark.markers.push(marker);
        }
        Ok(mark)
    }

    /// Stable identifier embedded in this program's marker filename.
    pub(crate) fn id(&self) -> Uuid {
        self.id
    }

    /// Replaces each marker's content at once, so a torn write is never read as a record.
    pub(crate) fn publish(&self, content: &[u8]) -> io::Result<()> {
        for path in &self.markers {
            let temporary = path.with_file_name(format!(".pid-{}", Uuid::new_v4()));
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            let written = file.write_all(content);
            drop(file);
            if let Err(cause) = written.and_then(|()| fs::rename(&temporary, path)) {
                let _ = fs::remove_file(temporary);
                return Err(cause);
            }
        }
        Ok(())
    }

    /// Records the process group the program is about to join. Windows has no use for it:
    /// there the mark already names the ticketd process whose Job holds the program.
    pub fn record_group(&self, group: Option<u32>) -> io::Result<()> {
        #[cfg(unix)]
        {
            let group = group
                .filter(|group| *group != 0)
                .ok_or_else(|| io::Error::other("the program has no process group"))?;
            self.publish(&group.to_le_bytes())
        }
        #[cfg(not(unix))]
        {
            let _ = group;
            Ok(())
        }
    }

    /// Removes the markers only after the program exited or its spawn was refused.
    pub fn confirm_exit(self) {
        for marker in &self.markers {
            let _ = fs::remove_file(marker);
        }
    }
}

pub(crate) fn marker_paths<'a>(
    directories: impl Iterator<Item = &'a Path>,
    prefix: &str,
    id: Uuid,
) -> impl Iterator<Item = PathBuf> {
    let mut name = format!("{prefix}{id}");
    if let Some(boot) = boot_session() {
        name.push_str(&format!(".{}.{}", boot.machine, boot.id.simple()));
    }
    directories.map(move |directory| directory.join(&name))
}

/// Whether the marker named `name` (without its prefix) proves its program is gone.
/// `recorded_is_gone` judges the content, when the boot alone doesn't settle it.
pub(crate) fn mark_is_gone(
    name: &str,
    boot: Option<&BootSession>,
    read: impl FnOnce() -> io::Result<Vec<u8>>,
    recorded_is_gone: impl FnOnce(&[u8]) -> bool,
) -> io::Result<bool> {
    if let Some((id, stamp)) = name.split_once('.') {
        let Some((machine, session)) = stamp.split_once('.') else {
            return Ok(false);
        };
        if Uuid::parse_str(id).is_err() || session.len() != 32 {
            return Ok(false);
        }
        let (Some(boot), Ok(session)) = (boot, Uuid::parse_str(session)) else {
            return Ok(false);
        };
        // A process on another host cannot be checked here. A different boot
        // of this host rules out survival even without a published PID.
        if boot.machine != machine {
            return Ok(false);
        }
        if boot.id != session {
            return Ok(true);
        }
    }
    Ok(recorded_is_gone(&read()?))
}

pub(crate) struct BootSession {
    pub(crate) machine: String,
    pub(crate) id: Uuid,
}

pub(crate) fn boot_session() -> Option<&'static BootSession> {
    static BOOT: std::sync::OnceLock<Option<BootSession>> = std::sync::OnceLock::new();
    BOOT.get_or_init(read_boot_session).as_ref()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl BootSession {
    fn new(machine: &str, boot: &str) -> Option<Self> {
        use sha2::{Digest, Sha256};
        let machine = Uuid::parse_str(machine.trim()).ok()?.simple();
        let id = Uuid::parse_str(boot.trim()).ok()?;
        Some(Self {
            machine: format!(
                "{:x}",
                Sha256::digest(format!("ticketd worktree process machine {machine}"))
            ),
            id,
        })
    }
}

#[cfg(target_os = "linux")]
fn read_boot_session() -> Option<BootSession> {
    BootSession::new(
        &fs::read_to_string("/etc/machine-id").ok()?,
        &fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?,
    )
}

#[cfg(target_os = "macos")]
fn read_boot_session() -> Option<BootSession> {
    fn read_tool(tool: &str, args: &[&str]) -> Option<String> {
        let result = std::process::Command::new(tool).args(args).output().ok()?;
        result
            .status
            .success()
            .then(|| String::from_utf8(result.stdout).ok())?
    }

    let properties = read_tool("/usr/sbin/ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"])?;
    let machine = properties.lines().find_map(|line| {
        line.trim()
            .strip_prefix("\"IOPlatformUUID\" = \"")?
            .strip_suffix('"')
    })?;
    let boot = read_tool("/usr/sbin/sysctl", &["-n", "kern.bootsessionuuid"])?;
    BootSession::new(machine, &boot)
}

// Keep unknown evidence on platforms without a verified OS boot-session ID.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read_boot_session() -> Option<BootSession> {
    None
}

#[cfg(unix)]
pub(crate) fn process_is_gone(pid: u32) -> bool {
    use rustix::process::{Pid, test_kill_process};
    i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .is_some_and(|pid| test_kill_process(pid) == Err(rustix::io::Errno::SRCH))
}

#[cfg(windows)]
pub(crate) fn process_is_gone(pid: u32) -> bool {
    matches!(process_start(pid), ProcessStart::Absent)
}

/// Whether no process is left in the group. A group of zombies answers "not permitted"
/// on macOS, which is not proof.
#[cfg(unix)]
fn group_is_gone(group: u32) -> bool {
    use rustix::process::{Pid, test_kill_process_group};
    i32::try_from(group)
        .ok()
        .and_then(Pid::from_raw)
        .is_some_and(|group| test_kill_process_group(group) == Err(rustix::io::Errno::SRCH))
}

#[cfg(windows)]
enum ProcessStart {
    Unknown,
    Absent,
    At(u64),
}

#[cfg(windows)]
fn process_start(pid: u32) -> ProcessStart {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    if pid == 0 {
        return ProcessStart::Unknown;
    }
    let current = Pid::from_u32(std::process::id());
    let target = Pid::from_u32(pid);
    let Ok(mut processes) = System::new() else {
        return ProcessStart::Unknown;
    };
    processes.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[current, target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    // An unavailable process snapshot is distinct from an absent process.
    if processes.process(current).is_none() {
        return ProcessStart::Unknown;
    }
    processes
        .process(target)
        .map_or(ProcessStart::Absent, |process| {
            ProcessStart::At(process.start_time())
        })
}

/// A Chat mark's content: the process group on Unix; on Windows ticketd's own process,
/// because the Job that holds the program closes with it.
#[cfg(unix)]
fn recorded_program_is_gone(content: &[u8]) -> bool {
    <[u8; 4]>::try_from(content)
        .map(u32::from_le_bytes)
        .is_ok_and(group_is_gone)
}

#[cfg(windows)]
fn recorded_program_is_gone(content: &[u8]) -> bool {
    let Some((pid, start)) = content.split_first_chunk::<4>() else {
        return false;
    };
    let Ok(start) = <[u8; 8]>::try_from(start).map(u64::from_le_bytes) else {
        return false;
    };
    match process_start(u32::from_le_bytes(*pid)) {
        ProcessStart::Unknown => false,
        ProcessStart::Absent => true,
        ProcessStart::At(now) => now != start,
    }
}

/// The marks of the programs one Chat's sessions started. They belong to this device
/// only: they stand beside the Workspace file, outside backups, exports and sync.
#[derive(Clone, Debug)]
pub struct ChatProgramMarks {
    directory: PathBuf,
}

impl ChatProgramMarks {
    /// Marks a program that is about to be spawned.
    pub fn reserve(&self) -> io::Result<ProgramMark> {
        fs::create_dir_all(&self.directory)?;
        #[cfg(windows)]
        {
            let ProcessStart::At(start) = process_start(std::process::id()) else {
                return Err(io::Error::other("could not read when ticketd started"));
            };
            let id = Uuid::new_v4();
            let mark = ProgramMark {
                id,
                markers: marker_paths(std::iter::once(self.directory.as_path()), PROGRAM, id)
                    .collect(),
            };
            // Written whole, so no crash leaves an empty mark that nothing could settle.
            let mut content = std::process::id().to_le_bytes().to_vec();
            content.extend_from_slice(&start.to_le_bytes());
            mark.publish(&content)?;
            Ok(mark)
        }
        #[cfg(not(windows))]
        {
            ProgramMark::reserve(std::iter::once(self.directory.as_path()), PROGRAM)
        }
    }

    /// Whether any program marked here may still be running. Marks proven gone are
    /// removed.
    pub fn may_be_live(&self) -> io::Result<bool> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(cause) => return Err(cause),
        };
        let mut live = false;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            // Unpublished writes, and what the system leaves in folders.
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Some(suffix) = name.to_str().and_then(|name| name.strip_prefix(PROGRAM)) else {
                live = true;
                continue;
            };
            let gone = entry.file_type()?.is_file()
                && match mark_is_gone(
                    suffix,
                    boot_session(),
                    || fs::read(entry.path()),
                    recorded_program_is_gone,
                ) {
                    Ok(gone) => gone,
                    // Removed while it was read: its program's exit was confirmed.
                    Err(cause) if cause.kind() == io::ErrorKind::NotFound => continue,
                    Err(_) => false,
                };
            if gone {
                match fs::remove_file(entry.path()) {
                    Err(cause) if cause.kind() != io::ErrorKind::NotFound => return Err(cause),
                    _ => {}
                }
            } else {
                live = true;
            }
        }
        Ok(live)
    }
}

/// The folder that holds every Chat's marks, beside the Workspace file.
fn marks_root(connection: &Connection) -> Result<PathBuf, Error> {
    let path = connection
        .path()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| io::Error::other("the Workspace has no file"))?;
    let mut root = crate::workspace_lock::resolve(Path::new(path))?.into_os_string();
    root.push(".chat-programs");
    Ok(PathBuf::from(root))
}

/// Removes the mark folders of Chats that no longer exist, once nothing marked in them
/// may still be live. A folder that can't be removed now is tried again next time.
pub(crate) fn forget_deleted_chats(connection: &Connection) -> Result<(), Error> {
    let entries = match fs::read_dir(marks_root(connection)?) {
        Ok(entries) => entries,
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(cause) => return Err(cause.into()),
    };
    let mut exists = connection.prepare("SELECT 1 FROM chats WHERE id = ?1")?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        // Only folders named as Chats are ours; anything else is left where it is.
        let Some(chat_id) = name.to_str().filter(|name| Uuid::parse_str(name).is_ok()) else {
            continue;
        };
        if exists
            .query_row([chat_id], |_| Ok(()))
            .optional()?
            .is_some()
        {
            continue;
        }
        let marks = ChatProgramMarks {
            directory: entry.path(),
        };
        if !marks.may_be_live()? {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

impl Workspace {
    /// Where the programs of this Chat's sessions are marked.
    pub fn chat_program_marks(&self, chat_id: &str) -> Result<ChatProgramMarks, Error> {
        // The ID names a folder.
        if Uuid::parse_str(chat_id).is_err() {
            return Err(io::Error::other("the Chat's ID is not one ticketd made").into());
        }
        Ok(ChatProgramMarks {
            directory: marks_root(&self.connection)?.join(chat_id),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Fixture setup and assertions.

    use super::*;
    use crate::NewChat;

    fn chat() -> (tempfile::TempDir, Workspace, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".to_owned(),
                    execution_folder: dir.path().to_str().unwrap().to_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        (dir, workspace, chat.id)
    }

    fn only_marker(marks: &ChatProgramMarks) -> PathBuf {
        fs::read_dir(&marks.directory)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path()
    }

    #[test]
    fn a_program_may_be_live_from_before_its_spawn_until_its_exit_is_confirmed() {
        let (_dir, workspace, chat_id) = chat();
        let marks = workspace.chat_program_marks(&chat_id).unwrap();
        assert!(!marks.may_be_live().unwrap());

        let mark = marks.reserve().unwrap();
        // Nothing is recorded yet, and that is not proof.
        assert!(marks.may_be_live().unwrap());
        mark.confirm_exit();

        assert!(!marks.may_be_live().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_mark_is_gone_only_when_no_process_is_left_in_its_group() {
        use std::os::unix::process::CommandExt;

        let (_dir, workspace, chat_id) = chat();
        let marks = workspace.chat_program_marks(&chat_id).unwrap();
        let mut program = std::process::Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let mark = marks.reserve().unwrap();
        mark.record_group(Some(program.id())).unwrap();
        // ticketd forgets the program, as after a crash or a lost connection.
        drop(mark);

        assert!(marks.may_be_live().unwrap());
        program.kill().unwrap();
        program.wait().unwrap();

        assert!(!marks.may_be_live().unwrap());
    }

    #[test]
    fn a_torn_or_unknown_mark_stays_live_until_another_boot_rules_it_out() {
        let (_dir, workspace, chat_id) = chat();
        let marks = workspace.chat_program_marks(&chat_id).unwrap();
        drop(marks.reserve().unwrap());
        let marker = only_marker(&marks);
        fs::write(&marker, [1, 2]).unwrap();
        assert!(marks.may_be_live().unwrap());

        let unknown = marks.directory.join("something-else");
        fs::rename(&marker, &unknown).unwrap();
        assert!(marks.may_be_live().unwrap());

        // Only systems that can tell boots apart can rule a program out this way.
        if let Some(boot) = boot_session() {
            fs::rename(
                &unknown,
                marks.directory.join(format!(
                    "{PROGRAM}{}.{}.{}",
                    Uuid::new_v4(),
                    boot.machine,
                    Uuid::new_v4().simple()
                )),
            )
            .unwrap();
            assert!(!marks.may_be_live().unwrap());
        }
    }

    #[test]
    fn a_deleted_chats_marks_go_once_nothing_in_them_can_be_live() {
        let (_dir, workspace, chat_id) = chat();
        let marks = workspace.chat_program_marks(&chat_id).unwrap();
        let mark = marks.reserve().unwrap();
        let transaction = crate::write_scope::begin_immediate(&workspace.connection).unwrap();
        crate::chats::delete_where(&transaction, "1", &[]).unwrap();
        transaction.commit().unwrap();

        // A file the system left beside the folders ends nothing.
        fs::write(marks.directory.parent().unwrap().join(".DS_Store"), "x").unwrap();
        forget_deleted_chats(&workspace.connection).unwrap();
        assert!(marks.directory.exists());

        mark.confirm_exit();
        forget_deleted_chats(&workspace.connection).unwrap();
        assert!(!marks.directory.exists());
    }
}
