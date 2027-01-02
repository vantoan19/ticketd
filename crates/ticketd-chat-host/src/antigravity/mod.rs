//! A person's Chat on their installed Antigravity ACP server.
mod background;
mod brain;
mod models;
mod runtime;
mod settings;
mod steps;
mod usage;

#[cfg(test)]
pub(crate) mod tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use async_trait::async_trait;
use ticketd_core::ChatAttachmentContent;
use ticketd_core::harnesses::ANTIGRAVITY;

use crate::OPTIONS_TTL;
use crate::cli::{HarnessBinary, Locator};
use crate::install::parse_version;
use crate::stdio::{Serving, spawn_configured};
use crate::{
    Capabilities, Capability, Harness, HarnessAdapter, HarnessOptions, HarnessUsage, Inspection,
    ModelChoice, OpenRequest, OpenedRuntime, Problem, ProblemKind, Refusal, Setting,
    SteeringBehavior, UsageState,
};

pub(crate) use steps::read_steps;

pub(crate) const MINIMUM_VERSION: (u64, u64, u64) = (1, 5, 2);
pub(super) const DISABLE_AUTO_UPDATE: (&str, &str) = ("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
/// The oldest version known to take `--add-dir`. An older one may exit on the flag,
/// and ticketd answers its file requests in the scratchpad itself (ADR 0079).
const ADD_DIR_MINIMUM_VERSION: (u64, u64, u64) = (1, 6, 4);
const REQUIREMENT: &str = "Antigravity CLI 1.5.2 or newer";
/// Antigravity's native question tool. Over ACP, agy writes the question straight into
/// `agent_message_chunk` instead of requesting an interactive reply, so it has no step row.
pub(super) const QUESTION_TOOL: &str = "ask_question";

pub(crate) fn make_adapter(
    resources: &crate::HostResources,
) -> Result<Arc<dyn HarnessAdapter>, Problem> {
    let locator = resources.locator.clone().unwrap_or_else(Locator::shared);
    Ok(Arc::new(Antigravity {
        locator,
        models_cache: Mutex::default(),
    }))
}

struct CachedModels {
    executable: PathBuf,
    version: String,
    models: Vec<ModelChoice>,
    stored_at: Instant,
}

#[derive(Default)]
struct ModelsCache {
    generation: u64,
    entry: Option<CachedModels>,
}

struct Antigravity {
    locator: Arc<Locator>,
    models_cache: Mutex<ModelsCache>,
}

impl Default for Antigravity {
    fn default() -> Self {
        Self {
            locator: Locator::shared(),
            models_cache: Mutex::default(),
        }
    }
}

impl Antigravity {
    fn cached_models(
        &self,
        executable: &Path,
        version: &str,
        now: Instant,
    ) -> Option<Vec<ModelChoice>> {
        let mut guard = self
            .models_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let entry = guard.entry.as_ref()?;
        if entry.executable == executable
            && entry.version == version
            && now.saturating_duration_since(entry.stored_at) < OPTIONS_TTL
        {
            return Some(entry.models.clone());
        }
        guard.entry = None;
        None
    }

    fn models_generation(&self) -> u64 {
        self.models_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .generation
    }

    fn store_models_if_current(
        &self,
        generation: u64,
        executable: PathBuf,
        version: String,
        models: Vec<ModelChoice>,
        now: Instant,
    ) {
        let mut guard = self
            .models_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.generation == generation {
            guard.entry = Some(CachedModels {
                executable,
                version,
                models,
                stored_at: now,
            });
        }
    }

    fn clear_models(&self) {
        let mut guard = self
            .models_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.generation = guard.generation.wrapping_add(1);
        guard.entry = None;
    }

    async fn options_with_loader<F, Fut>(
        &self,
        installation: Installation,
        now: Instant,
        loader: F,
    ) -> Result<HarnessOptions, String>
    where
        F: FnOnce(PathBuf) -> Fut,
        Fut: std::future::Future<Output = Result<Vec<ModelChoice>, String>>,
    {
        let listed = match installation {
            Installation::Compatible {
                executable,
                version,
            } => {
                if let Some(cached) = self.cached_models(&executable, &version, now) {
                    Ok(cached)
                } else {
                    let generation = self.models_generation();
                    let result = loader(executable.clone()).await;
                    if let Ok(ref models) = result
                        && !models.is_empty()
                    {
                        self.store_models_if_current(
                            generation,
                            executable,
                            version,
                            models.clone(),
                            now,
                        );
                    }
                    result
                }
            }
            Installation::NotInstalled => {
                self.clear_models();
                Err("Antigravity CLI (agy) was not found".to_owned())
            }
            Installation::Incompatible { requirement, .. } => {
                self.clear_models();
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

    async fn options_at(&self, now: Instant) -> Result<HarnessOptions, String> {
        let installation = self.inspect_installation().await;
        self.options_with_loader(installation, now, |exe| async move {
            models::listed(&exe).await
        })
        .await
    }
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

/// What `agy` of this version is started with.
fn launch_args(version: &str, permission: &str, scratchpad: Option<&Path>) -> Vec<OsString> {
    let mut args = vec![OsString::from("acp")];
    if permission == settings::FULL {
        args.push("--dangerously-skip-permissions".into());
    }
    let adds = parse_version(version).is_some_and(|found| found >= ADD_DIR_MINIMUM_VERSION);
    if let Some(scratchpad) = scratchpad.filter(|_| adds) {
        args.extend(["--add-dir".into(), scratchpad.into()]);
    }
    args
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
        let Some(executable) = self
            .locator
            .find_harness_async(HarnessBinary::Antigravity)
            .await
        else {
            return Installation::NotInstalled;
        };
        let version = match self
            .locator
            .version(&executable, &[DISABLE_AUTO_UPDATE])
            .await
        {
            Ok(version) => version,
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

    async fn probe_target(&self, target: crate::HarnessTarget) -> crate::TargetProbe {
        if let Err(reason) = self.validate_target(target) {
            return crate::TargetProbe {
                inspection: Inspection::ProbeFailed { reason },
                usage: None,
                options: None,
            };
        }
        // Its own settings and rules decide what runs without a question, so a session
        // cannot be limited to the builder's draft (ADR 0119).
        if request.draft_only {
            return Err(problem(
                ProblemKind::PermissionUnavailable,
                "Antigravity cannot build a template. Use Claude Code or Codex.",
            ));
        }
        let (executable, version) = match self.inspect_installation().await {
            Installation::Compatible {
                executable,
                version,
            } => (executable, version),
            Installation::NotInstalled => {
                self.clear_models();
                return crate::TargetProbe {
                    inspection: Inspection::NotInstalled,
                    usage: None,
                    options: None,
                };
            }
            Installation::Incompatible {
                executable,
                version,
                requirement,
            } => {
                self.clear_models();
                return crate::TargetProbe {
                    inspection: Inspection::Incompatible {
                        executable,
                        version: Some(version),
                        requirement,
                    },
                    usage: None,
                    options: None,
                };
            }
            Installation::ProbeFailed { reason } => {
                return crate::TargetProbe {
                    inspection: Inspection::ProbeFailed { reason },
                    usage: None,
                    options: None,
                };
            }
        };
        let (login, usage) = if usage::supports_usage_command(&version) {
            let login_fut = usage::probe_login_status(&executable);
            let usage_fut = usage::probe_usage(&executable, &version);
            tokio::pin!(login_fut);
            tokio::pin!(usage_fut);
            let mut usage_ready: Option<HarnessUsage> = None;
            let login = loop {
                tokio::select! {
                    login = &mut login_fut => break login,
                    usage = &mut usage_fut, if usage_ready.is_none() => {
                        usage_ready = Some(usage);
                    }
                }
            };
            let usage = match login {
                crate::LoginState::SignedIn => Some(match usage_ready {
                    Some(usage) => usage,
                    None => usage_fut.await,
                }),
                crate::LoginState::SignedOut => Some(HarnessUsage::empty(UsageState::SignedOut)),
                crate::LoginState::NonSubscription => {
                    Some(HarnessUsage::empty(UsageState::NotReported))
                }
                crate::LoginState::Unknown => None,
            };
            (login, usage)
        } else {
            let login = usage::probe_login_status(&executable).await;
            let usage = match login {
                crate::LoginState::SignedIn => {
                    Some(usage::probe_usage(&executable, &version).await)
                }
                crate::LoginState::SignedOut => Some(HarnessUsage::empty(UsageState::SignedOut)),
                crate::LoginState::NonSubscription => {
                    Some(HarnessUsage::empty(UsageState::NotReported))
                }
                crate::LoginState::Unknown => None,
            };
            (login, usage)
        };
        crate::TargetProbe {
            inspection: Inspection::Installed {
                executable,
                version: Some(version),
                login,
                capabilities: capabilities(),
            },
            usage,
            options: None,
        }
    }

    async fn inspect(&self) -> Inspection {
        // Its own settings and rules decide what runs without a question, so a session
        // cannot be limited to the builder's draft (ADR 0119).
        if request.draft_only {
            return Err(problem(
                ProblemKind::PermissionUnavailable,
                "Antigravity cannot build a template. Use Claude Code or Codex.",
            ));
        }
        let (executable, version) = match self.inspect_installation().await {
            Installation::Compatible {
                executable,
                version,
            } => (executable, version),
            Installation::NotInstalled => {
                self.clear_models();
                return Inspection::NotInstalled;
            }
            Installation::Incompatible {
                executable,
                version,
                requirement,
            } => {
                self.clear_models();
                return Inspection::Incompatible {
                    executable,
                    version: Some(version),
                    requirement,
                };
            }
            Installation::ProbeFailed { reason } => return Inspection::ProbeFailed { reason },
        };
        let login = usage::probe_login_status(&executable).await;
        Inspection::Installed {
            executable,
            version: Some(version),
            login,
            capabilities: capabilities(),
        }
    }

    async fn read_usage(&self) -> HarnessUsage {
        match self.inspect_installation().await {
            Installation::Compatible {
                executable,
                version,
            } => usage::probe_usage(&executable, &version).await,
            Installation::NotInstalled | Installation::Incompatible { .. } => {
                self.clear_models();
                HarnessUsage::empty(UsageState::Unavailable)
            }
            Installation::ProbeFailed { .. } => HarnessUsage::empty(UsageState::Unavailable),
        }
    }

    async fn options(&self) -> Result<HarnessOptions, String> {
        self.options_at(Instant::now()).await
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
        // Its own settings and rules decide what runs without a question, so a session
        // cannot be limited to the builder's draft (ADR 0119).
        if request.draft_only {
            return Err(problem(
                ProblemKind::PermissionUnavailable,
                "Antigravity cannot build a template. Use Claude Code or Codex.",
            ));
        }
        let (executable, version) = match self.inspect_installation().await {
            Installation::Compatible {
                executable,
                version,
            } => (executable, version),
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
        let args = launch_args(&version, &permission, request.scratchpad.as_deref());
        let io = spawn_configured(
            &executable,
            &[],
            Serving::of(&request),
            self.harness(),
            Some(folder),
            |command| {
                // For this process only: the person's Antigravity settings are not touched.
                command
                    .args(&args)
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
        real: Arc::new(Antigravity::default()),
        capabilities: capabilities(),
        open: |io, request| {
            Box::pin(async move {
                let permission = opening_permission(&request);
                runtime::open(io, request, permission).await
            })
        },
    }
}

#[cfg(test)]
pub(crate) fn adapter_for_conformance() -> Arc<dyn HarnessAdapter> {
    Arc::new(Antigravity::default())
}

#[cfg(test)]
mod launch_tests {
    use std::path::Path;

    use super::{launch_args, settings};

    #[test]
    fn the_scratchpad_is_added_only_for_a_version_that_takes_the_flag() {
        let folder = Some(Path::new("/tmp/pad"));
        assert_eq!(launch_args("agy 1.6.3", settings::OWN, folder), ["acp"]);
        assert_eq!(
            launch_args("agy 1.6.4", settings::OWN, folder),
            ["acp", "--add-dir", "/tmp/pad"]
        );
        assert_eq!(
            launch_args("agy 1.5.2", settings::FULL, folder),
            ["acp", "--dangerously-skip-permissions"]
        );
        assert_eq!(launch_args("agy 2.0.0", settings::OWN, None), ["acp"]);
    }
}

#[cfg(test)]
mod models_cache_tests {
    #![allow(clippy::unwrap_used)]

    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::{Antigravity, Installation};
    use crate::{ModelChoice, OPTIONS_TTL, SettingOption};

    fn model(id: &str) -> ModelChoice {
        ModelChoice {
            model: SettingOption {
                id: id.to_owned(),
                label: id.to_owned(),
                description: None,
                is_default: true,
                resolved: None,
                permission: None,
                allowed: true,
            },
            efforts: Vec::new(),
            runs_as: None,
        }
    }

    #[tokio::test]
    async fn models_cache_reuses_within_ttl_invalidates_on_version_change_and_skips_errors() {
        let adapter = Antigravity::default();
        let exe = PathBuf::from("/fake/agy");
        let base = Instant::now();
        let calls = Arc::new(AtomicUsize::new(0));
        let compat = |version: &str| Installation::Compatible {
            executable: exe.clone(),
            version: version.to_owned(),
        };

        let load = |reply: Result<Vec<ModelChoice>, String>| {
            let calls = Arc::clone(&calls);
            move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                let reply = reply.clone();
                async move { reply }
            }
        };

        // Failed and empty lists are never cached.
        let err = adapter
            .options_with_loader(compat("1.5.22"), base, load(Err("boom".into())))
            .await
            .unwrap();
        assert_eq!(err.model_list_error.as_deref(), Some("boom"));
        let empty = adapter
            .options_with_loader(compat("1.5.22"), base, load(Ok(Vec::new())))
            .await
            .unwrap();
        assert!(empty.models.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Non-empty list caches within OPTIONS_TTL for the same (executable, version).
        let first = adapter
            .options_with_loader(compat("1.5.22"), base, load(Ok(vec![model("gemini-a")])))
            .await
            .unwrap();
        assert_eq!(first.models.len(), 1);
        assert!(first.models[0].model.is_default);
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        let hit = adapter
            .options_with_loader(
                compat("1.5.22"),
                base + Duration::from_secs(1),
                load(Ok(vec![model("should-not-load")])),
            )
            .await
            .unwrap();
        assert_eq!(hit.models[0].model.id, "gemini-a");
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // Expiry at OPTIONS_TTL reloads.
        let refreshed = adapter
            .options_with_loader(
                compat("1.5.22"),
                base + OPTIONS_TTL,
                load(Ok(vec![model("gemini-b")])),
            )
            .await
            .unwrap();
        assert_eq!(refreshed.models[0].model.id, "gemini-b");
        assert_eq!(calls.load(Ordering::SeqCst), 4);

        // Version change invalidates immediately even before OPTIONS_TTL.
        let upgraded = adapter
            .options_with_loader(
                compat("1.6.3"),
                base + OPTIONS_TTL + Duration::from_secs(1),
                load(Ok(vec![model("gemini-c")])),
            )
            .await
            .unwrap();
        assert_eq!(upgraded.models[0].model.id, "gemini-c");
        assert_eq!(calls.load(Ordering::SeqCst), 5);

        // Executable path change invalidates even with the same version.
        let other_exe = PathBuf::from("/other/agy");
        let relocated = adapter
            .options_with_loader(
                Installation::Compatible {
                    executable: other_exe.clone(),
                    version: "1.6.3".to_owned(),
                },
                base + OPTIONS_TTL + Duration::from_secs(2),
                load(Ok(vec![model("gemini-d")])),
            )
            .await
            .unwrap();
        assert_eq!(relocated.models[0].model.id, "gemini-d");
        assert_eq!(calls.load(Ordering::SeqCst), 6);

        // Incompatible and NotInstalled both clear the cache.
        let _ = adapter
            .options_with_loader(
                Installation::Incompatible {
                    executable: other_exe.clone(),
                    version: "1.5.0".to_owned(),
                    requirement: "1.5.2".to_owned(),
                },
                base + OPTIONS_TTL + Duration::from_secs(3),
                load(Ok(vec![model("unused")])),
            )
            .await
            .unwrap();
        assert!(
            adapter
                .cached_models(&other_exe, "1.6.3", base + OPTIONS_TTL)
                .is_none()
        );

        adapter.store_models_if_current(
            adapter.models_generation(),
            exe.clone(),
            "1.6.3".to_owned(),
            vec![model("gemini-e")],
            base,
        );
        let _ = adapter
            .options_with_loader(
                Installation::NotInstalled,
                base + OPTIONS_TTL + Duration::from_secs(4),
                load(Ok(vec![model("unused")])),
            )
            .await
            .unwrap();
        assert!(adapter.cached_models(&exe, "1.6.3", base).is_none());

        // A stale in-flight load cannot repopulate after clear_models().
        let stale_gen = adapter.models_generation();
        adapter.clear_models();
        adapter.store_models_if_current(
            stale_gen,
            exe.clone(),
            "1.6.3".to_owned(),
            vec![model("stale")],
            base,
        );
        assert!(adapter.cached_models(&exe, "1.6.3", base).is_none());
    }
}
