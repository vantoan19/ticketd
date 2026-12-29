//! Resolve credentials and sign in through the user's GitHub CLI.

use std::{io, process::Stdio, sync::OnceLock, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
};

use super::{SourceError, credentials::Secret, missing_credential};

const TOKEN_LIMIT: u64 = 8 * 1024;
const STDERR_LIMIT: u64 = 64 * 1024;
const PROGRAMS: [&str; 4] = [
    "gh",
    "/opt/homebrew/bin/gh",
    "/usr/local/bin/gh",
    "/usr/bin/gh",
];

struct Output {
    success: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

#[derive(Clone, Copy)]
enum Authentication {
    Ambient,
    NamedLookup,
}

pub(super) fn token(
    host: &str,
    account: Option<&str>,
    timeout: Duration,
) -> Result<Secret, SourceError> {
    let mut args = vec!["auth", "token", "--hostname", host];
    let auth = match account {
        Some(account) => {
            args.extend(["--user", account]);
            Authentication::NamedLookup
        }
        None => Authentication::Ambient,
    };
    let output = run(&args, auth, timeout)?;
    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
        if let Some(account) = account {
            if stderr.contains("unknown flag") && stderr.contains("--user") {
                return Err(SourceError::Unauthenticated(
                        "A pinned GitHub login requires GitHub CLI 2.40 or later. Update the GitHub CLI and try again.".into(),
                    ));
            }
            return Err(SourceError::Unauthenticated(format!(
                "The GitHub CLI login {account} is unavailable on {host}. Run `gh auth login --hostname {host}` to sign in."
            )));
        }
        return Err(missing_credential());
    }
    let token = std::str::from_utf8(&output.stdout)
        .ok()
        .map(str::trim)
        .filter(|token| !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic()))
        .ok_or_else(missing_credential)?;
    Ok(Secret::new(token))
}

pub(crate) const NOT_INSTALLED: &str =
    "the GitHub CLI (gh) was not found. Install it to use GitHub";
const TIMED_OUT: &str = "the GitHub CLI request timed out";

struct Request {
    args: Vec<String>,
    auth: Authentication,
    timeout: Duration,
    reply: std::sync::mpsc::SyncSender<Result<Output, SourceError>>,
}

fn worker() -> Result<&'static tokio::sync::mpsc::UnboundedSender<Request>, SourceError> {
    static WORKER: OnceLock<Result<tokio::sync::mpsc::UnboundedSender<Request>, String>> =
        OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Request>();
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
            std::thread::Builder::new()
                .name("github-cli".into())
                .spawn(move || {
                    let runtime = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(runtime) => {
                            let _ = ready_tx.send(Ok(()));
                            runtime
                        }
                        Err(error) => {
                            let _ = ready_tx.send(Err(error.to_string()));
                            return;
                        }
                    };
                    runtime.block_on(async move {
                        while let Some(request) = rx.recv().await {
                            tokio::spawn(async move {
                                let arg_refs: Vec<&str> =
                                    request.args.iter().map(String::as_str).collect();
                                let outcome = run_with_timeout(
                                    &PROGRAMS,
                                    &arg_refs,
                                    request.auth,
                                    request.timeout,
                                )
                                .await;
                                let _ = request.reply.send(outcome);
                            });
                        }
                    });
                })
                .map_err(|error| error.to_string())?;
            ready_rx
                .recv()
                .map_err(|_| "the GitHub CLI worker stopped unexpectedly".to_owned())??;
            Ok(tx)
        })
        .as_ref()
        .map_err(|detail| {
            SourceError::Unavailable("could not run the GitHub CLI".into()).with_detail(detail)
        })
}

fn run(args: &[&str], auth: Authentication, timeout: Duration) -> Result<Output, SourceError> {
    // The connector is synchronous, including when called by a Tokio worker.
    let (reply, rx) = std::sync::mpsc::sync_channel(1);
    worker()?
        .send(Request {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            auth,
            timeout,
            reply,
        })
        .map_err(|_| {
            SourceError::Unavailable("the GitHub CLI worker stopped unexpectedly".into())
        })?;
    rx.recv().map_err(|_| {
        SourceError::Unavailable("the GitHub CLI worker stopped unexpectedly".into())
    })?
}

fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_PAGER", "")
        .env("GH_TELEMETRY", "false")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("GH_DEBUG")
        .env_remove("GH_FORCE_TTY");
    #[cfg(windows)]
    command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
    command
}

pub(in crate::source) async fn sign_in(
    host: &str,
    mut canceled: tokio::sync::watch::Receiver<bool>,
    mut code: impl FnMut(String) -> Result<(), SourceError>,
    mut browser: impl FnMut(String) -> Result<(), SourceError>,
) -> Result<(), SourceError> {
    if host.contains(':') {
        return Err(SourceError::Unauthenticated(format!(
            "GitHub CLI browser sign-in needs a host without a port. For {host}, use credentials stored by gh for the hostname or set GH_ENTERPRISE_TOKEN and restart ticketd."
        )));
    }
    let expected = url::Url::parse(&format!("https://{host}/login/device"))
        .map_err(|_| SourceError::Unavailable("the GitHub sign-in host is invalid".into()))?;
    let mut child = None;
    for program in PROGRAMS {
        match command(program)
            .args(["auth", "login", "--web", "--hostname", host])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(process) => {
                child = Some(process);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(process_error(error)),
        }
    }
    let mut child = child.ok_or_else(|| SourceError::Unavailable(NOT_INSTALLED.into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| missing_output("stderr"))?;
    let mut lines = BufReader::new(stderr.take(STDERR_LIMIT)).lines();
    let finished = tokio::time::timeout(Duration::from_secs(900), async {
        let mut sent_code = false;
        let mut opened = false;
        let mut environment_override = None;
        while let Some(line) = lines.next_line().await.map_err(process_error)? {
            environment_override = environment_override.or_else(|| sign_in_override(&line));
            if !sent_code
                && let Some((_, value)) = line.split_once("First copy your one-time code:")
                && let Some((first, last)) = value.trim().split_once('-')
                && [first, last].into_iter().all(|part| {
                    part.len() == 4
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                })
            {
                code(value.trim().to_owned())?;
                sent_code = true;
            }
            if !opened
                && let Some((_, value)) =
                    line.split_once("Open this URL to continue in your web browser:")
                && let Ok(url) = url::Url::parse(value.trim())
            {
                if url == expected {
                    browser(expected.to_string())?;
                    opened = true;
                } else if uses_web_app_authorization(&expected, &url) {
                    return Err(SourceError::Unauthenticated(format!(
                        "This GitHub host uses browser callback sign-in. Run `gh auth login --web --hostname {host}` in a terminal."
                    )));
                }
            }
        }
        if child.wait().await.map_err(process_error)?.success() {
            Ok(())
        } else if let Some(variable) = environment_override {
            Err(SourceError::Unauthenticated(format!(
                "GitHub CLI uses {variable} for authentication. Clear that variable and restart ticketd to sign in, or replace it with a valid token."
            )))
        } else {
            Err(SourceError::Unauthenticated(
                "GitHub sign-in did not finish. Try again.".into(),
            ))
        }
    });
    tokio::select! {
        result = finished => result.map_err(|_| SourceError::Unavailable("GitHub sign-in timed out. Try again.".into()))?,
        _ = canceled.wait_for(|value| *value) => Err(SourceError::RefreshCanceled),
    }
}

fn uses_web_app_authorization(expected: &url::Url, proposed: &url::Url) -> bool {
    proposed.origin() == expected.origin()
        && proposed.path() == "/login/oauth/authorize"
        && proposed.username().is_empty()
        && proposed.password().is_none()
}

fn sign_in_override(line: &str) -> Option<&'static str> {
    let variable = line
        .strip_prefix("The value of the ")?
        .strip_suffix(" environment variable is being used for authentication.")?;
    [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
    ]
    .into_iter()
    .find(|known| *known == variable)
}

async fn run_with_timeout(
    programs: &[&str],
    args: &[&str],
    auth: Authentication,
    timeout: Duration,
) -> Result<Output, SourceError> {
    for program in programs {
        let mut command = command(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if !matches!(auth, Authentication::Ambient) {
            for key in [
                "GH_TOKEN",
                "GITHUB_TOKEN",
                "GH_ENTERPRISE_TOKEN",
                "GITHUB_ENTERPRISE_TOKEN",
            ] {
                command.env_remove(key);
            }
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(process_error(error)),
        };
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| missing_output("stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| missing_output("stderr"))?;
        let output = tokio::time::timeout(timeout, async {
            tokio::try_join!(
                child.wait(),
                read_output(stdout.take(TOKEN_LIMIT + 1), TOKEN_LIMIT),
                read_output(stderr.take(STDERR_LIMIT + 1), STDERR_LIMIT),
            )
        })
        .await;
        let error = match output {
            Ok(Ok((status, stdout, stderr))) => {
                return Ok(Output {
                    success: status.success(),
                    stdout,
                    stderr,
                });
            }
            Ok(Err(error)) => process_error(error),
            Err(_) => SourceError::Unavailable(TIMED_OUT.into()),
        };
        let _ = child.kill().await;
        return Err(error);
    }
    Err(SourceError::Unavailable(NOT_INSTALLED.into()))
}

async fn read_output(
    mut stream: impl tokio::io::AsyncRead + Unpin,
    limit: u64,
) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let size = stream.read_to_end(&mut output).await?;
    if size as u64 > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(output)
}

fn process_error(error: io::Error) -> SourceError {
    let message = match error.kind() {
        io::ErrorKind::FileTooLarge => "the GitHub CLI response exceeded the output limit",
        io::ErrorKind::PermissionDenied => "permission denied while running the GitHub CLI",
        _ => "could not run the GitHub CLI",
    };
    SourceError::Unavailable(message.into()).with_detail(error)
}

fn missing_output(stream: &str) -> SourceError {
    SourceError::Unavailable(format!("could not capture GitHub CLI {stream}"))
}

#[cfg(test)]
#[test]
fn only_the_configured_github_host_can_report_web_app_authorization() {
    let expected = url::Url::parse("https://github.example/login/device").unwrap();
    for (address, fallback) in [
        (
            "https://github.example/login/oauth/authorize?state=fixture",
            true,
        ),
        ("https://github.example/login/device", false),
        ("http://github.example/login/oauth/authorize", false),
        ("https://other.example/login/oauth/authorize", false),
        ("https://user@github.example/login/oauth/authorize", false),
    ] {
        assert_eq!(
            uses_web_app_authorization(&expected, &url::Url::parse(address).unwrap()),
            fallback
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    const TIMEOUT: Duration = Duration::from_secs(30);

    #[tokio::test]
    async fn runs_with_machine_readable_output_and_preserves_failures() {
        let output = run_with_timeout(
            &["/bin/sh"],
            &[
                "-c",
                "printf '%s:%s:%s:%s:%s' \"$GH_PROMPT_DISABLED\" \"$GH_PAGER\" \"$NO_COLOR\" \"$CLICOLOR_FORCE\" \"$0\"; printf 'failure detail' >&2; exit 1",
                "repos/acme/widgets/issues?state=open&per_page=20",
            ],
            Authentication::Ambient,
            TIMEOUT,
        )
        .await
        .unwrap();
        assert!(!output.success);
        assert_eq!(
            output.stdout,
            b"1::1::repos/acme/widgets/issues?state=open&per_page=20"
        );
        assert_eq!(output.stderr, b"failure detail");
    }

    #[tokio::test]
    async fn an_unresponsive_process_returns_a_timeout() {
        let error = run_with_timeout(
            &["/bin/sh"],
            &["-c", "while :; do :; done"],
            Authentication::Ambient,
            Duration::from_millis(20),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.to_string(), "the GitHub CLI request timed out");
    }
}
