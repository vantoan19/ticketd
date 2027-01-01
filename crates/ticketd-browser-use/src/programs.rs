//! The two programs ticketd starts for an agent's browser, and nothing else: the driver and the
//! browser, each pinned to one build, down to every file.

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

use sha2::{Digest, Sha256};
use tokio::process::Command;

/// Every file of agent-browser 0.45.1 and of Chrome headless shell 160.0.8195.19: SHA-256, size, path.
pub(crate) const PINS: &str = include_str!("pins.txt");
const DRIVER: &str = "agent-browser/agent-browser.exe";
const BROWSER: &str = "chrome-headless-shell-win64/chrome-headless-shell.exe";
/// Nothing runs these, so a folder without them is complete too.
const OPTIONAL: [&str; 2] = ["agent-browser/README.md", "agent-browser/LICENSE"];
/// The browser may write it. It isn't a program or a library.
const LOG: &str = "chrome-headless-shell-win64/debug.log";

/// SHA-256, size and path of each line of a list like [`PINS`].
pub(crate) fn pins(list: &str) -> impl Iterator<Item = (&str, u64, &str)> {
    list.lines().filter_map(|line| {
        let (hash, rest) = line.split_once(' ')?;
        let (size, path) = rest.split_once(' ')?;
        Some((hash, size.parse().ok()?, path))
    })
}

/// Only [`Programs::in_folder`] makes one, so what holds one has been checked.
#[derive(Clone, Debug)]
pub struct Programs {
    pub(crate) driver: PathBuf,
    pub(crate) browser: PathBuf,
}

#[derive(Debug)]
pub enum ProgramsError {
    /// There is no pinned browser for this system.
    Unsupported,
    Missing(io::Error),
    /// A file is not of the pinned build, or is one too many.
    Changed,
}

impl std::fmt::Display for ProgramsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("agent browsers don't run on this system"),
            Self::Missing(_) => f.write_str("a program of the agent browser is missing"),
            Self::Changed => {
                f.write_str("a program of the agent browser is not the expected build")
            }
        }
    }
}

impl std::error::Error for ProgramsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Missing(error) => Some(error),
            Self::Unsupported | Self::Changed => None,
        }
    }
}

impl Programs {
    pub(crate) const BROWSER_VERSION: &str = "160.0.8195.19";

    /// Whether both files are there. [`Programs::in_folder`] says whether they are the pinned builds.
    pub(crate) fn are_in(folder: &Path) -> bool {
        [DRIVER, BROWSER]
            .iter()
            .all(|name| folder.join(name).is_file())
    }

    /// The programs under `folder`. They are read in full the first time and after any change, so
    /// don't call this on a thread that must not wait.
    pub fn in_folder(folder: &Path) -> Result<Self, ProgramsError> {
        static CHECKED: Mutex<Option<Checked>> = Mutex::new(None);

        if !cfg!(all(windows, target_arch = "x86_64")) {
            return Err(ProgramsError::Unsupported);
        }
        let mut checked = CHECKED.lock().unwrap_or_else(PoisonError::into_inner);
        Self::remembered(&mut checked, folder, PINS)
    }

    /// [`Programs::check`], unless no file has changed since the check in `checked`.
    fn remembered(
        checked: &mut Option<Checked>,
        folder: &Path,
        list: &str,
    ) -> Result<Self, ProgramsError> {
        // Taken before the files are read, so that a change during the check counts the next time.
        let files = files(folder);
        if let Some(known) = checked.as_ref()
            && known.folder == folder
            && files.as_ref().is_ok_and(|files| *files == known.files)
        {
            return Ok(known.programs.clone());
        }
        *checked = None;
        let programs = Self::check(folder, list)?;
        *checked = Some(Checked {
            folder: folder.to_owned(),
            files: files.map_err(ProgramsError::Missing)?,
            programs: programs.clone(),
        });
        Ok(programs)
    }

    /// Reads everything, every time.
    pub(crate) fn check(folder: &Path, list: &str) -> Result<Self, ProgramsError> {
        let folder = std::path::absolute(folder).map_err(ProgramsError::Missing)?;
        let mut known = HashSet::from([LOG]);
        for (hash, _, name) in pins(list) {
            known.insert(name);
            match pinned(&folder.join(name), hash) {
                Err(ProgramsError::Missing(error))
                    if OPTIONAL.contains(&name) && error.kind() == io::ErrorKind::NotFound => {}
                outcome => outcome?,
            }
        }
        // Windows loads libraries from a program's own folder, so nothing else may lie there.
        let there = files(&folder).map_err(ProgramsError::Missing)?;
        if !there.keys().all(|name| known.contains(name.as_str())) {
            return Err(ProgramsError::Changed);
        }
        Ok(Self {
            driver: folder.join(DRIVER),
            browser: folder.join(BROWSER),
        })
    }
}

struct Checked {
    folder: PathBuf,
    files: Files,
    programs: Programs,
}

/// Every file beside the two programs, with its size and time. A link or anything else that is no
/// plain file has no time, and no name of one is expected.
type Files = BTreeMap<String, (u64, Option<SystemTime>)>;

fn files(folder: &Path) -> io::Result<Files> {
    let mut found = Files::new();
    let mut folders: Vec<String> = [DRIVER, BROWSER]
        .iter()
        .filter_map(|path| path.split_once('/'))
        .map(|(top, _)| top.to_owned())
        .collect();
    while let Some(under) = folders.pop() {
        for entry in fs::read_dir(folder.join(&under))? {
            let entry = entry?;
            let mut name = format!("{under}/{}", entry.file_name().to_string_lossy());
            let data = entry.metadata()?;
            if data.is_dir() {
                folders.push(name);
                continue;
            }
            if !data.is_file() {
                // So that it is never taken for a pinned file.
                name.push('?');
            }
            // The browser writes its log while it runs.
            if name != LOG {
                found.insert(name, (data.len(), data.modified().ok()));
            }
        }
    }
    Ok(found)
}

fn pinned(path: &Path, expected: &str) -> Result<(), ProgramsError> {
    let mut hash = Sha256::new();
    File::open(path)
        .and_then(|mut file| io::copy(&mut file, &mut hash))
        .map_err(ProgramsError::Missing)?;
    if format!("{:x}", hash.finalize()) == expected {
        Ok(())
    } else {
        Err(ProgramsError::Changed)
    }
}

/// A program that sees nothing of the person's environment: no keys, no settings, and as its home
/// the job's folder. `CI` in particular would turn the browser's sandbox off.
pub(crate) fn contained(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().current_dir(folder);
    for name in [
        "PATH",
        "windir",
        "SystemRoot",
        "ComSpec",
        "PATHEXT",
        "SystemDrive",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "PROCESSOR_ARCHITECTURE",
        "NUMBER_OF_PROCESSORS",
        "OS",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for name in [
        "USERPROFILE",
        "HOME",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
    ] {
        command.env(name, folder);
    }
    command
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_comes_after_the_first_check_is_seen() {
        let folder = tempfile::tempdir().unwrap();
        let mut list = String::new();
        for name in [DRIVER, BROWSER] {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
            let hash = format!("{:x}", Sha256::digest(name));
            list.push_str(&format!("{hash} {} {name}\n", name.len()));
        }
        let mut checked = None;
        let mut look = || Programs::remembered(&mut checked, folder.path(), &list).map(drop);
        look().unwrap();
        fs::write(folder.path().join(LOG), "the browser wrote this").unwrap();
        look().unwrap();

        let library = folder.path().join("agent-browser/version.dll");
        fs::write(&library, "planted").unwrap();
        assert!(matches!(look(), Err(ProgramsError::Changed)));
        fs::remove_file(library).unwrap();
        look().unwrap();
        // Of the same size, so only its time tells.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(folder.path().join(DRIVER), DRIVER.to_uppercase()).unwrap();
        assert!(matches!(look(), Err(ProgramsError::Changed)));
    }

    /// A real program says what it was given: the test's own environment is full of cargo's variables.
    #[tokio::test]
    async fn a_program_gets_nothing_of_the_persons_environment() {
        let folder = tempfile::tempdir().unwrap();
        let shell = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let mut command = contained(&shell, folder.path());
        let output = command.args(["/d", "/c", "set"]).output().await.unwrap();
        let listed = [
            "PATH",
            "WINDIR",
            "SYSTEMROOT",
            "COMSPEC",
            "PATHEXT",
            "SYSTEMDRIVE",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "PROGRAMW6432",
            "PROCESSOR_ARCHITECTURE",
            "NUMBER_OF_PROCESSORS",
            "OS",
        ];
        let own = [
            "USERPROFILE",
            "HOME",
            "LOCALAPPDATA",
            "APPDATA",
            "TEMP",
            "TMP",
        ];
        let mut homes = 0;
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let (name, value) = line.split_once('=').unwrap();
            let name = name.to_ascii_uppercase();
            if own.contains(&name.as_str()) {
                assert_eq!(Path::new(value), folder.path(), "{name}");
                homes += 1;
            } else {
                // The shell makes itself a prompt.
                assert!(
                    listed.contains(&name.as_str()) || name == "PROMPT",
                    "{name}"
                );
            }
        }
        assert_eq!(homes, own.len());
    }

    #[test]
    fn a_missing_and_a_changed_program_are_told_apart() {
        let folder = tempfile::tempdir().unwrap();
        assert!(matches!(
            Programs::in_folder(folder.path()),
            Err(ProgramsError::Missing(_))
        ));
        std::fs::create_dir(folder.path().join("agent-browser")).unwrap();
        std::fs::write(folder.path().join(DRIVER), "something else").unwrap();
        assert!(matches!(
            Programs::in_folder(folder.path()),
            Err(ProgramsError::Changed)
        ));
    }
}
