//! Whether Windows is locked. Whoever locks it leaves, and nobody can watch an agent then.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System};

/// Windows runs it in a session for as long as its lock screen shows, and also while the screen after
/// Ctrl+Alt+Del does.
const LOCK_SCREEN: &str = "LogonUI.exe";

/// Says for each call whether this computer is locked now. Blocks for a few milliseconds.
pub fn computer_is_locked() -> impl Fn() -> bool + Send + Sync + 'static {
    let lock = Mutex::new(Lock::default());
    move || lock.lock().unwrap_or_else(PoisonError::into_inner).is_on()
}

/// Remembers what it saw, because the lock screen of another person's session can stay for days.
#[derive(Default)]
struct Lock {
    system: Option<System>,
    /// Whether each lock screen is ours.
    screens: HashMap<Pid, bool>,
}

impl Lock {
    /// Reads the list of programs, so it blocks for a few milliseconds.
    fn is_on(&mut self) -> bool {
        if !cfg!(windows) {
            return false;
        }
        if self.system.is_none() {
            self.system = System::new().ok();
        }
        let Some(system) = &mut self.system else {
            return true;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let found: Vec<Pid> = system
            .processes_by_exact_name(LOCK_SCREEN.as_ref())
            .map(Process::pid)
            .collect();
        self.screens.retain(|screen, _| found.contains(screen));
        let own = system
            .process(Pid::from_u32(std::process::id()))
            .and_then(Process::session_id);
        found.into_iter().any(|screen| {
            *self.screens.entry(screen).or_insert_with(|| {
                let of_another = own
                    .zip(session_of(screen))
                    .is_some_and(|(own, its)| own != its);
                // What nobody knows counts as ours.
                !of_another
            })
        })
    }
}

/// Windows doesn't tell other programs the session of its own ones, but this command knows it.
#[cfg(windows)]
fn session_of(program: Pid) -> Option<Pid> {
    use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let command = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/tasklist.exe");
    let output = Command::new(command)
        .args(["/FI", &format!("PID eq {program}"), "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    session_in(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(windows))]
fn session_of(_program: Pid) -> Option<Pid> {
    None
}

/// The fourth column, as in `"LogonUI.exe","1234","Console","3","30,000 K"`.
#[cfg_attr(not(windows), allow(dead_code))]
fn session_in(line: &str) -> Option<Pid> {
    line.split("\",\"").nth(3)?.parse().ok().map(Pid::from_u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_is_read_from_the_fourth_column() {
        let line = "\r\n\"LogonUI.exe\",\"1234\",\"Console\",\"3\",\"30,000 K\"\r\n";
        assert_eq!(session_in(line), Some(Pid::from_u32(3)));
        assert_eq!(session_in("INFO: No tasks are running"), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_program_of_this_session_is_recognized() {
        let own = std::process::id();
        let system = {
            let mut system = System::new().unwrap();
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[Pid::from_u32(own)]),
                true,
                ProcessRefreshKind::nothing(),
            );
            system
        };
        let known = system.process(Pid::from_u32(own)).unwrap().session_id();
        assert!(known.is_some());
        assert_eq!(session_of(Pid::from_u32(own)), known);
    }
}
