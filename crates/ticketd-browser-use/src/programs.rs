//! The two programs ticketd starts for an agent's browser, and nothing else: the driver and the
//! browser, each pinned to one build, down to every file.

use std::{
    collections::HashSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use sha2::{Digest, Sha256};
use tokio::process::Command;

/// Every file of agent-browser 0.45.1 and of Chrome headless shell 160.0.8195.19: SHA-256, size, path.
pub(crate) const PINS: &str = include_str!("pins.txt");
const DRIVER: &str = "agent-browser/agent-browser.exe";
const BROWSER: &str = "chrome-headless-shell-win64/chrome-headless-shell.exe";
/// Nothing runs it, so a folder without it is complete too.
const OPTIONAL: &str = "agent-browser/README.md";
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

    /// The programs under `folder`. They are read in full the first time, so don't call this on a
    /// thread that must not wait.
    pub fn in_folder(folder: &Path) -> Result<Self, ProgramsError> {
        static CHECKED: Mutex<Option<(PathBuf, Programs)>> = Mutex::new(None);

        if !cfg!(all(windows, target_arch = "x86_64")) {
            return Err(ProgramsError::Unsupported);
        }
        let mut checked = CHECKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((found, programs)) = checked.as_ref()
            && found == folder
        {
            return Ok(programs.clone());
        }
        let programs = Self::check(folder, PINS)?;
        *checked = Some((folder.to_owned(), programs.clone()));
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
                    if name == OPTIONAL && error.kind() == io::ErrorKind::NotFound => {}
                outcome => outcome?,
            }
        }
        // Windows loads libraries from a program's own folder, so nothing else may lie there.
        for top in [DRIVER, BROWSER].map(|path| path.split('/').next().unwrap_or(path)) {
            nothing_else(&folder, top, &known)?;
        }
        Ok(Self {
            driver: folder.join(DRIVER),
            browser: folder.join(BROWSER),
        })
    }
}

fn nothing_else(folder: &Path, under: &str, known: &HashSet<&str>) -> Result<(), ProgramsError> {
    for entry in fs::read_dir(folder.join(under)).map_err(ProgramsError::Missing)? {
        let entry = entry.map_err(ProgramsError::Missing)?;
        let name = format!("{under}/{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type().map_err(ProgramsError::Missing)?;
        if kind.is_dir() {
            nothing_else(folder, &name, known)?;
        } else if !kind.is_file() || !known.contains(name.as_str()) {
            return Err(ProgramsError::Changed);
        }
    }
    Ok(())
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
