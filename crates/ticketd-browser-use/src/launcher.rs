//! Chromium's control pipe needs two handles that it inherits. Rust keeps every handle private to its
//! process, except the standard input and output of a child. So a small process in the middle takes
//! ticketd's ends as those and passes them on. It is this same program, started with one hidden word:
//! its version always fits, and nothing more has to ship.

/// The first argument that turns this program into the launcher. The browser and its arguments follow.
pub(crate) const WORD: &str = "--ticketd-browser-launcher";

/// How the launcher ends when Windows refused to start the browser.
pub(crate) const REFUSED: i32 = 77;

/// Call this first in `main`. In a process that was started as the launcher it never returns.
pub fn launch_if_asked() {
    #[cfg(windows)]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().is_some_and(|word| word == WORD) {
            let code = launch(args).unwrap_or_else(|error| {
                if refused_by_windows(&error) {
                    REFUSED
                } else {
                    1
                }
            });
            std::process::exit(code);
        }
    }
}

/// Access denied, found by a virus scanner, a group policy, an application control policy.
pub(crate) fn refused_by_windows(error: &std::io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 225 | 1260 | 4551))
}

#[cfg(windows)]
fn launch(mut args: impl Iterator<Item = std::ffi::OsString>) -> std::io::Result<i32> {
    use std::io::{Error, stdin, stdout};
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use std::process::{Command, Stdio};

    /// The browser is a console program. Without this, Windows would open a console window for it.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let browser = args
        .next()
        .ok_or_else(|| Error::other("no browser given"))?;
    let input = stdin().as_raw_handle() as usize;
    let output = stdout().as_raw_handle() as usize;
    let status = Command::new(browser)
        .arg("--remote-debugging-pipe")
        .arg(format!("--remote-debugging-io-pipes={input},{output}"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    Ok(status.code().unwrap_or(1))
}
