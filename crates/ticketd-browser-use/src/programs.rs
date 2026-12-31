//! The two programs ticketd starts for an agent's browser, and nothing else: the driver and the
//! browser, each pinned to one build.

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use sha2::{Digest, Sha256};
use tokio::process::Command;

/// agent-browser 0.45.1
const DRIVER: (&str, &str) = (
    "agent-browser/agent-browser.exe",
    "a90d64f8b010b0fcba570b4835ccbf8e5b6ca3b0ac9bc325ecb03fa96b19fa29",
);
/// Chrome headless shell 160.0.8195.19
const BROWSER: (&str, &str) = (
    "chrome-headless-shell-win64/chrome-headless-shell.exe",
    "6dc26b6f3aa42c81bfce522c9993ab18940b6f71ce6e69fb41c79b78a5fb1408",
);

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
    /// The file is not the pinned build.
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
            .all(|(name, _)| folder.join(name).is_file())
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
        let absolute = std::path::absolute(folder).map_err(ProgramsError::Missing)?;
        let programs = Self {
            driver: pinned(&absolute, DRIVER)?,
            browser: pinned(&absolute, BROWSER)?,
        };
        *checked = Some((folder.to_owned(), programs.clone()));
        Ok(programs)
    }
}

fn pinned(folder: &Path, (name, expected): (&str, &str)) -> Result<PathBuf, ProgramsError> {
    let path = folder.join(name);
    let mut hash = Sha256::new();
    File::open(&path)
        .and_then(|mut file| io::copy(&mut file, &mut hash))
        .map_err(ProgramsError::Missing)?;
    if format!("{:x}", hash.finalize()) == expected {
        Ok(path)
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
        std::fs::write(folder.path().join(DRIVER.0), "something else").unwrap();
        assert!(matches!(
            Programs::in_folder(folder.path()),
            Err(ProgramsError::Changed)
        ));
    }
}
