//! The Codex adapter: the user's installed `codex app-server` over structured stdio.
//!
//! Codex keeps its own sign-in, configuration and instructions. For a person's Chat
//! the adapter passes only the working directory, so the approval policy and sandbox
//! are theirs too; it overrides the model, the effort or the permissions only when the
//! person chose them in the Chat, from that Chat's next turn. Full access is approval
//! policy `never` and no sandbox, said again on every turn; leaving it gives the thread
//! back the approval policy and sandbox it opened with. For an unattended session (an
//! Automation run) it turns approvals off, maps the agent's switches to Codex's shell
//! and sandbox (writes only in the step's folder, or none), gives the agent ticketd's
//! own tool for its tickets, and starts none of the person's MCP servers, plugins or
//! apps; such a session never has full access. A Chat taken over from a run resumes
//! with the person's approvals and sandbox again. It never reads credentials or
//! chooses how the user is billed.

mod accounts;
pub(crate) mod discovery;
mod login;
mod managed;
#[cfg(test)]
mod managed_tests;
mod mapping;
mod pictures;
mod report;
mod runtime;
pub(crate) mod steps;
#[cfg(test)]
pub(crate) mod tests;
mod ticket_tool;
// One description of the Design tool for every harness that takes one.
pub(crate) use ticket_tool::design_description;
mod usage;
mod warm;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::cli::{HarnessBinary, Locator};
use crate::stdio::{Serving, opening_worktree_use, spawn_configured};
use crate::{
    HandoverAccountProbe, Harness, HarnessAdapter, HarnessOptions, HarnessSkill, HarnessUsage,
    Inspection, LoginState, OpenRequest, OpenedRuntime, Problem, ProblemKind, ProviderDetail,
    Refusal, Setting, Unattended, UsageState,
};
use ticketd_core::{AutomationAgentTools, ChatAttachmentContent};

pub use accounts::CodexAccounts;
use discovery::Os;
pub use login::CodexSignIn;
use runtime::Options;

pub use managed::{CodexUpdate, InstallError, InstallStage, ManagedCodex};

const ARGUMENTS: &[&str] = &["app-server"];
// account/read gained its verifiable userId in Codex 0.169.
const NAMED_MINIMUM: (u64, u64, u64) = (0, 169, 0);
const NAMED_REQUIREMENT: &str = "Codex 0.169.0 or newer for named accounts";

/// Hosts Chats on the Codex installation found in the launch environment, or on an
/// executable the user selected.
#[derive(Debug, Clone)]
pub struct CodexAdapter {
    selected: Option<PathBuf>,
    managed: Option<ManagedCodex>,
    accounts: Option<CodexAccounts>,
    home: Option<PathBuf>,
    locator: Arc<Locator>,
    warm: Arc<warm::WarmPool>,
    pictures: crate::step_pictures::Pictures,
}

impl Default for CodexAdapter {
    fn default() -> Self {
        Self {
            selected: None,
            managed: ManagedCodex::local(),
            accounts: CodexAccounts::local(),
            home: None,
            locator: Locator::shared(),
            warm: warm::WarmPool::default_arc(),
            pictures: crate::step_pictures::Pictures::default(),
        }
    }
}

impl CodexAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses this executable instead of searching for one.
    pub fn with_executable(executable: impl Into<PathBuf>) -> Self {
        Self {
            selected: Some(executable.into()),
            managed: None,
            accounts: CodexAccounts::local(),
            home: None,
            locator: Arc::new(Locator::in_memory()),
            warm: warm::WarmPool::default_arc(),
            pictures: crate::step_pictures::Pictures::default(),
        }
    }

    /// Uses the supplied shared [`Locator`] for executable discovery, fingerprinting,
    /// and cached version probes.
    pub fn with_locator(mut self, locator: Arc<Locator>) -> Self {
        self.locator = locator;
        self
    }

    pub async fn update_managed(
        &self,
        progress: impl Fn(InstallStage) -> bool,
    ) -> Result<(), InstallError> {
        let release = managed::Release::recommended().ok_or(InstallError::Unsupported)?;
        self.update(&release, progress).await
    }

    async fn update(
        &self,
        release: &managed::Release,
        progress: impl Fn(InstallStage) -> bool,
    ) -> Result<(), InstallError> {
        let managed = self.managed.as_ref().ok_or(InstallError::NoLocalFolder)?;
        let active = managed.active().ok_or(InstallError::UnmanagedUpdate)?;
        let installed = self
            .locator
            .version(&active, &[])
            .await
            .map_err(|_| InstallError::UpdateUnavailable)?;
        match release.update_from(Some(&installed)) {
            CodexUpdate::Available { .. } => {
                // Tear down idle warm helpers so Windows releases executable locks.
                self.prepare_update().await;
                managed.install(release, progress).await
            }
            CodexUpdate::Current => Err(InstallError::NoUpdate),
            CodexUpdate::Unavailable => Err(InstallError::UpdateUnavailable),
        }
    }

    pub(super) fn with_home(mut self, home: PathBuf) -> Self {
        self.home = Some(home);
        self
    }

    /// Resolve an existing profile for account-specific inspection and usage.
    pub fn for_account(mut self, id: uuid::Uuid) -> Option<Self> {
        let accounts = self.accounts.as_ref()?;
        accounts.get(id).ok().flatten()?;
        self.home = Some(accounts.home(id).ok()?);
        Some(self)
    }

    /// Start Codex's own browser sign-in for the selected home.
    pub async fn sign_in(
        &self,
        mut cancel: tokio::sync::oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> CodexSignIn {
        self.sign_in_with_identity(&mut cancel, open_browser)
            .await
            .0
    }

    async fn sign_in_with_identity(
        &self,
        cancel: &mut tokio::sync::oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> (CodexSignIn, Option<String>) {
        let executable = if self.home.is_some() {
            match self.named_executable().await {
                Ok(path) => path,
                Err(reason) => return (reason, None),
            }
        } else if let Some(path) = self.executable().await {
            path
        } else {
            return (CodexSignIn::Unavailable, None);
        };
        self.sign_in_at(&executable, cancel, open_browser).await
    }

    async fn sign_in_at(
        &self,
        executable: &Path,
        cancel: &mut tokio::sync::oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> (CodexSignIn, Option<String>) {
        let Ok(reported) = self.locator.version(executable, &[]).await else {
            return (CodexSignIn::Unavailable, None);
        };
        let minimum = if self.home.is_some() {
            NAMED_MINIMUM
        } else {
            MINIMUM_VERSION
        };
        if discovery::parse_version(&reported).is_none_or(|found| found < minimum) {
            return (CodexSignIn::Unavailable, None);
        }
        let Ok(io) = self.account_server(executable) else {
            return (CodexSignIn::Unavailable, None);
        };
        let outcome = login::sign_in_over(io, Options::default(), cancel, open_browser).await;
        if self.home.is_none() || outcome != CodexSignIn::SignedIn {
            return (outcome, None);
        }
        let reply = match self.probe_account(executable, Some(cancel)).await {
            Ok(reply) => reply,
            Err(outcome) => return (outcome, None),
        };
        match reply.as_ref().and_then(runtime::account_identity) {
            Some(identity) => (CodexSignIn::SignedIn, Some(identity)),
            None => (CodexSignIn::VerificationFailed, None),
        }
    }

    async fn probe_login(&self, executable: &Path) -> crate::LoginState {
        self.probe_account(executable, None)
            .await
            .ok()
            .flatten()
            .as_ref()
            .map_or(crate::LoginState::Unknown, runtime::login_state)
    }

    async fn probe_account(
        &self,
        executable: &Path,
        cancel: Option<&mut tokio::sync::oneshot::Receiver<()>>,
    ) -> Result<Option<Value>, CodexSignIn> {
        if cancel.is_none() {
            let key = warm::WarmKey {
                executable: executable.to_path_buf(),
                home: self.home.clone(),
                experimental: self.home.is_some(),
            };
            let outcome = self
                .warm
                .run(
                    key,
                    Options::default(),
                    || {
                        self.account_server(executable)
                            .map_err(|error| error.to_string())
                    },
                    |server, _init| async move {
                        match tokio::time::timeout(crate::CHECK_TIMEOUT, server.read_account())
                            .await
                        {
                            Ok(Some(reply)) => warm::OpOutcome::Ok(reply),
                            Ok(None) => warm::OpOutcome::TransportLost(
                                "Codex did not answer account/read".into(),
                            ),
                            Err(_) => warm::OpOutcome::TransportLost(
                                "Codex account probe timed out".into(),
                            ),
                        }
                    },
                )
                .await;
            return Ok(outcome.ok().map(|(reply, _)| reply));
        }
        let Ok(io) = self.account_server(executable) else {
            return Ok(None);
        };
        runtime::probe_account(io, Options::default(), self.home.is_some(), cancel).await
    }

    fn account_server(&self, executable: &Path) -> std::io::Result<crate::stdio::Io> {
        spawn_configured(
            executable,
            ARGUMENTS,
            Serving::Nothing,
            self.harness(),
            None,
            |command| {
                configure_home(command, self.home.as_deref());
                // Account operations may emit sensitive provider information on stderr.
                command.stderr(Stdio::null());
            },
        )
    }

    /// Check that this local profile is still signed in to its confirmed account.
    pub async fn account_ready(self, id: uuid::Uuid) -> Option<bool> {
        let Some(executable) = self.clone().for_account(id)?.executable().await else {
            return Some(false);
        };
        Some(self.profile_login(&executable, id).await == crate::LoginState::SignedIn)
    }

    async fn profile_login(&self, executable: &Path, id: uuid::Uuid) -> crate::LoginState {
        use crate::LoginState;
        let Some(accounts) = &self.accounts else {
            return LoginState::SignedOut;
        };
        match accounts.get(id) {
            Ok(Some(_)) => {}
            Ok(None) => return LoginState::SignedOut,
            Err(_) => return LoginState::Unknown,
        }
        let (Ok(expected), Ok(revision)) = (accounts.identity(id), accounts.revision(id)) else {
            return LoginState::Unknown;
        };
        let Ok(_lease) = revision.try_read() else {
            return LoginState::Unknown;
        };
        let Some(adapter) = self.clone().for_account(id) else {
            return LoginState::Unknown;
        };
        let Ok(Some(reply)) = adapter.probe_account(executable, None).await else {
            return LoginState::Unknown;
        };
        runtime::profile_login(&reply, &expected)
    }

    async fn installations(&self) -> crate::Installations {
        let system = self.installation().await;
        let named = match &system {
            Inspection::Installed {
                executable,
                version,
                ..
            } if version
                .as_deref()
                .and_then(discovery::parse_version)
                .is_none_or(|v| v < NAMED_MINIMUM) =>
            {
                let fallback = self
                    .managed
                    .as_ref()
                    .and_then(ManagedCodex::active)
                    .filter(|path| path != executable);
                let (path, report) = if let Some(path) = fallback {
                    let report = self.locator.version(&path, &[]).await;
                    (path, report)
                } else {
                    (executable.clone(), Ok(version.clone().unwrap_or_default()))
                };
                match report {
                    Err(reason) => Inspection::ProbeFailed { reason },
                    Ok(report)
                        if discovery::parse_version(&report)
                            .is_some_and(|v| v >= NAMED_MINIMUM) =>
                    {
                        Inspection::Installed {
                            capabilities: discovery::capabilities(Some(&report)),
                            executable: path,
                            version: Some(report),
                            login: crate::LoginState::Unknown,
                        }
                    }
                    Ok(report) => Inspection::Incompatible {
                        executable: path,
                        version: Some(report),
                        requirement: NAMED_REQUIREMENT.to_owned(),
                    },
                }
            }
            Inspection::Incompatible {
                executable,
                version,
                ..
            } => Inspection::Incompatible {
                executable: executable.clone(),
                version: version.clone(),
                requirement: NAMED_REQUIREMENT.to_owned(),
            },
            _ => system.clone(),
        };
        crate::Installations { system, named }
    }

    async fn installation(&self) -> Inspection {
        let (system, managed) = self.candidates_async().await;
        let system = match system {
            Some(path) => Some((self.locator.version(&path, &[]).await, path)),
            None => None,
        };
        let (reported, executable) = match (system, managed) {
            (Some((Ok(version), path)), Some(_))
                if discovery::parse_version(&version)
                    .is_some_and(|version| version >= MINIMUM_VERSION) =>
            {
                (Ok(version), path)
            }
            (_, Some(path)) => (self.locator.version(&path, &[]).await, path),
            (Some(system), None) => system,
            (None, None) => return Inspection::NotInstalled,
        };
        let reported = match reported {
            Ok(reported) => reported,
            Err(reason) => return Inspection::ProbeFailed { reason },
        };
        let version = Some(reported.trim().to_owned());
        if discovery::parse_version(&reported)
            .is_some_and(|found| found < discovery::MINIMUM_VERSION)
        {
            return Inspection::Incompatible {
                executable,
                version,
                requirement: discovery::version_requirement(),
            };
        }
        Inspection::Installed {
            capabilities: discovery::capabilities(Some(&reported)),
            executable,
            version,
            login: crate::LoginState::Unknown,
        }
    }

    async fn read_named_usage(&self, id: uuid::Uuid, executable: Option<&Path>) -> HarnessUsage {
        let Some(accounts) = &self.accounts else {
            return HarnessUsage::empty(UsageState::SignedOut);
        };
        match accounts.get(id) {
            Ok(Some(_)) => {}
            Ok(None) => return HarnessUsage::empty(UsageState::SignedOut),
            Err(_) => return HarnessUsage::empty(UsageState::IdentityUnknown),
        };
        let (Ok(expected), Ok(revision)) = (accounts.identity(id), accounts.revision(id)) else {
            return HarnessUsage::empty(UsageState::IdentityUnknown);
        };
        let Ok(_lease) = revision.try_read() else {
            return HarnessUsage::empty(UsageState::IdentityUnknown);
        };
        let Some(adapter) = self.clone().for_account(id) else {
            return HarnessUsage::empty(UsageState::IdentityUnknown);
        };
        let resolved;
        let executable = match executable {
            Some(path) => path,
            None => {
                resolved = adapter.executable().await;
                let Some(path) = resolved.as_deref() else {
                    return HarnessUsage::empty(UsageState::Unavailable);
                };
                path
            }
        };
        let result = adapter.usage(executable, Some(&expected)).await;
        if accounts
            .identity(id)
            .as_deref()
            .is_ok_and(|actual| actual == expected)
            && accounts.get(id).is_ok_and(|account| account.is_some())
        {
            result
        } else {
            HarnessUsage::empty(UsageState::IdentityUnknown)
        }
    }

    async fn usage(&self, executable: &Path, expected: Option<&str>) -> HarnessUsage {
        // Readiness already checks the version. This probe discards stderr because
        // the harness may write account details to it.
        let key = warm::WarmKey {
            executable: executable.to_path_buf(),
            home: self.home.clone(),
            experimental: expected.is_some(),
        };
        let expected_owned = expected.map(str::to_owned);
        let outcome = self
            .warm
            .run(
                key,
                Options::default(),
                || {
                    self.account_server(executable)
                        .map_err(|error| error.to_string())
                },
                |server, _init| {
                    let expected = expected_owned.clone();
                    async move {
                        match tokio::time::timeout(
                            crate::CHECK_TIMEOUT,
                            runtime::read_login_and_usage(&server, expected.as_deref()),
                        )
                        .await
                        {
                            Ok(Some((_, usage))) => warm::OpOutcome::Ok(usage),
                            Ok(None) => warm::OpOutcome::TransportLost(
                                "Codex did not answer account/read".into(),
                            ),
                            Err(_) => {
                                warm::OpOutcome::TransportLost("Codex usage probe timed out".into())
                            }
                        }
                    }
                },
            )
            .await;
        outcome
            .map(|(usage, _)| usage)
            .unwrap_or_else(|_| HarnessUsage::empty(UsageState::Unavailable))
    }

    fn candidates(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        let system = match &self.selected {
            Some(selected) => selected.is_file().then(|| selected.clone()),
            None => self.locator.find_harness(HarnessBinary::Codex),
        };
        (system, self.managed.as_ref().and_then(ManagedCodex::active))
    }

    async fn candidates_async(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        let adapter = self.clone();
        tokio::task::spawn_blocking(move || adapter.candidates())
            .await
            .unwrap_or((None, None))
    }

    async fn named_executable(&self) -> Result<PathBuf, CodexSignIn> {
        match self.installations().await.named {
            Inspection::Installed { executable, .. } => Ok(executable),
            Inspection::Incompatible { .. } => Err(CodexSignIn::UpdateRequired),
            _ => Err(CodexSignIn::Unavailable),
        }
    }

    async fn executable(&self) -> Option<PathBuf> {
        if self.home.is_some() {
            return self.named_executable().await.ok();
        }
        let (system, managed) = self.candidates_async().await;
        let Some(managed) = managed else {
            return system;
        };
        if let Some(path) = system
            && self
                .locator
                .version(&path, &[])
                .await
                .ok()
                .as_deref()
                .and_then(discovery::parse_version)
                .is_some_and(|version| version >= MINIMUM_VERSION)
        {
            return Some(path);
        }
        Some(managed)
    }
    #[cfg(test)]
    pub(super) fn with_warm_idle_ttl(mut self, ttl: std::time::Duration) -> Self {
        self.warm = warm::WarmPool::new(ttl);
        self
    }

    async fn probe_system_target(&self) -> crate::TargetProbe {
        let (system, managed) = self.candidates_async().await;
        if system.is_none() && managed.is_none() {
            return crate::TargetProbe {
                inspection: Inspection::NotInstalled,
                usage: None,
                options: None,
            };
        }
        // When only a single candidate exists, read version from `initialize.userAgent`
        // to avoid spawning a separate `--version` process on the happy path.
        let (executable, known_version) = match (system, managed) {
            (Some(exe), None) | (None, Some(exe)) => (exe, None),
            _ => match self.installation().await {
                Inspection::Installed {
                    executable,
                    version,
                    ..
                } => (executable, version),
                other => {
                    return crate::TargetProbe {
                        inspection: other,
                        usage: None,
                        options: None,
                    };
                }
            },
        };
        let key = warm::WarmKey {
            executable: executable.clone(),
            home: None,
            experimental: false,
        };
        let harness = self.harness();
        let outcome = self
            .warm
            .run(
                key.clone(),
                Options::default(),
                || {
                    spawn_configured(
                        &executable,
                        ARGUMENTS,
                        Serving::Nothing,
                        harness,
                        None,
                        |command| {
                            // Account operations may emit sensitive provider information on stderr.
                            command.stderr(Stdio::null());
                        },
                    )
                    .map_err(|error| error.to_string())
                },
                |server, _init| async move {
                    match tokio::time::timeout(
                        crate::CHECK_TIMEOUT,
                        runtime::read_login_and_usage(&server, None),
                    )
                    .await
                    {
                        Ok(Some(res)) => warm::OpOutcome::Ok(res),
                        Ok(None) => warm::OpOutcome::TransportLost(
                            "Codex did not answer account/read".into(),
                        ),
                        Err(_) => {
                            warm::OpOutcome::TransportLost("Codex usage probe timed out".into())
                        }
                    }
                },
            )
            .await;
        let Ok(((login, usage), init)) = outcome else {
            // An old Codex without a working app-server must still report Incompatible.
            if known_version.is_none()
                && let Ok(reported) = self.locator.version(&executable, &[]).await
                && discovery::parse_version(&reported)
                    .is_some_and(|found| found < discovery::MINIMUM_VERSION)
            {
                return crate::TargetProbe {
                    inspection: Inspection::Incompatible {
                        executable,
                        version: Some(reported.trim().to_owned()),
                        requirement: discovery::version_requirement(),
                    },
                    usage: None,
                    options: None,
                };
            }
            return crate::TargetProbe {
                inspection: match known_version {
                    Some(version) => Inspection::Installed {
                        capabilities: discovery::capabilities(Some(&version)),
                        executable,
                        version: Some(version),
                        login: crate::LoginState::Unknown,
                    },
                    None => Inspection::ProbeFailed {
                        reason: outcome
                            .err()
                            .unwrap_or_else(|| "Could not inspect Codex".to_owned()),
                    },
                },
                usage: Some(HarnessUsage::empty(UsageState::Unavailable)),
                options: None,
            };
        };
        let reported = known_version.or_else(|| {
            init.user_agent
                .as_deref()
                .and_then(runtime::version_from_user_agent)
        });
        let reported = match reported {
            Some(version) => version,
            None => match self.locator.version(&executable, &[]).await {
                Ok(version) => version.trim().to_owned(),
                Err(reason) => {
                    self.warm.evict(&key).await;
                    return crate::TargetProbe {
                        inspection: Inspection::ProbeFailed { reason },
                        usage: None,
                        options: None,
                    };
                }
            },
        };
        if discovery::parse_version(&reported)
            .is_some_and(|found| found < discovery::MINIMUM_VERSION)
        {
            self.warm.evict(&key).await;
            return crate::TargetProbe {
                inspection: Inspection::Incompatible {
                    executable,
                    version: Some(reported),
                    requirement: discovery::version_requirement(),
                },
                usage: None,
                options: None,
            };
        }
        crate::TargetProbe {
            inspection: Inspection::Installed {
                capabilities: discovery::capabilities(Some(&reported)),
                executable,
                version: Some(reported),
                login,
            },
            usage: Some(usage),
            options: None,
        }
    }

    async fn probe_named_target(&self, id: uuid::Uuid) -> crate::TargetProbe {
        let Some(accounts) = &self.accounts else {
            return crate::TargetProbe {
                inspection: Inspection::ProbeFailed {
                    reason: "Named Codex accounts are unavailable".to_owned(),
                },
                usage: Some(HarnessUsage::empty(UsageState::SignedOut)),
                options: None,
            };
        };
        match accounts.get(id) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return crate::TargetProbe {
                    inspection: Inspection::ProbeFailed {
                        reason: "The Codex account was removed".to_owned(),
                    },
                    usage: Some(HarnessUsage::empty(UsageState::SignedOut)),
                    options: None,
                };
            }
            Err(_) => {
                return crate::TargetProbe {
                    inspection: Inspection::ProbeFailed {
                        reason: "Could not read the Codex account".to_owned(),
                    },
                    usage: Some(HarnessUsage::empty(UsageState::IdentityUnknown)),
                    options: None,
                };
            }
        }
        let (Ok(expected), Ok(revision), Ok(home)) = (
            accounts.identity(id),
            accounts.revision(id),
            accounts.home(id),
        ) else {
            return crate::TargetProbe {
                inspection: Inspection::ProbeFailed {
                    reason: "Could not verify the Codex account".to_owned(),
                },
                usage: Some(HarnessUsage::empty(UsageState::IdentityUnknown)),
                options: None,
            };
        };
        let Ok(_lease) = revision.try_read() else {
            return crate::TargetProbe {
                inspection: Inspection::ProbeFailed {
                    reason: "The Codex account is busy signing in".to_owned(),
                },
                usage: Some(HarnessUsage::empty(UsageState::IdentityUnknown)),
                options: None,
            };
        };
        let installation = self.installations().await.named;
        let (executable, version) = match installation {
            Inspection::Installed {
                executable,
                version,
                ..
            } => (executable, version),
            other => {
                return crate::TargetProbe {
                    inspection: other,
                    usage: Some(HarnessUsage::empty(UsageState::Unavailable)),
                    options: None,
                };
            }
        };
        let key = warm::WarmKey {
            executable: executable.clone(),
            home: Some(home.clone()),
            experimental: true,
        };
        let harness = self.harness();
        let expected_owned = expected.clone();
        let outcome = self
            .warm
            .run(
                key,
                Options::default(),
                || {
                    spawn_configured(
                        &executable,
                        ARGUMENTS,
                        Serving::Nothing,
                        harness,
                        None,
                        |command| {
                            configure_home(command, Some(&home));
                            command.stderr(Stdio::null());
                        },
                    )
                    .map_err(|error| error.to_string())
                },
                |server, _init| {
                    let expected = expected_owned.clone();
                    async move {
                        match tokio::time::timeout(
                            crate::CHECK_TIMEOUT,
                            runtime::read_login_and_usage(&server, Some(&expected)),
                        )
                        .await
                        {
                            Ok(Some(res)) => warm::OpOutcome::Ok(res),
                            Ok(None) => warm::OpOutcome::TransportLost(
                                "Codex did not answer account/read".into(),
                            ),
                            Err(_) => {
                                warm::OpOutcome::TransportLost("Codex usage probe timed out".into())
                            }
                        }
                    }
                },
            )
            .await;
        let (login, usage) = match outcome {
            Ok(((login, usage), _)) => {
                if accounts
                    .identity(id)
                    .as_deref()
                    .is_ok_and(|actual| actual == expected)
                    && accounts.get(id).is_ok_and(|account| account.is_some())
                {
                    (login, usage)
                } else {
                    (
                        crate::LoginState::Unknown,
                        HarnessUsage::empty(UsageState::IdentityUnknown),
                    )
                }
            }
            Err(_) => (
                crate::LoginState::Unknown,
                HarnessUsage::empty(UsageState::Unavailable),
            ),
        };
        let capabilities = discovery::capabilities(version.as_deref());
        crate::TargetProbe {
            inspection: Inspection::Installed {
                capabilities,
                executable,
                version,
                login,
            },
            usage: Some(usage),
            options: None,
        }
    }

    async fn resolve_target_context(
        &self,
        target: crate::HarnessTarget,
    ) -> Result<(PathBuf, Option<PathBuf>, bool), String> {
        self.validate_target(target)?;
        match target.profile_id {
            None => {
                let executable = self
                    .executable()
                    .await
                    .ok_or_else(|| "Codex was not found".to_owned())?;
                Ok((executable, self.home.clone(), self.home.is_some()))
            }
            Some(id) => {
                let adapter = self
                    .clone()
                    .for_account(id)
                    .ok_or_else(|| "The Codex account was removed".to_owned())?;
                let executable = adapter.named_executable().await.map_err(|_| {
                    "Codex 0.169.0 or newer is required for named accounts".to_owned()
                })?;
                Ok((executable, adapter.home, true))
            }
        }
    }
}

/// A step's Agent that may write runs tests and builds, which write temporary files.
/// Its sandbox closes the system's temporary folders, so it gets one of its own.
pub(super) fn step_temporary(request: &OpenRequest) -> Option<PathBuf> {
    let writes = request
        .unattended
        .as_ref()
        .is_some_and(|run| run.for_step && run.tools.edit_files);
    // Removed with the scratchpad, so there is none without one.
    (writes && request.scratchpad.is_some())
        .then(|| crate::scratchpad::temporary(&request.chat_id))
        .flatten()
}

fn configure_home(command: &mut tokio::process::Command, home: Option<&Path>) {
    if let Some(home) = home {
        command
            .env("CODEX_HOME", home)
            .env_remove("CODEX_API_KEY")
            .env_remove("OPENAI_API_KEY");
    }
}

fn named_update_required() -> Problem {
    Problem {
        kind: ProblemKind::IncompatibleVersion,
        message: format!("ticketd needs {NAMED_REQUIREMENT}."),
        detail: None,
        resets_at: None,
    }
}

fn account_unavailable(name: &str) -> Problem {
    Problem {
        kind: ProblemKind::LoginRequired,
        message: format!("The Codex account “{name}” is unavailable. Check Accounts in Settings."),
        detail: None,
        resets_at: None,
    }
}

/// The oldest Codex Chats can run on.
pub(crate) const MINIMUM_VERSION: (u64, u64, u64) = discovery::MINIMUM_VERSION;

/// What `thread/start` and every `turn/start` are told for an unattended session:
/// no approvals given (Codex may ask, and the session declines at once: with the
/// policy "never" Codex reports a patch it rejects as nothing at all, 4B1), and the
/// sandbox the switches ask for, never full access. "Edit files" off is a read-only
/// sandbox; on, the agent may write in the step's folder (`working_directory`) and
/// in the Chat's `scratchpad` and its own `temporary` folder, and nowhere else, not
/// even the other temporary folders Codex would add by itself. The Workspace data folder is not writable: the agent records its result through
/// ticketd's own tool, which does not go through the sandbox. "Use the web" opens the
/// network, which is closed otherwise. "Run commands" and "Read files" are not sandbox
/// settings: see `switch_overrides`.
pub(super) fn unattended_params(
    unattended: &Unattended,
    working_directory: &Path,
    scratchpad: Option<&Path>,
    temporary: Option<&Path>,
) -> (Value, Value) {
    let tools = &unattended.tools;
    let mut thread = json!({
        "approvalPolicy": "on-request",
        "sandbox": if tools.edit_files { "workspace-write" } else { "read-only" },
    });
    if let Some(model) = &unattended.model {
        thread["model"] = json!(model);
    }
    let policy = if tools.edit_files {
        json!({
            "type": "workspaceWrite",
            "networkAccess": tools.use_web,
            "writableRoots": std::iter::once(working_directory)
                .chain(scratchpad)
                .chain(temporary)
                .map(|folder| folder.to_string_lossy())
                .collect::<Vec<_>>(),
            "excludeTmpdirEnvVar": true,
            "excludeSlashTmp": true,
        })
    } else {
        json!({"type": "readOnly", "networkAccess": tools.use_web})
    };
    let turn = json!({"approvalPolicy": "on-request", "sandboxPolicy": policy});
    (thread, turn)
}

/// Codex needs an explicit grant for its shell, which runs any command inside the
/// sandbox. Without the grant both the shell and image viewer are disabled. Codex
/// still reads its own startup files, including AGENTS.md.
pub(super) fn switch_overrides(tools: &AutomationAgentTools) -> Value {
    let shell = allows_shell(tools);
    let mut overrides = json!({"features.shell_tool": shell});
    if !shell {
        overrides["features.view_image"] = json!(false);
    }
    overrides
}

/// When both the shell and file edits are disabled, only ticketd's own tool is
/// available. Request this through `thread/start.environments`.
pub(super) fn has_no_environment(tools: &AutomationAgentTools) -> bool {
    !allows_shell(tools) && !tools.edit_files
}

fn allows_shell(tools: &AutomationAgentTools) -> bool {
    tools.run_commands && tools.any_command
}

/// The `config` overrides of an unattended thread: none of the person's own MCP
/// servers, plugins (which bring servers and skills of their own) or ChatGPT apps
/// start, and everything else a config override can switch off is off too: hooks (a
/// `PermissionRequest` hook could allow what the session declines), the `notify`
/// program, project AGENTS.md, memories, sub-agents (every Codex version of them),
/// computer and browser use, the bundled skills and the skills list in the prompt
/// (#387 L5, D4). Every key is in Codex's config schema from 0.162.1 to 0.169, except
/// the sub-agent keys `agents.enabled` and `features.multi_agent_v2` (#612), which are
/// newer; Codex ignores an unknown override key with a warning unless strict config is on.
/// Still applying, because no override reaches them: the person's rules, global
/// AGENTS.md and the skills in `~/.agents/skills`.
/// `config` is the person's configuration (`config/read`), which names their servers;
/// Codex merges an override table into theirs, so each is turned off by name.
// ponytail: a server added to the person's configuration between the read and
// `thread/start` still starts; the next run reads it again.
pub(super) fn personal_tools_off(config: Option<&Value>) -> Value {
    let mut off = json!({
        "features.plugins": false,
        "features.apps": false,
        "features.hooks": false,
        "features.memories": false,
        // Sub-agents (#612). Codex picks the multi-agent version from, in order,
        // `features.multi_agent_v2`, `agents.enabled`, the model catalog, and last
        // `features.multi_agent`, so only the first two stop a current model, and
        // `multi_agent_v2` would override `agents.enabled`: every one is off.
        "agents.enabled": false,
        "features.multi_agent": false,
        "features.multi_agent_v2": false,
        "features.computer_use": false,
        "features.browser_use": false,
        "notify": [],
        "project_doc_max_bytes": 0,
        "skills.bundled.enabled": false,
        "skills.include_instructions": false,
    });
    let servers = config
        .and_then(|config| config["mcp_servers"].as_object())
        .into_iter()
        .flat_map(|servers| servers.keys());
    for server in servers {
        off[format!("mcp_servers.{server}.enabled")] = json!(false);
    }
    off
}

/// What `thread/resume` is told for a Chat the person took over from a run: the
/// approval policy and sandbox their own configuration sets, or Codex's defaults
/// when it sets none. Without them the thread keeps the agent's (#387 L2, D3).
pub(super) fn own_approvals(config: Option<&Value>) -> Value {
    let setting = |key: &str, default: &str| {
        config
            .map(|config| &config[key])
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or_else(|| json!(default))
    };
    json!({
        "approvalPolicy": setting("approval_policy", "on-request"),
        "sandbox": setting("sandbox_mode", "read-only"),
    })
}

/// The refusal for a Codex older than the floor, worded as the Chat picker words it.
fn too_old(reported: &str) -> Option<Problem> {
    discovery::parse_version(reported)
        .is_some_and(|found| found < discovery::MINIMUM_VERSION)
        .then(|| Problem {
            kind: ProblemKind::IncompatibleVersion,
            message: format!("ticketd needs {}.", discovery::version_requirement()),
            detail: None,
            resets_at: None,
        })
}

#[async_trait]
impl HarnessAdapter for CodexAdapter {
    fn read_step_picture(&self, chat_id: &str, id: &str, original: bool) -> Option<Vec<u8>> {
        self.pictures.read(chat_id, id, original)
    }

    fn list_step_pictures(&self, chat_id: &str) -> Vec<crate::StepPictureAvailability> {
        self.pictures.available(chat_id)
    }

    fn harness(&self) -> Harness {
        &ticketd_core::harnesses::CODEX
    }

    fn attachment_refusal(&self, _: &[ChatAttachmentContent]) -> Option<Refusal> {
        None
    }

    fn supports_profiles(&self) -> bool {
        self.harness().supports_profiles
    }

    fn combines_readiness_and_usage(&self) -> bool {
        true
    }

    fn validate_target(&self, target: crate::HarnessTarget) -> Result<(), String> {
        if target.harness_id != self.harness().key.as_str() {
            return Err(format!(
                "target harness '{}' does not match adapter '{}'",
                target.harness_id,
                self.harness().key.as_str()
            ));
        }
        Ok(())
    }

    async fn probe_target(&self, target: crate::HarnessTarget) -> crate::TargetProbe {
        if let Err(reason) = self.validate_target(target) {
            return crate::TargetProbe {
                inspection: Inspection::ProbeFailed { reason },
                usage: None,
                options: None,
            };
        }
        match target.profile_id {
            Some(id) => self.probe_named_target(id).await,
            None if self.home.is_some() => {
                let inspection = self.inspect().await;
                let usage = if matches!(inspection, Inspection::Installed { .. }) {
                    Some(self.read_usage().await)
                } else {
                    None
                };
                crate::TargetProbe {
                    inspection,
                    usage,
                    options: None,
                }
            }
            None => self.probe_system_target().await,
        }
    }

    async fn probe_handover_account(&self, nonce: uuid::Uuid) -> HandoverAccountProbe {
        // A warm app-server may still hold its previous login. Use a fresh process,
        // in the same app-server mode as the destination thread.
        let Some(executable) = self.executable().await else {
            return HandoverAccountProbe::without_binding(LoginState::Unknown, None);
        };
        let Ok(io) = self.account_server(&executable) else {
            return HandoverAccountProbe::without_binding(LoginState::Unknown, None);
        };
        let Some(reply) = runtime::probe_account(io, Options::default(), true, None)
            .await
            .ok()
            .flatten()
        else {
            return HandoverAccountProbe::without_binding(LoginState::Unknown, None);
        };
        let login = match runtime::login_state(&reply) {
            LoginState::Unknown if reply["requiresOpenaiAuth"].as_bool() == Some(false) => {
                LoginState::NonSubscription
            }
            login => login,
        };
        let identity = (login == LoginState::SignedIn)
            .then(|| usage::handover_identity(&reply))
            .flatten();
        let user = reply["userId"]
            .as_str()
            .filter(|value| !value.trim().is_empty());
        let email = reply["account"]["email"]
            .as_str()
            .filter(|value| !value.trim().is_empty());
        let account = [user.or(email), runtime::account_workspace(&reply)];
        HandoverAccountProbe::with_binding(login, identity, nonce, &account)
    }

    async fn inspect_target(&self, target: crate::HarnessTarget) -> Inspection {
        if let Err(reason) = self.validate_target(target) {
            return Inspection::ProbeFailed { reason };
        }
        match target.profile_id {
            Some(id) => self.probe_named_target(id).await.inspection,
            None => self.inspect().await,
        }
    }

    async fn options_target(&self, target: crate::HarnessTarget) -> Result<HarnessOptions, String> {
        let (executable, home, experimental) = self.resolve_target_context(target).await?;
        let key = warm::WarmKey {
            executable: executable.clone(),
            home: home.clone(),
            experimental,
        };
        let harness = self.harness();
        let (options, _) = self
            .warm
            .run(
                key,
                Options::default(),
                || {
                    spawn_configured(
                        &executable,
                        ARGUMENTS,
                        Serving::Nothing,
                        harness,
                        None,
                        |command| {
                            configure_home(command, home.as_deref());
                            command.stderr(Stdio::null());
                        },
                    )
                    .map_err(|error| error.to_string())
                },
                |server, _init| async move {
                    match tokio::time::timeout(
                        crate::CHECK_TIMEOUT,
                        runtime::list_options_initialized(&server),
                    )
                    .await
                    {
                        Ok(Ok(options)) => warm::OpOutcome::Ok(options),
                        Ok(Err(runtime::ListError::App(err))) => warm::OpOutcome::AppErr(err),
                        Ok(Err(runtime::ListError::TransportLost(err))) => {
                            warm::OpOutcome::TransportLost(err)
                        }
                        Err(_) => warm::OpOutcome::TransportLost(
                            "Codex took too long to list its models".to_owned(),
                        ),
                    }
                },
            )
            .await?;
        Ok(options)
    }

    async fn skills_target(
        &self,
        target: crate::HarnessTarget,
        folder: &Path,
    ) -> Result<Vec<HarnessSkill>, String> {
        let (executable, home, experimental) = self.resolve_target_context(target).await?;
        let key = warm::WarmKey {
            executable: executable.clone(),
            home: home.clone(),
            experimental,
        };
        let folder = folder.to_owned();
        let harness = self.harness();
        let (skills, _) = self
            .warm
            .run(
                key,
                Options::default(),
                || {
                    spawn_configured(
                        &executable,
                        ARGUMENTS,
                        Serving::Nothing,
                        harness,
                        None,
                        |command| {
                            configure_home(command, home.as_deref());
                            command.stderr(Stdio::null());
                        },
                    )
                    .map_err(|error| error.to_string())
                },
                |server, _init| {
                    let folder = folder.clone();
                    async move {
                        match tokio::time::timeout(
                            crate::CHECK_TIMEOUT,
                            runtime::list_skills_initialized(&server, &folder),
                        )
                        .await
                        {
                            Ok(Ok(skills)) => warm::OpOutcome::Ok(skills),
                            Ok(Err(runtime::ListError::App(err))) => warm::OpOutcome::AppErr(err),
                            Ok(Err(runtime::ListError::TransportLost(err))) => {
                                warm::OpOutcome::TransportLost(err)
                            }
                            Err(_) => warm::OpOutcome::TransportLost(
                                "Codex took too long to list its skills".to_owned(),
                            ),
                        }
                    }
                },
            )
            .await?;
        Ok(skills)
    }

    async fn open_target(
        &self,
        target: crate::HarnessTarget,
        mut request: OpenRequest,
    ) -> Result<OpenedRuntime, Problem> {
        if let Err(message) = self.validate_target(target) {
            return Err(Problem {
                kind: ProblemKind::Other,
                message,
                detail: None,
                resets_at: None,
            });
        }
        match (target.profile_id, request.codex_account.as_ref()) {
            (None, Some(_)) => {
                return Err(Problem {
                    kind: ProblemKind::Other,
                    message: "target is system Codex, but the Chat names a Codex account"
                        .to_owned(),
                    detail: None,
                    resets_at: None,
                });
            }
            (Some(id), Some(account)) if account.id != id => {
                return Err(Problem {
                    kind: ProblemKind::Other,
                    message: "target profile does not match the Chat's Codex account".to_owned(),
                    detail: None,
                    resets_at: None,
                });
            }
            (Some(id), None) => {
                let account = self
                    .accounts
                    .as_ref()
                    .and_then(|accounts| accounts.binding(id).ok().flatten())
                    .ok_or_else(|| account_unavailable("Codex"))?;
                request.codex_account = Some(account);
            }
            _ => {}
        }
        self.open(request).await
    }

    async fn prepare_update(&self) {
        self.warm.close_all().await;
    }

    async fn evict_target(&self, target: crate::HarnessTarget) {
        if self.validate_target(target).is_err() {
            return;
        }
        match target.profile_id {
            Some(id) => {
                if let Some(home) = self.accounts.as_ref().and_then(|a| a.home(id).ok()) {
                    self.warm.evict_home(&home).await;
                }
            }
            None => self.warm.evict_system().await,
        }
    }

    async fn inspect(&self) -> Inspection {
        let mut installation = if self.home.is_some() {
            self.installations().await.named
        } else {
            self.installation().await
        };
        if let Inspection::Installed {
            executable, login, ..
        } = &mut installation
        {
            *login = self.probe_login(executable).await;
        }
        installation
    }

    fn usage_profiles(&self) -> std::io::Result<(Vec<uuid::Uuid>, Option<uuid::Uuid>)> {
        let Some(accounts) = &self.accounts else {
            return Ok((Vec::new(), None));
        };
        Ok((
            accounts
                .list()?
                .into_iter()
                .map(|account| account.id)
                .collect(),
            accounts.default_account()?,
        ))
    }

    async fn inspect_installation(&self) -> Option<crate::Installations> {
        Some(self.installations().await)
    }

    fn installation_fingerprint(&self) -> Option<u64> {
        let (system, managed) = self.candidates();
        Some(self.locator.installation_fingerprint(&[system, managed]))
    }

    async fn inspect_login(
        &self,
        executable: &Path,
        account_id: Option<uuid::Uuid>,
    ) -> crate::LoginState {
        let Some(id) = account_id else {
            return self.probe_login(executable).await;
        };
        self.profile_login(executable, id).await
    }

    async fn read_profile_usage(&self, id: uuid::Uuid) -> HarnessUsage {
        self.read_named_usage(id, None).await
    }

    async fn read_usage_at(&self, executable: &Path, id: Option<uuid::Uuid>) -> HarnessUsage {
        match id {
            Some(id) => self.read_named_usage(id, Some(executable)).await,
            None => self.usage(executable, None).await,
        }
    }

    async fn read_usage(&self) -> HarnessUsage {
        let Some(executable) = self.executable().await else {
            return HarnessUsage::empty(UsageState::Unavailable);
        };
        self.usage(&executable, None).await
    }

    async fn options(&self) -> Result<HarnessOptions, String> {
        self.options_target(crate::HarnessTarget::system("codex"))
            .await
    }

    async fn skills(&self, folder: &Path) -> Result<Vec<HarnessSkill>, String> {
        self.skills_target(crate::HarnessTarget::system("codex"), folder)
            .await
    }

    async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem> {
        let revision = request
            .codex_account
            .as_ref()
            .map(|account| {
                self.accounts
                    .as_ref()
                    .and_then(|accounts| accounts.revision(account.id).ok())
                    .ok_or_else(|| account_unavailable(&account.name))
            })
            .transpose()?;
        let lease = revision
            .as_ref()
            .map(|revision| {
                revision.try_read().map_err(|_| {
                    account_unavailable(
                        request
                            .codex_account
                            .as_ref()
                            .map_or("Codex", |account| &account.name),
                    )
                })
            })
            .transpose()?;
        let named = match &request.codex_account {
            Some(account) => Some(
                self.clone()
                    .for_account(account.id)
                    .ok_or_else(|| account_unavailable(&account.name))?,
            ),
            None => None,
        };
        let home = named.as_ref().and_then(|adapter| adapter.home.as_deref());
        let executable = if let Some(adapter) = &named {
            match adapter.named_executable().await {
                Ok(path) => Some(path),
                Err(CodexSignIn::UpdateRequired) => return Err(named_update_required()),
                Err(_) => None,
            }
        } else {
            self.executable().await
        }
        .ok_or_else(|| Problem {
            kind: ProblemKind::NotInstalled,
            message: "Codex was not found. Install the Codex CLI (for example \
                      `npm install -g @openai/codex`), sign in with `codex login`, then \
                      recheck."
                .to_owned(),
            detail: None,
            resets_at: None,
        })?;
        let (executable, package) = if opening_worktree_use().is_some() {
            discovery::worktree_executable(executable, Os::current(), std::env::consts::ARCH)
                .map_err(|message| Problem {
                    kind: ProblemKind::Other,
                    message: message.to_owned(),
                    detail: None,
                    resets_at: None,
                })?
        } else {
            (executable, None)
        };
        // The version floor holds for every open, attended or not (8A4).
        let reported = self
            .locator
            .version(&executable, &[])
            .await
            .map_err(|reason| Problem {
                kind: ProblemKind::Other,
                message: format!("Could not run {}: {reason}", executable.display()),
                detail: None,
                resets_at: None,
            })?;
        if named.is_some()
            && discovery::parse_version(&reported).is_none_or(|found| found < NAMED_MINIMUM)
        {
            return Err(named_update_required());
        }
        if let Some(problem) = too_old(&reported) {
            return Err(problem);
        }
        let temporary = step_temporary(&request);
        let io = spawn_configured(
            &executable,
            ARGUMENTS,
            Serving::of(&request),
            self.harness(),
            Some(&request.working_directory),
            |command| {
                configure_home(command, home);
                if let Some(temporary) = &temporary {
                    // Unix programs read the first, Windows programs the others.
                    for variable in ["TMPDIR", "TMP", "TEMP"] {
                        command.env(variable, temporary);
                    }
                }
                if let Some(package) = package {
                    command
                        .env("CODEX_MANAGED_PACKAGE_ROOT", package)
                        .env("CODEX_MANAGED_BY_NPM", "1");
                }
            },
        )
        .map_err(|error| Problem {
            kind: ProblemKind::Other,
            message: format!("Could not start {}: {error}", executable.display()),
            detail: Some(ProviderDetail::new("spawn", &error.to_string())),
            resets_at: None,
        })?;
        let profile = request.codex_account.as_ref().and_then(|account| {
            let accounts = self.accounts.clone()?;
            let expected = accounts.identity(account.id).ok()?;
            if account
                .recovery
                .as_ref()
                .is_some_and(|proof| *proof != accounts::recovery_proof(account.id, &expected))
            {
                return None;
            }
            Some(runtime::ProfileBinding {
                expected,
                accounts,
                id: account.id,
                revision: revision.clone()?,
                opened: **lease.as_ref()?,
            })
        });
        runtime::open_over(
            io,
            &request,
            Options {
                profile,
                pictures: self.pictures.clone(),
                ..Options::default()
            },
        )
        .await
    }

    /// The choice opening applies: the pick, else the one the Chat's record kept.
    fn permission_before_session(
        &self,
        recorded: Option<&str>,
        picked: Option<&str>,
    ) -> Option<Setting> {
        let choice = picked
            .map(str::to_owned)
            .or_else(|| runtime::recorded_permission(recorded))?;
        Some(report::permission_setting(choice))
    }

    fn record_permission(&self, recorded: Option<&str>, value: &str) -> Option<String> {
        runtime::record_choice(recorded, value)
    }
}

/// The real Codex runtime over scripted pipes, for `crate::host_script`.
#[cfg(test)]
pub(crate) fn scripted() -> crate::host_script::Runtime {
    scripted_with_reconciliation(false)
}

/// As [`scripted`], with the list requests of background-task reconciliation on: the
/// fixture plays them.
#[cfg(test)]
pub(crate) fn scripted_reconciling() -> crate::host_script::Runtime {
    scripted_with_reconciliation(true)
}

#[cfg(test)]
fn scripted_with_reconciliation(reconcile_terminals: bool) -> crate::host_script::Runtime {
    let real = Arc::new(CodexAdapter::new());
    // The handshake fixtures play no settings requests.
    let options = Options {
        client_version: "0.0.0-test".to_owned(),
        list_settings: false,
        reconcile_terminals,
        pictures: real.pictures.clone(),
        ..Options::default()
    };
    crate::host_script::Runtime {
        real,
        capabilities: discovery::capabilities(None),
        open: Box::new(move |io, request| {
            let options = options.clone();
            Box::pin(async move { runtime::open_over(io, &request, options).await })
        }),
    }
}
