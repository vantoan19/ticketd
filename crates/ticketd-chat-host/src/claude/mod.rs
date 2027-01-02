//! The Claude Code adapter: ticketd's packaged Agent SDK bridge over structured
//! stdio, always driving the user's installed official Claude Code.
//!
//! Claude Code keeps its own sign-in, settings, instructions, skills, plugins, hooks,
//! MCP servers and permission mode. For a person's Chat the adapter passes only the
//! working directory, the executable it found and the session to resume. For an
//! unattended session (an Automation run) it also passes the agent's model, allowed
//! tools and turn limit; Claude Code denies what is not allowed instead of asking,
//! and the person's own settings files are left out so they cannot allow more. It
//! never reads credentials. It asks for permissions to be skipped (Full access) only
//! when the person picked that for their Chat, never for an unattended session.

mod background;
mod report;
mod runtime;
mod session;
mod steps;

pub use steps::read_claude_steps;
pub(crate) use steps::read_patches;
#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use async_trait::async_trait;
use serde_json::{Value, json};
use ticketd_core::ChatAttachmentContent;

use crate::cli::{HarnessBinary, Locator};
use crate::install::parse_version;
#[cfg(test)]
use crate::install::{LaunchEnvironment, Os};
use crate::stdio::{Serving, spawn, spawn_configured};
use crate::{
    Capabilities, Capability, HandoverAccountProbe, Harness, HarnessAdapter, HarnessOptions,
    HarnessUsage, Inspection, LoginState, OpenRequest, OpenedRuntime, Problem, ProblemKind,
    ProviderDetail, Refusal, Setting, SteeringBehavior, Unattended, UsageState,
};

use runtime::Options;

// The Claude API limits each image to 10 MB after base64 encoding.
const MAX_ENCODED_IMAGE_BYTES: usize = 10_000_000;

fn attachment_refusal(attachments: &[ChatAttachmentContent]) -> Option<Refusal> {
    attachments
        .iter()
        .any(|attachment| {
            attachment.is_image()
                && attachment.bytes().len().div_ceil(3) > MAX_ENCODED_IMAGE_BYTES / 4
        })
        .then_some(Refusal::ImageInputTooLarge)
}

/// File name of the bridge without its extension. Tauri ships it as a sidecar, so the
/// host passes `<folder of the application executable>/<this name>` (`.exe` on
/// Windows) to [`ClaudeAdapter::new`].
pub const BRIDGE_SIDECAR_NAME: &str = "ticketd-chat-bridge-claude";

pub(crate) fn make_adapter(
    resources: &crate::HostResources,
) -> Result<Arc<dyn HarnessAdapter>, Problem> {
    let missing = |message: &str| Problem {
        kind: ProblemKind::NotInstalled,
        message: message.to_owned(),
        detail: None,
        resets_at: None,
    };
    let folder = resources.executable_directory.as_ref().ok_or_else(|| {
        missing("Claude Code is unavailable: ticketd could not find its own folder to look for its Claude bridge.")
    })?;
    let bridge = folder.join(format!(
        "{BRIDGE_SIDECAR_NAME}{}",
        std::env::consts::EXE_SUFFIX
    ));
    if bridge.is_file() {
        let locator = resources.locator.clone().unwrap_or_else(Locator::shared);
        Ok(Arc::new(ClaudeAdapter::new(bridge).with_locator(locator)))
    } else {
        Err(missing(
            "Claude Code is unavailable: ticketd's Claude bridge is missing from this installation. Reinstall ticketd to restore it.",
        ))
    }
}

use crate::OPTIONS_TTL;

/// Hosts Chats on the Claude Code installation found in the launch environment, or
/// on an executable the user selected, through the bridge at the given path.
#[derive(Debug, Clone)]
pub struct ClaudeAdapter {
    bridge: PathBuf,
    selected: Option<PathBuf>,
    locator: Arc<Locator>,
    /// What the last check found Claude Code offers, bound to its executable path and time.
    offered: Arc<Mutex<Option<(PathBuf, HarnessOptions, Instant)>>>,
    /// Shared by every bridge it starts, so they share what `inspect` found.
    options: Options,
}

impl ClaudeAdapter {
    /// `bridge` is the packaged bridge executable.
    pub fn new(bridge: impl Into<PathBuf>) -> Self {
        Self {
            bridge: bridge.into(),
            selected: None,
            locator: Locator::shared(),
            offered: Arc::default(),
            options: Options::default(),
        }
    }

    /// Uses this Claude Code executable instead of searching for one.
    pub fn with_executable(bridge: impl Into<PathBuf>, executable: impl Into<PathBuf>) -> Self {
        Self {
            bridge: bridge.into(),
            selected: Some(executable.into()),
            locator: Arc::new(Locator::in_memory()),
            offered: Arc::default(),
            options: Options::default(),
        }
    }

    /// Uses the supplied shared [`Locator`] for executable discovery.
    pub fn with_locator(mut self, locator: Arc<Locator>) -> Self {
        self.locator = locator;
        self
    }

    /// The installed Claude Code as an absolute path, which the bridge requires.
    async fn executable(&self) -> Option<PathBuf> {
        match &self.selected {
            Some(selected) => selected
                .is_file()
                .then(|| std::path::absolute(selected).ok())
                .flatten(),
            None => {
                self.locator
                    .find_harness_async(HarnessBinary::ClaudeCode)
                    .await
            }
        }
    }

    fn cached_offered(&self, executable: &Path, now: Instant) -> Option<HarnessOptions> {
        let mut guard = self.offered.lock().unwrap_or_else(PoisonError::into_inner);
        let (path, options, stored_at) = guard.as_ref()?;
        if path == executable && now.saturating_duration_since(*stored_at) < OPTIONS_TTL {
            return Some(options.clone());
        }
        *guard = None;
        None
    }

    fn store_offered(&self, executable: PathBuf, options: HarnessOptions, now: Instant) {
        *self.offered.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((executable, options, now));
    }

    fn clear_offered(&self) {
        *self.offered.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    async fn options_at(&self, now: Instant) -> Result<HarnessOptions, String> {
        let Some(executable) = self.executable().await else {
            self.clear_offered();
            return Err("Claude Code was not found".to_owned());
        };
        if let Some(options) = self.cached_offered(&executable, now) {
            return Ok(options);
        }
        let io = spawn(&self.bridge, &[], Serving::Nothing, self.harness(), None)
            .map_err(|error| self.bridge_problem(&error).message)?;
        let options = runtime::probe_options(io, &executable, self.options.clone()).await?;
        self.store_offered(executable, options.clone(), now);
        Ok(options)
    }
}

#[async_trait]
impl HarnessAdapter for ClaudeAdapter {
    fn read_step_picture(&self, chat_id: &str, id: &str, original: bool) -> Option<Vec<u8>> {
        self.options.pictures.read(chat_id, id, original)
    }

    fn list_step_pictures(&self, chat_id: &str) -> Vec<crate::StepPictureAvailability> {
        self.options.pictures.available(chat_id)
    }

    fn harness(&self) -> Harness {
        &ticketd_core::harnesses::CLAUDE_CODE
    }

    fn attachment_refusal(&self, attachments: &[ChatAttachmentContent]) -> Option<Refusal> {
        attachment_refusal(attachments)
    }

    fn combines_readiness_and_usage(&self) -> bool {
        true
    }

    async fn probe_target(&self, target: crate::HarnessTarget) -> crate::TargetProbe {
        if let Err(reason) = self.validate_target(target) {
            return crate::TargetProbe {
                inspection: Inspection::ProbeFailed { reason },
                usage: None,
                options: None,
            };
        }
        let Some(executable) = self.executable().await else {
            self.clear_offered();
            return crate::TargetProbe {
                inspection: Inspection::NotInstalled,
                usage: None,
                options: None,
            };
        };
        // This combined probe reads account/usage info; discard stderr per ADR 0017.
        match spawn_configured(
            &self.bridge,
            &[],
            Serving::Nothing,
            self.harness(),
            None,
            |command| {
                command.stderr(Stdio::null());
            },
        ) {
            Ok(io) => {
                let (inspection, usage, offered) =
                    runtime::probe_combined(io, &executable, self.options.clone()).await;
                match offered.as_ref().and_then(|res| res.as_ref().ok()) {
                    Some(options) => {
                        self.store_offered(executable, options.clone(), Instant::now())
                    }
                    None => self.clear_offered(),
                }
                crate::TargetProbe {
                    inspection,
                    usage,
                    options: offered,
                }
            }
            Err(error) => crate::TargetProbe {
                inspection: Inspection::ProbeFailed {
                    reason: self.bridge_problem(&error).message,
                },
                usage: None,
                options: None,
            },
        }
    }

    async fn probe_handover_account(&self, nonce: uuid::Uuid) -> HandoverAccountProbe {
        let Some(executable) = self.executable().await else {
            return HandoverAccountProbe::without_binding(LoginState::Unknown, None);
        };
        // Same account observation as the cached preview, without requesting quota.
        let Ok(io) = spawn_configured(
            &self.bridge,
            &[],
            Serving::Nothing,
            self.harness(),
            None,
            |command| {
                command.stderr(Stdio::null());
            },
        ) else {
            return HandoverAccountProbe::without_binding(LoginState::Unknown, None);
        };
        runtime::probe_handover_account(io, &executable, self.options.clone(), nonce).await
    }

    async fn inspect(&self) -> Inspection {
        let Some(executable) = self.executable().await else {
            self.clear_offered();
            return Inspection::NotInstalled;
        };
        match spawn(&self.bridge, &[], Serving::Nothing, self.harness(), None) {
            Ok(io) => {
                let (inspection, offered) =
                    runtime::probe(io, &executable, self.options.clone()).await;
                match offered.and_then(Result::ok) {
                    Some(options) => self.store_offered(executable, options, Instant::now()),
                    None => self.clear_offered(),
                }
                inspection
            }
            Err(error) => Inspection::ProbeFailed {
                reason: self.bridge_problem(&error).message,
            },
        }
    }

    async fn read_usage(&self) -> HarnessUsage {
        let Some(executable) = self.executable().await else {
            return HarnessUsage::empty(UsageState::Unavailable);
        };
        // This is an account probe. Do not capture its stderr in diagnostics.
        match spawn_configured(
            &self.bridge,
            &[],
            Serving::Nothing,
            self.harness(),
            None,
            |command| {
                command.stderr(Stdio::null());
            },
        ) {
            Ok(io) => runtime::probe_usage(io, &executable, self.options.clone()).await,
            Err(_) => HarnessUsage::empty(UsageState::Unavailable),
        }
    }

    async fn options(&self) -> Result<HarnessOptions, String> {
        self.options_at(Instant::now()).await
    }

    async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem> {
        let executable = self.executable().await.ok_or_else(not_installed)?;
        let io = spawn(
            &self.bridge,
            &[],
            Serving::of(&request),
            self.harness(),
            Some(&request.working_directory),
        )
        .map_err(|error| self.bridge_problem(&error))?;
        runtime::open_over(io, &request, &executable, self.options.clone()).await
    }

    /// The mode opening gives a person's Chat: the pick, else the offered mode its
    /// record kept, else "Ask before edits" for a Chat that ran before. Without a
    /// record Claude Code's own `defaultMode` would decide, which only a session shows.
    fn permission_before_session(
        &self,
        recorded: Option<&str>,
        picked: Option<&str>,
    ) -> Option<Setting> {
        let mode = picked
            .map(str::to_owned)
            .or_else(|| runtime::recorded_settings(recorded).permission)
            .or_else(|| recorded.map(|_| report::DEFAULT_PERMISSION_MODE.to_owned()))?;
        Some(report::permission_setting(mode))
    }

    fn record_permission(&self, recorded: Option<&str>, value: &str) -> Option<String> {
        runtime::record_reopen_with(recorded, "permission_mode", value)
    }
}

impl ClaudeAdapter {
    fn bridge_problem(&self, error: &std::io::Error) -> Problem {
        Problem {
            kind: ProblemKind::Other,
            message: format!(
                "Could not start ticketd's Claude bridge at {}: {error}",
                self.bridge.display()
            ),
            detail: Some(ProviderDetail::new("spawn", &error.to_string())),
            resets_at: None,
        }
    }
}

const NOT_FOR_STEPS: [&str; 9] = [
    "Workflow",
    "Monitor",
    "CronCreate",
    "CronDelete",
    "CronList",
    "SendMessage",
    "PublishPlugin",
    "ScheduleWakeup",
    "RemoteTrigger",
];

/// What the bridge is told for an unattended session. Claude Code runs in its
/// "don't ask" permission mode: a tool on `allowed_tools` runs, anything else is
/// denied without a prompt. The bridge loads none of the person's own Claude Code
/// settings for such a session, so this list is the whole of what the agent may do.
/// The tools of a switch that is off are also disallowed outright, which takes them
/// away from the agent: Claude Code would otherwise read files in the step's folder
/// without needing a rule.
///
/// A command rule matches the command as the agent wrote it, up to the `*` (Claude
/// Code's permissions documentation, "Bash" and "PowerShell"). The agent's main shell
/// is PowerShell on Windows and Bash elsewhere, so each command is allowed in both.
/// The ticketd CLI is allowed by its name only: its folder is first on the agent's
/// `PATH` (see `Serving`) and its context says to call it by name. A rule for its path
/// did not match as written in either shell (live check, #387 L1), so none is given.
pub(super) fn unattended_options(unattended: &Unattended) -> Value {
    let tools = &unattended.tools;
    let (mut allowed, mut disallowed) = (Vec::new(), Vec::<String>::new());
    // A file tool's bare name would allow it on any path (#387 3B1). The step's
    // folder is Claude Code's working directory, where reading needs no rule and
    // outside which the bridge has Claude Code refuse every file tool. So a switch
    // that is on allows reading by not taking it away, and editing by the one rule
    // for Edit, Write and NotebookEdit below the working directory (Claude Code's
    // permissions documentation, "Read and Edit"). Claude Code's `Edit` refuses a
    // file it has not read, so editing keeps `Read`; finding files stays with "read
    // files" (#387 M12, D15).
    for (on, names) in [
        (tools.read_files || tools.edit_files, ["Read"].as_slice()),
        (tools.read_files, &["Glob", "Grep", "LSP"]),
        (tools.edit_files, &["Edit", "Write", "NotebookEdit"]),
    ] {
        if !on {
            disallowed.extend(names.iter().map(|name| (*name).to_owned()));
        }
    }
    if tools.edit_files {
        allowed.push("Edit(./**)".to_owned());
    }
    let web = ["WebFetch", "WebSearch"].map(str::to_owned);
    if tools.use_web {
        allowed.extend(web);
    } else {
        disallowed.extend(web);
    }
    // No agent starts sub-agents (#613): the `Agent` tool needs no approval, so "don't
    // ask" does not stop it and an allowlist only auto-approves what it names. A deny
    // rule removes the tool, and Claude Code applies it inside sub-agents too. Runs
    // end at the first turn end, which would cut a background sub-agent off.
    disallowed.push("Agent".to_owned());
    // A step's access names the tools: nothing that starts other work, waits in the
    // background, writes to another session or publishes.
    if unattended.for_step {
        disallowed.extend(NOT_FOR_STEPS.map(str::to_owned));
    }
    const SHELLS: [&str; 2] = ["Bash", "PowerShell"];
    // The ticketd CLI is always allowed, by its name, with or without `.exe`.
    for command in ["ticketd", "ticketd.exe"] {
        allowed.extend(SHELLS.map(|shell| format!("{shell}({command} *)")));
    }
    // "Any command" is said outright: an empty list allows none.
    match (tools.run_commands, tools.any_command) {
        (false, _) => {}
        (true, true) => allowed.extend(SHELLS.map(str::to_owned)),
        (true, false) => {
            for command in &tools.allowed_commands {
                allowed.extend(SHELLS.map(|shell| format!("{shell}({command} *)")));
            }
        }
    }
    let mut options = json!({
        "allowed_tools": allowed,
        "disallowed_tools": disallowed,
        "max_turns": unattended.turn_limit,
    });
    if let Some(model) = &unattended.model {
        options["model"] = json!(model);
    }
    options
}

fn not_installed() -> Problem {
    Problem {
        kind: ProblemKind::NotInstalled,
        message: "Claude Code was not found. Install the official Claude Code, sign in by \
                  running `claude`, then recheck."
            .to_owned(),
        detail: None,
        resets_at: None,
    }
}

/// Where Claude Code may be, most specific first: `PATH` in order, then the folders
/// its installers use.
#[cfg(test)]
fn candidates(os: Os, environment: &LaunchEnvironment) -> Vec<PathBuf> {
    crate::cli::candidates_for(HarnessBinary::ClaudeCode, os, None, environment)
}

#[cfg(test)]
fn locate(
    os: Os,
    environment: &LaunchEnvironment,
    is_file: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    candidates(os, environment)
        .into_iter()
        .find(|candidate| is_file(candidate))
}

/// Judges the bridge's `inspection` event: the installed Claude Code against the
/// version the bridge's Agent SDK was built for.
fn verdict(executable: &Path, inspection: &Value) -> Inspection {
    let text = |field: &str| inspection[field].as_str();
    let version = text("claude_version");
    let (Some(installed), Some(built_for)) = (
        version.and_then(parse_version),
        text("sdk_claude_code_version").and_then(parse_version),
    ) else {
        // A probe that could not read a version is not a verdict on the version.
        return match text("error") {
            Some(error) => Inspection::ProbeFailed {
                reason: error.to_owned(),
            },
            None => Inspection::Installed {
                executable: executable.to_owned(),
                version: version.map(str::to_owned),
                login: LoginState::Unknown,
                capabilities: unverified_capabilities(),
            },
        };
    };
    let built_for_text = text("sdk_claude_code_version").unwrap_or_default();
    if installed < built_for {
        return Inspection::Incompatible {
            executable: executable.to_owned(),
            version: version.map(str::to_owned),
            requirement: format!("Claude Code {built_for_text} or newer"),
        };
    }
    Inspection::Installed {
        executable: executable.to_owned(),
        version: version.map(str::to_owned),
        // Sign-in stays with Claude Code; ticketd reads no credential to find out.
        login: LoginState::Unknown,
        capabilities: capabilities(),
    }
}

/// What a session supports when no version could be read to check it against the one the
/// bridge was built for: nothing shows that steering works, so it stays Queue-only.
fn unverified_capabilities() -> Capabilities {
    Capabilities {
        steering: Capability::Unknown {
            reason: "Claude Code's version could not be read".to_owned(),
        },
    }
}

/// What a session supports once the installed version passed the check against the one
/// the bridge's Agent SDK was built for (which has the steering input).
fn capabilities() -> Capabilities {
    Capabilities {
        steering: Capability::Supported {
            // A steer is sent at priority `now`: Claude Code aborts the tools that are
            // running and starts it in the same session.
            behavior: SteeringBehavior {
                interrupts_tools: true,
            },
            evidence: "Claude Code's `priority: 'now'` input, confirmed against a live \
                       Claude Code 2.1.337: a running tool is aborted and the steer \
                       starts as the next input"
                .to_owned(),
        },
    }
}

/// The real Claude runtime over scripted pipes, for `crate::host_script`.
#[cfg(test)]
pub(crate) fn scripted() -> crate::host_script::Runtime {
    let real = Arc::new(ClaudeAdapter::new("/opt/claude/bridge"));
    let options = Options {
        // No script plays a `task_output` exchange. The default poll would fall due
        // when `HostScript::drain_saved` moves the paused clock during a slow save.
        output_poll: std::time::Duration::from_secs(60 * 60),
        ..real.options.clone()
    };
    crate::host_script::Runtime {
        real,
        capabilities: capabilities(),
        open: Box::new(move |io, request| {
            let options = options.clone();
            Box::pin(async move {
                runtime::open_over(io, &request, Path::new("/opt/claude/bin/claude"), options).await
            })
        }),
    }
}

#[cfg(test)]
mod offered_cache_tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::ClaudeAdapter;
    use crate::{HarnessAdapter, HarnessOptions, Inspection, OPTIONS_TTL};

    #[tokio::test]
    async fn inspect_not_installed_clears_cached_options_through_public_seam() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("removed-claude");
        let adapter = ClaudeAdapter::with_executable(dir.path().join("bridge"), &missing);
        adapter.store_offered(missing.clone(), HarnessOptions::default(), Instant::now());

        assert!(matches!(adapter.inspect().await, Inspection::NotInstalled));
        assert!(adapter.options().await.is_err());
        assert!(adapter.cached_offered(&missing, Instant::now()).is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn options_caches_standalone_reads_expires_after_ttl_and_invalidates_on_path_change() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let bridge = dir.path().join("fake-bridge.sh");
        let count_file = dir.path().join("calls");
        let exe_a = dir.path().join("claude-a");
        let exe_b = dir.path().join("claude-b");
        fs::write(&exe_a, "").unwrap();
        fs::write(&exe_b, "").unwrap();
        let script = format!(
            "#!/bin/sh\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\"\\([^\"]*\\)\".*/\\1/p')\n  case \"$line\" in\n    *'\"cmd\":\"hello\"'*)\n      printf '{{\"v\":1,\"event\":\"hello\",\"id\":\"%s\",\"protocol\":1,\"sdk_version\":\"0.3.322\",\"sdk_claude_code_version\":\"2.1.322\"}}\\n' \"$id\"\n      ;;\n    *'\"cmd\":\"inspect\"'*)\n      printf '{{\"v\":1,\"event\":\"inspection\",\"id\":\"%s\",\"claude_executable\":\"%s\",\"claude_version\":\"2.1.322\",\"sdk_version\":\"0.3.322\",\"sdk_claude_code_version\":\"2.1.322\",\"pairing\":\"matched\",\"error\":null}}\\n' \"$id\" \"$0\"\n      ;;\n    *'\"cmd\":\"options\"'*)\n      printf 'x\\n' >> '{}'\n      printf '{{\"v\":1,\"event\":\"options\",\"id\":\"%s\",\"models\":[{{\"value\":\"default\",\"resolved_model\":\"claude-opus-5-5\",\"display_name\":\"Default (recommended)\",\"description\":\"Opus 5.5\",\"effort_levels\":[\"low\",\"medium\",\"high\"]}}],\"error\":null}}\\n' \"$id\"\n      exit 0\n      ;;\n  esac\ndone\n",
            count_file.display()
        );
        fs::write(&bridge, script).unwrap();
        fs::set_permissions(&bridge, fs::Permissions::from_mode(0o700)).unwrap();

        let base = Instant::now();
        let adapter = ClaudeAdapter::with_executable(&bridge, &exe_a);
        assert!(adapter.options_at(base).await.is_ok());
        assert!(
            adapter
                .options_at(base + Duration::from_secs(1))
                .await
                .is_ok()
        );
        let calls = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(calls, 1, "second options() call should hit cache");

        assert!(
            adapter
                .options_at(base + OPTIONS_TTL - Duration::from_secs(1))
                .await
                .is_ok()
        );
        let calls = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(calls, 1, "entry before OPTIONS_TTL must stay cached");

        assert!(adapter.options_at(base + OPTIONS_TTL).await.is_ok());
        let calls = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(calls, 2, "entry at OPTIONS_TTL must re-probe");

        let mut other = adapter.clone();
        other.selected = Some(exe_b);
        assert!(other.options_at(base + OPTIONS_TTL).await.is_ok());
        let calls = fs::read_to_string(&count_file).unwrap().lines().count();
        assert_eq!(calls, 3, "different executable path must miss cache");
    }

    #[test]
    fn offered_cache_ttl_boundary_uses_shared_options_ttl() {
        let adapter = ClaudeAdapter::new("bridge");
        let exe = PathBuf::from("/opt/claude/claude");
        let start = Instant::now();
        adapter.store_offered(exe.clone(), HarnessOptions::default(), start);
        assert!(
            adapter
                .cached_offered(&exe, start + OPTIONS_TTL - Duration::from_secs(1))
                .is_some()
        );
        assert!(adapter.cached_offered(&exe, start + OPTIONS_TTL).is_none());
    }
}
