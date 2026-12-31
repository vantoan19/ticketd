//! Executable discovery for programs launched outside a terminal.
//! Login shell startup can be slow. Share one probe across callers and retain
//! the last PATH read by an explicit refresh.
use std::io::Read;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long to wait for output after a process exits. A background job started
/// by a shell's rc files can keep the pipe open long after the shell is done.
const OUTPUT_GRACE: Duration = Duration::from_millis(250);

pub fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Runs a command with a deadline and returns its stdout when it succeeds.
///
/// Output is read on its own thread so a chatty process cannot fill the pipe
/// and stall. The process is killed at the deadline. The reader is not waited
/// on indefinitely: a background job that inherited the pipe would hold it open.
pub fn run_with_timeout(mut command: Command, timeout: Duration) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: release builds have no console to attach to.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let collected = Arc::new(Mutex::new(Vec::new()));
    let reader = {
        let collected = Arc::clone(&collected);
        std::thread::spawn(move || {
            let mut chunk = [0_u8; 4096];
            while let Ok(read) = stdout.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                if let Ok(mut bytes) = collected.lock() {
                    bytes.extend_from_slice(&chunk[..read]);
                }
            }
        })
    };
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().ok()? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let grace = Instant::now() + OUTPUT_GRACE;
    while !reader.is_finished() && Instant::now() < grace {
        std::thread::sleep(Duration::from_millis(10));
    }
    let bytes = collected.lock().ok()?.clone();
    status
        .success()
        .then(|| String::from_utf8_lossy(&bytes).trim().to_string())
}

/// Variables an app started from the Finder or Dock does not inherit from the
/// user's shell profile, read from the login shell instead: PATH to find
/// executables, and the harness config folders that decide where skills go.
#[cfg(any(unix, test))]
const LOGIN_SHELL_VARIABLES: [&str; 3] = ["PATH", "CLAUDE_CONFIG_DIR", "CODEX_HOME"];

/// The fixed script that prints each variable between markers naming it.
/// `printenv` keeps the shell from expanding an unset variable, which fails
/// under `set -u` in the user's rc files, and `|| true` keeps `set -e` going.
/// Unlike `${NAME-}`, both work in fish too.
#[cfg(unix)]
fn login_shell_script() -> String {
    // On macOS an extension approval may start in an untrusted directory.
    // Don't let a relative PATH entry supply printenv before consent.
    let printenv = if cfg!(target_os = "macos") {
        "/usr/bin/printenv"
    } else {
        "printenv"
    };
    LOGIN_SHELL_VARIABLES
        .iter()
        .map(|name| {
            let mark = format!("__ticketd_{name}__");
            format!("printf '{mark}'; {printenv} {name} || true; printf '{mark}'")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Reads the variables the script printed; rc-file noise around the markers
/// is ignored, and a variable that is unset or empty is left out.
#[cfg(any(unix, test))]
fn parse_login_shell_output(output: &str) -> Vec<(&'static str, String)> {
    LOGIN_SHELL_VARIABLES
        .iter()
        .filter_map(|&name| {
            let mark = format!("__ticketd_{name}__");
            let start = output.find(&mark)? + mark.len();
            let length = output[start..].find(&mark)?;
            let value = &output[start..start + length];
            // printenv ends the value with a newline.
            let value = value.strip_suffix('\n').unwrap_or(value);
            (!value.is_empty()).then(|| (name, value.to_string()))
        })
        .collect()
}

/// The shell command is a fixed string; no path or user input is part of it.
#[cfg(unix)]
fn ask_login_shell() -> Vec<(&'static str, String)> {
    let shell = std::env::var_os("SHELL")
        .filter(|shell| {
            let path = Path::new(shell);
            path.is_absolute() && is_executable(path)
        })
        .unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new(shell);
    command.args(["-l", "-i", "-c", &login_shell_script()]);
    run_with_timeout(command, Duration::from_secs(3))
        .map(|output| parse_login_shell_output(&output))
        .unwrap_or_default()
}

#[cfg(not(unix))]
fn ask_login_shell() -> Vec<(&'static str, String)> {
    Vec::new()
}

/// One of `LOGIN_SHELL_VARIABLES` as the user's login shell exports it. Starting a
/// login shell runs the user's rc files, so it is asked once per run of the
/// app, not on every check. Blocking the first time on Unix.
pub fn login_shell_variable(name: &str) -> Option<&'static str> {
    static VARIABLES: OnceLock<Vec<(&'static str, String)>> = OnceLock::new();
    VARIABLES
        .get_or_init(ask_login_shell)
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, value)| value.as_str())
}

/// The last terminal PATH an explicit recheck read, so later checks see it too.
static TERMINAL_PATH: Mutex<Option<String>> = Mutex::new(None);

pub fn remember_terminal_path(path: &str) {
    if let Ok(mut latest) = TERMINAL_PATH.lock() {
        *latest = Some(path.to_string());
    }
}

#[cfg(not(windows))]
pub fn cached_terminal_path() -> Option<String> {
    TERMINAL_PATH
        .lock()
        .ok()
        .and_then(|latest| latest.clone())
        .or_else(|| login_shell_variable("PATH").map(str::to_string))
}

#[cfg(not(windows))]
pub fn fetch_terminal_path() -> Option<String> {
    ask_login_shell()
        .into_iter()
        .find(|(name, _)| *name == "PATH")
        .map(|(_, path)| path)
}

#[cfg(windows)]
pub fn cached_terminal_path() -> Option<String> {
    TERMINAL_PATH.lock().ok()?.clone()
}

#[cfg(windows)]
pub fn fetch_terminal_path() -> Option<String> {
    // Registry.GetValue expands REG_EXPAND_SZ entries. Read both scopes in the
    // order Windows builds PATH for a fresh terminal and preserve non-ASCII paths.
    let powershell = PathBuf::from(std::env::var_os("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(powershell);
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        r"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$machine = [Microsoft.Win32.Registry]::GetValue('HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\Session Manager\Environment', 'Path', '')
$user = [Microsoft.Win32.Registry]::GetValue('HKEY_CURRENT_USER\Environment', 'Path', '')
[Console]::Write((@($machine, $user) -join ';'))",
    ]);
    run_with_timeout(command, Duration::from_secs(5))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn login_shell_variables_are_read_between_their_markers() {
        let output = "rc noise __ticketd_PATH__/bin:/usr/bin\n__ticketd_PATH__\
                      __ticketd_CLAUDE_CONFIG_DIR__/profile dir\n__ticketd_CLAUDE_CONFIG_DIR__\
                      __ticketd_CODEX_HOME____ticketd_CODEX_HOME__ more noise";
        assert_eq!(
            parse_login_shell_output(output),
            [
                ("PATH", "/bin:/usr/bin".to_string()),
                ("CLAUDE_CONFIG_DIR", "/profile dir".to_string()),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_login_shell_script_reads_every_variable_even_when_rc_files_set_eu() {
        // The rc files run first in the same shell; `set -eu` stands in for them.
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", &format!("set -eu; {}", login_shell_script())])
            .env("CLAUDE_CONFIG_DIR", "/profile")
            .env_remove("CODEX_HOME");
        let output = run_with_timeout(command, Duration::from_secs(5)).unwrap();
        let variables = parse_login_shell_output(&output);
        assert!(variables.contains(&("CLAUDE_CONFIG_DIR", "/profile".to_string())));
        assert!(variables.iter().any(|(name, _)| *name == "PATH"));
        assert!(!variables.iter().any(|(name, _)| *name == "CODEX_HOME"));
    }

    #[cfg(unix)]
    fn sh(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_outlives_the_deadline_is_killed() {
        let started = Instant::now();
        let output = run_with_timeout(sh("printf partial; sleep 30"), Duration::from_millis(300));
        assert_eq!(output, None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn a_background_job_holding_the_pipe_does_not_block_the_result() {
        let started = Instant::now();
        let output = run_with_timeout(sh("printf hello; sleep 5 &"), Duration::from_secs(3));
        assert_eq!(output.as_deref(), Some("hello"));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[cfg(unix)]
    #[test]
    fn output_beyond_one_pipe_buffer_is_drained() {
        let output = run_with_timeout(
            sh("head -c 300000 /dev/zero | tr '\\0' x"),
            Duration::from_secs(5),
        );
        assert_eq!(output.map(|text| text.len()), Some(300_000));
    }
}
