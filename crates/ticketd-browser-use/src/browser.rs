//! One Chromium that ticketd starts and alone can reach: no port, only the pipe.

use std::{io, path::Path, process::Stdio, time::Duration};

use serde_json::json;
use ticketd_process::{GroupChild, OwnedGroup};

use crate::{
    folder::JobFolder,
    launcher::{REFUSED, WORD},
    line::{Line, LineError},
    programs::{Programs, contained},
};

/// A first start on a slow or scanned disk takes a while.
const START: Duration = Duration::from_secs(30);

/// The size of every page.
pub const SIZE: (u16, u16) = (1280, 720);

pub struct Browser {
    line: Line,
    // Declared before the folder: the programs end before anything lets go of it.
    group: OwnedGroup,
    launcher: GroupChild,
    folder: JobFolder,
}

#[derive(Debug)]
pub enum StartError {
    Io(io::Error),
    Line(LineError),
    TooSlow,
    /// Windows didn't let it start: a company policy, a virus scanner, or missing rights.
    Refused,
    /// Nobody wants it any more.
    Unwanted,
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Io(_) => "the browser could not be started",
            Self::Line(_) => "the browser did not start properly",
            Self::TooSlow => "the browser did not answer in time",
            Self::Refused => {
                "Windows didn't let the browser start. A company policy or a virus scanner may block it"
            }
            Self::Unwanted => "the browser was not wanted any more",
        })
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Line(error) => Some(error),
            Self::TooSlow | Self::Refused | Self::Unwanted => None,
        }
    }
}

impl From<io::Error> for StartError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Browser {
    /// Starts a browser in a new folder under `jobs`. All its traffic goes to the proxy on
    /// `proxy_port` of this computer. `launcher` is a program that calls
    /// [`crate::launch_if_asked`]: the desktop program passes itself. When `unwanted` finishes first, the
    /// browser is ended again.
    pub async fn start(
        programs: &Programs,
        launcher: &Path,
        jobs: &Path,
        proxy_port: u16,
        unwanted: impl Future<Output = ()>,
    ) -> Result<Self, StartError> {
        let folder = JobFolder::create(jobs)?;
        let group = OwnedGroup::new()?;
        let mut command = contained(launcher, folder.root());
        command
            .arg(WORD)
            .arg(&programs.browser)
            .args(flags(&folder.profile(), proxy_port))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut launcher = group.spawn(command)?;
        let (Some(write), Some(read)) = (launcher.stdin(), launcher.stdout()) else {
            return Err(io::Error::other("the browser has no pipes").into());
        };
        let mut browser = Self {
            line: Line::new(read, write),
            group,
            launcher,
            folder,
        };
        let ready = async {
            // ticketd reads no file that a page sends. The events say which ones it refused.
            browser
                .line
                .call(
                    None,
                    "Browser.setDownloadBehavior",
                    json!({"behavior": "deny", "eventsEnabled": true}),
                )
                .await
        };
        let outcome = tokio::select! {
            biased;
            () = unwanted => None,
            outcome = tokio::time::timeout(START, ready) => Some(outcome),
        };
        match outcome {
            Some(Ok(Ok(_))) => Ok(browser),
            outcome => {
                let refused = matches!(outcome, Some(Ok(Err(_)))) && browser.was_refused().await;
                browser.end().await;
                Err(match outcome {
                    None => StartError::Unwanted,
                    _ if refused => StartError::Refused,
                    Some(Ok(Err(error))) => StartError::Line(error),
                    Some(_) => StartError::TooSlow,
                })
            }
        }
    }

    /// Whether that is why its line is gone: the launcher ends as soon as it knows.
    async fn was_refused(&mut self) -> bool {
        let ended = tokio::time::timeout(Duration::from_secs(1), self.launcher.wait()).await;
        matches!(ended, Ok(Ok(status)) if status.code() == Some(REFUSED))
    }

    pub fn line(&self) -> &Line {
        &self.line
    }

    pub fn folder(&self) -> &Path {
        self.folder.root()
    }

    /// Ends the browser and removes its folder. Returns whether nothing of it stayed.
    pub async fn end(self) -> bool {
        let ended = match tokio::time::timeout(START, self.group.end()).await {
            Ok(Ok(())) => true,
            Ok(Err(error)) => {
                tracing::warn!(%error, "could not end the browser");
                false
            }
            Err(_) => {
                tracing::warn!("the browser did not end in time");
                false
            }
        };
        self.folder.remove().await && ended
    }
}

fn flags(profile: &Path, proxy_port: u16) -> Vec<std::ffi::OsString> {
    let mut user_data = std::ffi::OsString::from("--user-data-dir=");
    user_data.push(profile);
    let proxy = format!("--proxy-server=http://127.0.0.1:{proxy_port}");
    let size = format!("--window-size={},{}", SIZE.0, SIZE.1);
    let rest = [
        "--no-first-run",
        "--no-default-browser-check",
        "--mute-audio",
        "--disable-audio-output",
        &size,
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-default-apps",
        "--disable-sync",
        "--disable-extensions",
        "--metrics-recording-only",
        "--password-store=basic",
        "--deny-permission-prompts",
        "--disable-notifications",
        "--disable-quic",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        "--disable-features=Translate,MediaRouter,OptimizationHints",
        "--hide-scrollbars",
        "--block-new-web-contents",
        &proxy,
        "--proxy-bypass-list=<-loopback>",
        "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
        "about:blank",
    ];
    std::iter::once(user_data)
        .chain(rest.into_iter().map(Into::into))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_browser_starts_without_its_network_limit_or_with_sound() {
        let flags: Vec<String> = flags(Path::new("data"), 4711)
            .iter()
            .map(|flag| flag.to_string_lossy().into_owned())
            .collect();
        // Every word about a proxy: the job's own, and this computer's addresses through it too.
        let proxy: Vec<&String> = flags.iter().filter(|it| it.contains("proxy")).collect();
        assert_eq!(
            proxy,
            [
                "--proxy-server=http://127.0.0.1:4711",
                "--proxy-bypass-list=<-loopback>"
            ]
        );
        assert!(flags.iter().any(|it| it == "--mute-audio"));
        for way_around in ["sandbox", "--remote-debugging", "--disable-web-security"] {
            assert!(
                !flags.iter().any(|it| it.contains(way_around)),
                "{way_around}"
            );
        }
    }
}
