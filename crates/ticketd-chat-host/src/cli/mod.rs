//! Finds the independent `ticketd` command-line tool and checks that it belongs with
//! this app, for Settings and for the context a hosted agent is given.
//!
//! The executable is found by walking directories and run with structured
//! arguments; no shell command string ever includes a path or user input.
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub use ticketd_process::terminal::login_shell_variable;
use ticketd_process::terminal::{
    cached_terminal_path, fetch_terminal_path, is_executable, remember_terminal_path,
    run_with_timeout,
};

mod locator;
pub(crate) use locator::MAX_SHIM_BYTES;
#[cfg(test)]
pub(crate) use locator::candidates_for;
pub use locator::{
    ExecutableKey, FileStatKey, HarnessBinary, LoadedPickerMetadata, Locator,
    PickerMetadataSnapshot,
};

const EXECUTABLE: &str = if cfg!(windows) {
    "ticketd.exe"
} else {
    "ticketd"
};
const RUN_TIMEOUT: Duration = Duration::from_secs(5);

/// What Settings shows. `found` is false when no executable is on any searched path.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CliStatus {
    pub found: bool,
    /// True when the executable was found on the PATH that agents and terminals
    /// use; false when only a common install folder has it.
    pub on_path: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub version_matches: Option<bool>,
    pub workspace_path: Option<String>,
    pub workspace_matches: Option<bool>,
    pub app_version: String,
    pub app_workspace_path: Option<String>,
    /// The usual user bin folder to copy the executable into.
    pub suggested_directory: String,
}

/// What `ticketd workspace` prints. Older executables lack the format fields.
#[derive(Deserialize)]
struct CliWorkspace {
    path: PathBuf,
}

fn suggested_directory() -> String {
    if cfg!(windows) {
        r"%LOCALAPPDATA%\Programs\ticketd-cli".into()
    } else {
        "~/.local/bin".into()
    }
}

/// Runs the executable with fixed arguments and returns trimmed stdout on success.
fn run_cli(executable: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new(executable);
    command.args(args);
    run_with_timeout(command, RUN_TIMEOUT)
}

/// Reports the version of a ticketd executable without opening any workspace.
pub fn version(executable: &Path) -> Option<String> {
    run_cli(executable, &["--version"])
        .and_then(|text| text.strip_prefix("ticketd ").map(str::to_string))
}

fn same_path(left: &Path, right: &Path) -> bool {
    let normal = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    normal(left) == normal(right)
}

fn find_executable(directories: &[PathBuf]) -> Option<PathBuf> {
    directories
        .iter()
        .map(|directory| directory.join(EXECUTABLE))
        .find(|candidate| is_executable(candidate))
}

/// Looks for the executable on `search_path`, then in `fallback` folders, and
/// checks it against this app. A hit only in a fallback folder is reported as
/// not on the PATH, because a terminal or agent could not run it by name.
pub fn detect(
    search_path: &[PathBuf],
    fallback: &[PathBuf],
    app_version: &str,
    app_workspace: Option<&Path>,
) -> CliStatus {
    let mut status = CliStatus {
        found: false,
        on_path: false,
        path: None,
        version: None,
        version_matches: None,
        workspace_path: None,
        workspace_matches: None,
        app_version: app_version.to_string(),
        app_workspace_path: app_workspace.map(|path| path.display().to_string()),
        suggested_directory: suggested_directory(),
    };
    let (executable, on_path) = match find_executable(search_path) {
        Some(executable) => (executable, true),
        None => match find_executable(fallback) {
            Some(executable) => (executable, false),
            None => return status,
        },
    };
    status.found = true;
    status.on_path = on_path;
    status.path = Some(executable.display().to_string());
    status.version = version(&executable);
    status.version_matches = status.version.as_deref().map(|found| found == app_version);
    // A different version may print a different shape, or open the workspace
    // when asked; only a matching executable is asked where its workspace is.
    if status.version_matches == Some(false) {
        return status;
    }
    // A CLI built before the `workspace` command exists cannot confirm its workspace.
    let workspace = run_cli(&executable, &["workspace"])
        .and_then(|text| serde_json::from_str::<CliWorkspace>(&text).ok());
    status.workspace_path = workspace
        .as_ref()
        .map(|workspace| workspace.path.display().to_string());
    status.workspace_matches = workspace
        .zip(app_workspace)
        .map(|(workspace, expected)| same_path(&workspace.path, expected));
    status
}

fn common_install_directories() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let mut directories = Vec::new();
    if let Some(home) = home.as_deref().map(PathBuf::from) {
        directories.push(home.join(".local").join("bin"));
        directories.push(home.join("bin"));
        directories.push(home.join(".cargo").join("bin"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        directories.push(PathBuf::from(local).join("Programs").join("ticketd-cli"));
    }
    if cfg!(unix) {
        directories.push("/opt/homebrew/bin".into());
        directories.push("/usr/local/bin".into());
    }
    directories
}

/// Where to look when PATH has no `ticketd`: the app's own folder first, where a
/// development build (`target/debug`) puts the CLI beside the desktop executable and
/// an installation may ship it, then the usual install folders. The path is absolute,
/// so a hosted agent runs it without PATH.
fn fallback_directories(app_executable: Option<&Path>) -> Vec<PathBuf> {
    app_executable
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .into_iter()
        .chain(common_install_directories())
        .collect()
}

/// The directories of these PATH values, in order, without repeats.
pub(crate) fn path_directories<'a>(paths: impl IntoIterator<Item = &'a OsStr>) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = Vec::new();
    for path in paths {
        for directory in std::env::split_paths(path) {
            if !directory.as_os_str().is_empty() && !directories.contains(&directory) {
                directories.push(directory);
            }
        }
    }
    directories
}

fn read_terminal_path() -> Option<String> {
    let path = fetch_terminal_path()?;
    remember_terminal_path(&path);
    Some(path)
}

fn terminal_search_path(
    process_path: &OsStr,
    refresh_path: bool,
    cached: impl FnOnce() -> Option<String>,
    fresh: impl FnOnce() -> Option<String>,
) -> Vec<PathBuf> {
    // A failed refresh keeps the last PATH that was read successfully.
    let terminal_path = if refresh_path {
        fresh().or_else(cached)
    } else {
        cached()
    };
    path_directories([terminal_path.as_deref().map_or(process_path, OsStr::new)])
}

/// The directories a new terminal searches: the terminal PATH (the last one read,
/// or a fresh read when `refresh_path`), or the app's own PATH when it can't be read.
/// Settings, a Chat's check and a Chat's dispatch all use it, so they agree.
fn terminal_directories(refresh_path: bool) -> Vec<PathBuf> {
    let process_path = std::env::var_os("PATH").unwrap_or_default();
    terminal_search_path(
        &process_path,
        refresh_path,
        cached_terminal_path,
        read_terminal_path,
    )
}

/// Settings reports what a new terminal resolves. An explicit recheck can
/// see a PATH edit made after the app started. The terminal PATH replaces the
/// launch PATH when it can be read.
pub fn locate_for_terminals(
    app_executable: Option<&Path>,
    app_version: &str,
    app_workspace: Option<&Path>,
    refresh_path: bool,
) -> CliStatus {
    detect(
        &terminal_directories(refresh_path),
        &fallback_directories(app_executable),
        app_version,
        app_workspace,
    )
}

/// Finds this user's `ticketd` and checks it against the app's version and workspace.
/// Blocking: it runs the executable, and once per process a login shell.
pub fn locate(app_version: &str, app_workspace: Option<&Path>) -> CliStatus {
    let app = std::env::current_exe().ok();
    detect(
        &terminal_directories(false),
        &fallback_directories(app.as_deref()),
        app_version,
        app_workspace,
    )
}

/// The executable `locate` reports, found the same way but without running it.
/// Blocking only the first time on Unix, where it asks the login shell for its PATH.
pub fn executable() -> Option<PathBuf> {
    let app = std::env::current_exe().ok();
    find_executable(&terminal_directories(false))
        .or_else(|| find_executable(&fallback_directories(app.as_deref())))
}

impl CliStatus {
    /// Why a hosted agent cannot be pointed at this executable, in words for the user.
    /// `None` means it runs, matches the app's version, and is not known to use
    /// another workspace.
    pub fn problem(&self) -> Option<String> {
        if !self.found {
            return Some("the ticketd command-line tool is not installed".into());
        }
        match (&self.version, self.version_matches) {
            (Some(version), Some(false)) => {
                return Some(format!(
                    "the installed ticketd command-line tool is version {version}, but this app is version {}",
                    self.app_version
                ));
            }
            (Some(_), _) => {}
            (None, _) => return Some("the ticketd command-line tool could not be run".into()),
        }
        if self.workspace_matches == Some(false) {
            return Some(format!(
                "the ticketd command-line tool uses another workspace ({})",
                self.workspace_path.as_deref().unwrap_or("unknown")
            ));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_path_recheck_uses_the_current_terminal_path() {
        let launch_path = OsStr::new("launch-bin");
        let cached = || Some("cached-bin".into());
        let fresh = || Some("installed-bin".into());
        assert_eq!(
            terminal_search_path(launch_path, true, cached, fresh),
            [PathBuf::from("installed-bin")]
        );
        assert_eq!(
            terminal_search_path(launch_path, false, cached, fresh),
            [PathBuf::from("cached-bin")]
        );
        assert_eq!(
            terminal_search_path(launch_path, true, cached, || Some(String::new())),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            terminal_search_path(launch_path, true, cached, || None),
            [PathBuf::from("cached-bin")],
            "a failed refresh keeps the last PATH that was read"
        );
        assert_eq!(
            terminal_search_path(launch_path, true, || None, || None),
            [PathBuf::from("launch-bin")]
        );
    }

    #[test]
    fn a_refreshed_terminal_path_is_what_later_checks_use() {
        remember_terminal_path("installed-bin");
        assert_eq!(cached_terminal_path().as_deref(), Some("installed-bin"));
    }

    #[test]
    fn the_folder_of_the_app_itself_is_searched_before_the_common_install_folders() {
        let app = Path::new("/work/target/debug").join("ticketd-desktop");
        let folders = fallback_directories(Some(&app));
        assert_eq!(folders.first(), Some(&PathBuf::from("/work/target/debug")));
        assert_eq!(&folders[1..], common_install_directories().as_slice());
        assert_eq!(fallback_directories(None), common_install_directories());
    }

    #[test]
    fn reports_not_found_when_no_directory_has_the_executable() {
        let empty = tempfile::tempdir().unwrap();
        let status = detect(&[empty.path().to_path_buf()], &[], "0.1.0", None);
        assert!(!status.found);
        assert!(!status.on_path);
        assert_eq!(status.path, None);
        assert_eq!(status.version_matches, None);
    }

    /// One test, because writing and then executing scripts from parallel tests can
    /// race with another thread's fork ("text file busy").
    #[cfg(unix)]
    #[test]
    fn reports_version_workspace_and_path_membership_distinctly() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let script = directory.path().join(EXECUTABLE);
        let install = |version: &str, workspace: &str| {
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'ticketd {version}' ;;\n  workspace) echo '{{\"path\":\"{workspace}\",\"format_version\":19,\"supported_format_version\":20}}' ;;\n  *) exit 2 ;;\nesac\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let dirs = [directory.path().to_path_buf()];
        let app_workspace = Path::new("/data/app/workspace.sqlite3");

        install("0.1.0", "/data/app/workspace.sqlite3");
        let status = detect(&dirs, &[], "0.1.0", Some(app_workspace));
        assert!(status.found);
        assert!(status.on_path);
        assert_eq!(status.path, Some(script.display().to_string()));
        assert_eq!(status.version.as_deref(), Some("0.1.0"));
        assert_eq!(status.version_matches, Some(true));
        assert_eq!(status.workspace_matches, Some(true));

        // Only in a fallback folder: found, but not runnable by name.
        let elsewhere = tempfile::tempdir().unwrap();
        let status = detect(
            &[elsewhere.path().to_path_buf()],
            &dirs,
            "0.1.0",
            Some(app_workspace),
        );
        assert!(status.found);
        assert!(!status.on_path);

        // A different version is not asked about its workspace.
        install("0.0.9", "/data/app/workspace.sqlite3");
        let status = detect(&dirs, &[], "0.1.0", Some(app_workspace));
        assert_eq!(status.version_matches, Some(false));
        assert_eq!(status.workspace_matches, None);
        assert_eq!(status.workspace_path, None);

        install("0.1.0", "/data/other/workspace.sqlite3");
        let status = detect(&dirs, &[], "0.1.0", Some(app_workspace));
        assert_eq!(status.version_matches, Some(true));
        assert_eq!(status.workspace_matches, Some(false));
        assert_eq!(
            status.workspace_path.as_deref(),
            Some("/data/other/workspace.sqlite3")
        );
    }
}
