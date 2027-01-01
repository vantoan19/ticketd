//! How a step is done. The driver never decides whether a step is allowed: it reaches the browser
//! only through the gate.

use std::{
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use serde_json::Value;
use ticketd_process::OwnedGroup;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::Instant,
};
use uuid::Uuid;

use crate::launcher::refused_by_windows;
use crate::programs::{Programs, contained};

/// One command of agent-browser with its arguments, such as `["click", "@e3"]`.
pub type Step = Vec<String>;

/// Replies larger than this are no replies to our steps.
const LIMIT: usize = 8 << 20;
/// Output that is still on its way when the program has ended.
const DRAIN: Duration = Duration::from_millis(100);
/// How long the driver waits until a page has loaded. Less than any caller's deadline, or the
/// caller would end a driver that only waits.
pub const LOADED_WITHIN: Duration = Duration::from_secs(12);
const END: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct StepReply {
    pub success: bool,
    /// What the step returned. It holds page text: never log it.
    pub result: Value,
    pub error: Option<String>,
    /// The step reached the driver's background program and no answer came back. It may have run.
    pub lost: bool,
}

#[derive(Debug)]
pub enum DriverError {
    /// The driver was ended earlier.
    Gone,
    TimedOut,
    /// It answered with something other than one reply for each step.
    BadReply,
    /// Windows didn't let it start: a company policy, a virus scanner, or missing rights.
    Refused,
    Io(io::Error),
}

impl std::fmt::Display for DriverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Gone => "the browser's driver has ended",
            Self::TimedOut => "the step did not finish in time",
            Self::BadReply => "the browser's driver answered in an unexpected way",
            Self::Refused => "Windows didn't let the browser's driver start",
            Self::Io(_) => "the browser's driver could not be run",
        })
    }
}

impl std::error::Error for DriverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

pub trait Driver {
    /// Runs the steps in order and stops after the first that fails. A step that failed is a reply,
    /// not an error: after an error the driver is ended and runs nothing more.
    fn run(
        &mut self,
        steps: &[Step],
        deadline: Instant,
    ) -> impl Future<Output = Result<Vec<StepReply>, DriverError>> + Send;
}

/// agent-browser, through its public command. Its background program lives in a group of its own, so
/// ending it leaves the browser and the page alone.
pub struct AgentBrowser {
    program: PathBuf,
    folder: PathBuf,
    gate: String,
    session: String,
    group: Option<OwnedGroup>,
    started: bool,
}

impl AgentBrowser {
    /// `folder` is the job's folder, `gate` the address of a gate that no driver used before.
    pub fn new(programs: &Programs, folder: &Path, gate: String) -> io::Result<Self> {
        std::fs::write(folder.join("empty.json"), "{}")?;
        Ok(Self {
            program: programs.driver.clone(),
            folder: folder.to_owned(),
            gate,
            session: format!("s{}", &Uuid::new_v4().simple().to_string()[..16]),
            group: Some(OwnedGroup::new()?),
            started: false,
        })
    }

    /// Ends the command and the background program. Returns when both are gone.
    pub async fn end(&mut self) {
        if let Some(group) = self.group.take() {
            match tokio::time::timeout(END, group.end()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, "could not end the browser's driver"),
                Err(_) => tracing::warn!("the browser's driver did not end in time"),
            }
        }
    }

    async fn batch(&self, steps: &[Step]) -> Result<Vec<StepReply>, DriverError> {
        let group = self.group.as_ref().ok_or(DriverError::Gone)?;
        let mut command = contained(&self.program, &self.folder);
        command
            .args(["--session", &self.session, "batch", "--json", "--bail"])
            .env("AGENT_BROWSER_CONFIG", self.folder.join("empty.json"))
            .env("AGENT_BROWSER_SOCKET_DIR", &self.folder)
            .env("AGENT_BROWSER_CDP", &self.gate)
            .env(
                "AGENT_BROWSER_DEFAULT_TIMEOUT",
                LOADED_WITHIN.as_millis().to_string(),
            )
            .env("AGENT_BROWSER_NO_VERSION_CHECK", "1")
            .env("AGENT_BROWSER_DISABLE_VERSION_CHECK", "1")
            .env("AGENT_BROWSER_NO_AUTO_DIALOG", "1")
            .env("AGENT_BROWSER_DOWNLOAD_PATH", &self.folder)
            // It attaches and never launches. Should it try anyway, it finds no browser, least of
            // all the person's Chrome.
            .env(
                "AGENT_BROWSER_EXECUTABLE_PATH",
                self.folder.join("no-browser-here.exe"),
            )
            .env("DO_NOT_TRACK", "1")
            .env("NO_PROXY", "127.0.0.1,localhost")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = group.spawn(command).map_err(|error| {
            if refused_by_windows(&error) {
                DriverError::Refused
            } else {
                DriverError::Io(error)
            }
        })?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin(), child.stdout()) else {
            return Err(DriverError::Io(io::Error::other("the driver has no pipes")));
        };
        let input = serde_json::to_vec(steps).map_err(|error| DriverError::Io(error.into()))?;
        stdin.write_all(&input).await.map_err(DriverError::Io)?;
        drop(stdin);

        let mut output = Vec::new();
        {
            let mut stdout = stdout.take(LIMIT as u64 + 1);
            let read = stdout.read_to_end(&mut output);
            tokio::pin!(read);
            let mut read_all = false;
            loop {
                tokio::select! {
                    result = &mut read, if !read_all => {
                        result.map_err(DriverError::Io)?;
                        read_all = true;
                    }
                    status = child.wait() => {
                        status.map_err(DriverError::Io)?;
                        break;
                    }
                }
            }
            // The background program may keep the pipe open, so its end can't be waited for.
            if !read_all && let Ok(result) = tokio::time::timeout(DRAIN, read).await {
                result.map_err(DriverError::Io)?;
            }
        }
        if output.len() > LIMIT {
            return Err(DriverError::BadReply);
        }
        replies(steps, &output).ok_or(DriverError::BadReply)
    }
}

impl Driver for AgentBrowser {
    async fn run(
        &mut self,
        steps: &[Step],
        deadline: Instant,
    ) -> Result<Vec<StepReply>, DriverError> {
        if steps.is_empty() {
            return Ok(Vec::new());
        }
        // agent-browser starts a stream server that takes input from any program. Off before the
        // first page.
        let mut all = Vec::new();
        if !self.started {
            all.push(vec!["stream".to_owned(), "disable".to_owned()]);
        }
        let own = all.len();
        all.extend_from_slice(steps);
        let outcome = tokio::time::timeout_at(deadline, self.batch(&all))
            .await
            .unwrap_or(Err(DriverError::TimedOut));
        let outcome = outcome.and_then(|mut replies| {
            if replies.len() <= own && own > 0 {
                return Err(DriverError::BadReply);
            }
            replies.drain(..own);
            Ok(replies)
        });
        match outcome {
            Ok(replies) => {
                self.started = true;
                Ok(replies)
            }
            Err(error) => {
                self.end().await;
                Err(error)
            }
        }
    }
}

/// One reply for each step in order, fewer only when the last one failed.
fn replies(steps: &[Step], output: &[u8]) -> Option<Vec<StepReply>> {
    let raw: Vec<Value> = serde_json::from_slice(output).ok()?;
    let mut replies = Vec::with_capacity(raw.len());
    for (step, mut reply) in steps.iter().zip(raw.iter().cloned()) {
        if reply["command"] != serde_json::json!(step) {
            return None;
        }
        replies.push(StepReply {
            success: reply["success"].as_bool()?,
            result: reply["result"].take(),
            error: reply["error"].as_str().map(str::to_owned),
            lost: reply["code"] == "outcome_unknown",
        });
    }
    let complete = raw.len() == steps.len()
        || (raw.len() < steps.len() && replies.last().is_some_and(|last| !last.success));
    complete.then_some(replies)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows refuses to run a folder as it refuses a blocked program.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_driver_that_windows_refuses_is_told_apart() {
        let folder = tempfile::tempdir().unwrap();
        let programs = Programs {
            driver: folder.path().to_owned(),
            browser: folder.path().to_owned(),
        };
        let mut driver =
            AgentBrowser::new(&programs, folder.path(), "ws://127.0.0.1:1/".to_owned()).unwrap();
        let steps = [vec!["snapshot".to_owned()]];
        let ran = driver.run(&steps, Instant::now() + END).await;
        driver.end().await;
        assert!(matches!(ran, Err(DriverError::Refused)), "{ran:?}");
    }

    #[test]
    fn a_reply_for_another_step_or_a_missing_one_is_refused() {
        let steps = [vec!["a".to_owned()], vec!["b".to_owned()]];
        let check = |output: &str| replies(&steps, output.as_bytes()).map(|replies| replies.len());
        let a = r#"{"command":["a"],"success":true,"result":{}}"#;
        let failed = r#"{"command":["a"],"success":false,"error":"no"}"#;
        let b = r#"{"command":["b"],"success":true,"result":null}"#;
        assert_eq!(check(&format!("[{a},{b}]")), Some(2));
        assert_eq!(check(&format!("[{failed}]")), Some(1));
        assert_eq!(check(&format!("[{a}]")), None);
        assert_eq!(check(&format!("[{b},{a}]")), None);
        assert_eq!(check(&format!("[{a},{b},{b}]")), None);
        let lost = r#"[{"command":["a"],"success":false,"error":"no","code":"outcome_unknown"}]"#;
        assert!(replies(&steps, lost.as_bytes()).unwrap()[0].lost);
        assert_eq!(check("[]"), None);
        assert_eq!(check("Error: no"), None);
    }
}
