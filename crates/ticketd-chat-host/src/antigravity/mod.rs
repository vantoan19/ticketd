//! A person's Chat on their installed Antigravity ACP server.
mod background;
mod brain;
mod models;
mod runtime;
mod settings;
mod steps;

#[cfg(test)]
pub(crate) mod tests;

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use async_trait::async_trait;
use ticketd_core::ChatAttachmentContent;
use ticketd_core::harnesses::ANTIGRAVITY;

use crate::install::{LaunchEnvironment, Os, is_executable, parse_version};
use crate::stdio::{Serving, spawn_configured, version_output};
use crate::{
    Capabilities, Capability, Harness, HarnessAdapter, HarnessOptions, Inspection, LoginState,
    OpenRequest, OpenedRuntime, Problem, ProblemKind, Refusal, Setting, SteeringBehavior,
};

pub(crate) use steps::read_steps;

pub(crate) const MINIMUM_VERSION: (u64, u64, u64) = (1, 5, 2);
pub(super) const DISABLE_AUTO_UPDATE: (&str, &str) = ("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
const REQUIREMENT: &str = "Antigravity CLI 1.5.2 or newer";
/// Antigravity's native question tool. Over ACP, agy writes the question straight into
/// `agent_message_chunk` instead of requesting an interactive reply, so it has no step row.
pub(super) const QUESTION_TOOL: &str = "ask_question";

pub(crate) fn make_adapter(_: &crate::HostResources) -> Result<Arc<dyn HarnessAdapter>, Problem> {
    Ok(Arc::new(Antigravity))
}

struct Antigravity;

fn executable() -> Option<PathBuf> {
    let environment = LaunchEnvironment::current();
    let os = Os::current();
    let name = if os == Os::Windows { "agy.exe" } else { "agy" };
    let terminal_path = (os != Os::Windows)
        .then(crate::cli::cached_terminal_path)
        .flatten();
    let mut directories = crate::cli::path_directories(
        [
            terminal_path.as_deref().map(OsStr::new),
            environment.path.as_deref(),
        ]
        .into_iter()
        .flatten(),
    );
    directories.extend(environment.home.map(|home| home.join(".local/bin")));
    if os == Os::Mac {
        // Finder launches can lack the shell profile and both Homebrew prefixes.
        directories.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    directories
        .into_iter()
        .map(|directory| directory.join(name))
        .filter(|candidate| is_executable(candidate))
        .find_map(|candidate| std::path::absolute(candidate).ok())
}

fn capabilities() -> Capabilities {
    // Every version that passes the minimum (1.5.2) is past 1.5.0, where a Prompt sent
    // while another runs is taken as more input to the same work. Antigravity keeps the
    // tools and sub-agents it has running.
    Capabilities {
        steering: Capability::Supported {
            behavior: SteeringBehavior {
                interrupts_tools: false,
            },
            evidence: "a concurrent `session/prompt` runs without `session/cancel` and leaves \
                       running tools and sub-agents alone; live-verified on agy 1.5.20"
                .to_owned(),
        },
    }
}

/// The permission a session opens with: the pick, else what the Chat's record kept,
/// else Antigravity's own.
fn opening_permission(request: &OpenRequest) -> String {
    let recorded = settings::Record::read(request.recorded_settings.as_deref());
    request
        .settings
        .permission
        .clone()
        .or(recorded.permission)
        .unwrap_or_else(|| settings::OWN.to_owned())
}

fn problem(kind: ProblemKind, message: impl Into<String>) -> Problem {
    Problem {
        kind,
        message: message.into(),
        detail: None,
        resets_at: None,
    }
}

enum Installation {
    Compatible {
        executable: PathBuf,
        version: String,
    },
    NotInstalled,
    Incompatible {
        executable: PathBuf,
        version: String,
        requirement: String,
    },
    ProbeFailed {
        reason: String,
    },
}

impl Antigravity {
    /// Locates `agy` and verifies its version without probing sign-in.
    async fn inspect_installation(&self) -> Installation {
        // The first lookup can wait for the login shell.
        let executable = match tokio::task::spawn_blocking(executable).await {
            Ok(Some(executable)) => executable,
            Ok(None) => return Installation::NotInstalled,
            Err(error) => {
                return Installation::ProbeFailed {
                    reason: format!("Could not search for Antigravity: {error}"),
                };
            }
        };
        let version = match version_output(&executable, &[DISABLE_AUTO_UPDATE]).await {
            Ok(version) => version.trim().to_owned(),
            Err(reason) => return Installation::ProbeFailed { reason },
        };
        match parse_version(&version) {
            Some(found) if found >= MINIMUM_VERSION => Installation::Compatible {
                executable,
                version,
            },
            Some(_) => Installation::Incompatible {
                executable,
                version,
                requirement: REQUIREMENT.to_owned(),
            },
            None => Installation::ProbeFailed {
                reason: "Antigravity did not report a readable version".to_owned(),
            },
        }
    }
}

#[async_trait]
impl HarnessAdapter for Antigravity {
    fn harness(&self) -> Harness {
        &ANTIGRAVITY
    }

    fn attachment_refusal(&self, _: &[ChatAttachmentContent]) -> Option<Refusal> {
        // Only the ACP handshake establishes whether this runtime accepts images.
        None
    }

    async fn inspect(&self) -> Inspection {
        let (executable, version) = match self.inspect_installation().await {
            Installation::Compatible {
                executable,
                version,
            } => (executable, version),
            Installation::NotInstalled => return Inspection::NotInstalled,
            Installation::Incompatible {
                executable,
                version,
                requirement,
            } => {
                return Inspection::Incompatible {
                    executable,
                    version: Some(version),
                    requirement,
                };
            }
            Installation::ProbeFailed { reason } => return Inspection::ProbeFailed { reason },
        };
        let login = match spawn_configured(
            &executable,
            &["acp"],
            Serving::Nothing,
            self.harness(),
            None,
            |command| {
                command
                    .stderr(Stdio::null())
                    .env(DISABLE_AUTO_UPDATE.0, DISABLE_AUTO_UPDATE.1);
            },
        ) {
            Ok(io) => runtime::probe_login(io).await,
            Err(_) => LoginState::Unknown,
        };
        Inspection::Installed {
            executable,
            version: Some(version),
            login,
            capabilities: capabilities(),
        }
    }

    async fn options(&self) -> Result<HarnessOptions, String> {
        let listed = match self.inspect_installation().await {
            Installation::Compatible { executable, .. } => models::listed(&executable).await,
            Installation::NotInstalled => Err("Antigravity CLI (agy) was not found".to_owned()),
            Installation::Incompatible { requirement, .. } => {
                Err(format!("Install {requirement} to list models"))
            }
            Installation::ProbeFailed { reason } => Err(reason),
        };
        let (models, model_list_error) = match listed {
            Ok(models) => (models, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
        Ok(HarnessOptions {
            models,
            model_list_error,
            permission: self.permission_before_session(None, None),
        })
    }

    fn permission_before_session(
        &self,
        recorded: Option<&str>,
        picked: Option<&str>,
    ) -> Option<Setting> {
        let record = settings::Record::read(recorded);
        Some(settings::permission(
            &[],
            picked
                .or(record.permission.as_deref())
                .or(Some(settings::OWN)),
        ))
    }

    fn record_permission(&self, recorded: Option<&str>, value: &str) -> Option<String> {
        let mut record = settings::Record::read(recorded);
        record.permission = Some(value.to_owned());
        serde_json::to_string(&record).ok()
    }

    async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem> {
        if request.unattended.is_some() {
            return Err(problem(
                ProblemKind::PermissionUnavailable,
                "Antigravity is available only for Chats you drive.",
            ));
        }
        let executable = match self.inspect_installation().await {
            Installation::Compatible { executable, .. } => executable,
            Installation::NotInstalled => {
                return Err(problem(
                    ProblemKind::NotInstalled,
                    "Antigravity CLI (agy) was not found",
                ));
            }
            Installation::Incompatible { requirement, .. } => {
                return Err(problem(ProblemKind::IncompatibleVersion, requirement));
            }
            Installation::ProbeFailed { reason } => {
                return Err(problem(ProblemKind::Other, reason));
            }
        };
        let folder = &request.working_directory;
        let permission = opening_permission(&request);
        let args: &[&str] = if permission == settings::FULL {
            &["acp", "--dangerously-skip-permissions"]
        } else {
            &["acp"]
        };
        let io = spawn_configured(
            &executable,
            args,
            Serving::of(&request),
            self.harness(),
            Some(folder),
            |command| {
                command
                    .current_dir(folder)
                    .env(DISABLE_AUTO_UPDATE.0, DISABLE_AUTO_UPDATE.1);
            },
        )
        .map_err(|error| {
            problem(
                ProblemKind::Other,
                format!("Could not start Antigravity: {error}"),
            )
        })?;
        runtime::open(io, request, permission).await
    }
}

/// The real Antigravity runtime over scripted pipes, for `crate::host_script`.
#[cfg(test)]
pub(crate) fn scripted() -> crate::host_script::Runtime {
    crate::host_script::Runtime {
        real: Arc::new(Antigravity),
        capabilities: capabilities(),
        open: |io, request| {
            Box::pin(async move {
                let permission = opening_permission(&request);
                runtime::open(io, request, permission).await
            })
        },
    }
}
