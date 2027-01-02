//! The internal adapter interface shared by the Codex adapter, the Claude bridge
//! transport and the fake adapter. It is not the React interface.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use ticketd_core::ChatFileDiff;
use tokio::sync::{Mutex, OwnedMutexGuard, mpsc};

/// Capacity of a runtime's event channel. The supervisor keeps receiving while
/// commands are pending. Each adapter handles saturation in its transport.
pub const EVENT_BUFFER: usize = 1028;

/// Upper bound for ordinary [`ProviderDetail`] payloads, excluding applied edits.
pub const MAX_PROVIDER_DETAIL_BYTES: usize = 16 * 1024;
/// Complete applied edits have a separate budget from ordinary Step details.
pub(crate) const MAX_APPLIED_EDIT_BYTES: usize = 256 * 1024;
pub(crate) const MAX_PROPOSED_EDIT_BYTES: usize = 256 * 1024;

macro_rules! string_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }
        }
    };
}

string_id!(
    /// ticketd's identity for one submission attempt. It supplies correlation, not a
    /// provider-side idempotency guarantee.
    SubmissionId
);
string_id!(
    /// The harness's own session identity, distinct from Chat identity.
    NativeSessionId
);
string_id!(
    /// A turn identity as the adapter reports it for the current runtime.
    NativeTurnId
);
string_id!(
    /// A message or tool item inside a turn.
    NativeItemId
);
string_id!(
    /// A live approval or question awaiting an answer in the current runtime.
    NativeRequestId
);
string_id!(
    /// A background task as the harness identifies it, unique within the Chat (Claude's
    /// task ID, Codex's process ID, Antigravity's tool call ID).
    NativeBackgroundTaskId
);
string_id!(
    /// A sub-agent as the harness identifies it, unique within the Chat (Claude's task
    /// ID, Codex's child thread ID, Antigravity's child conversation ID).
    NativeSubAgentId
);

/// Identifies one provider process owned by a Chat. The supervisor assigns a new
/// generation on every open; commands and events from another generation are stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuntimeGeneration(pub u64);

/// A registered harness's stable identity and declared policy.
pub type Harness = &'static ticketd_core::harnesses::HarnessDescriptor;

// ---------------------------------------------------------------------------
// Inspection and capabilities
// ---------------------------------------------------------------------------

/// Shared executable checks. Some installations can run system Chats but
/// cannot verify the identity of a named account.
#[derive(Clone)]
pub struct Installations {
    pub system: Inspection,
    pub named: Inspection,
}

/// What an installation probe observed. A failed probe is not an incompatibility verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inspection {
    Installed {
        executable: PathBuf,
        version: Option<String>,
        login: LoginState,
        capabilities: Capabilities,
    },
    Incompatible {
        executable: PathBuf,
        version: Option<String>,
        /// The capability or version the installation lacks.
        requirement: String,
    },
    NotInstalled,
    ProbeFailed {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginState {
    SignedIn,
    SignedOut,
    /// Signed in through an API key or cloud provider rather than the harness
    /// subscription. The harness chose this from the user's own configuration; ticketd
    /// never selects it.
    NonSubscription,
    Unknown,
}

/// Identifies a device-local harness login target without exposing its display name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HarnessTarget {
    pub harness_id: &'static str,
    pub profile_id: Option<uuid::Uuid>,
}

impl HarnessTarget {
    pub const fn system(harness_id: &'static str) -> Self {
        Self {
            harness_id,
            profile_id: None,
        }
    }

    pub const fn profile(harness_id: &'static str, profile_id: uuid::Uuid) -> Self {
        Self {
            harness_id,
            profile_id: Some(profile_id),
        }
    }
}

/// Combined outcome of probing a [`HarnessTarget`] in one adapter pass.
#[derive(Clone)]
pub struct TargetProbe {
    pub inspection: Inspection,
    pub usage: Option<HarnessUsage>,
    pub options: Option<Result<HarnessOptions, String>>,
}

/// Provider-reported rate-limit state from a live mid-turn event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitStatus {
    Allowed,
    Warning,
    Rejected,
}

/// One live rate-limit window reported mid-turn.
/// Utilization is stored in hundredths of a percent (`0..=10_000`) so [`EventKind`] keeps `Eq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveUsageWindow {
    pub label: String,
    pub used_percent_x100: Option<u16>,
    pub resets_at: Option<u64>,
    pub scope: Option<UsageScope>,
}

impl LiveUsageWindow {
    pub fn from_percent(percent: f64) -> Option<u16> {
        (percent.is_finite() && (0.0..=100.0).contains(&percent))
            .then(|| (percent * 100.0).round() as u16)
    }

    pub fn used_percent(&self) -> Option<f64> {
        self.used_percent_x100.map(|v| f64::from(v) / 100.0)
    }
}

/// Live mid-turn rate-limit update emitted by an active runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRateLimitUpdate {
    pub status: Option<RateLimitStatus>,
    pub replaces_all: bool,
    pub windows: Vec<LiveUsageWindow>,
    pub observed_at: u64,
}

/// A device-local account observation from the harness, independent of any Chat.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, serde::Serialize)]
pub struct HarnessUsage {
    pub state: UsageState,
    /// An opaque, process-local key to distinguish accounts with the same display name.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    pub account: Option<String>,
    pub plan: Option<String>,
    /// Unix seconds when the harness last answered the usage request.
    pub read_at: Option<u64>,
    pub windows: Vec<UsageWindow>,
}

impl HarnessUsage {
    pub fn empty(state: UsageState) -> Self {
        Self {
            state,
            identity: None,
            account: None,
            plan: None,
            read_at: None,
            windows: Vec::new(),
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageState {
    Reported,
    NotReported,
    Unavailable,
    SignedOut,
    IdentityUnknown,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, serde::Serialize)]
pub struct UsageWindow {
    pub label: String,
    pub used_percent: f64,
    /// Unix seconds, when the harness supplies a reset.
    pub resets_at: Option<u64>,
    /// Scope backed by provider identifiers. An absent scope makes no applicability claim.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<UsageScope>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageScope {
    Account,
    Model(Option<String>),
}

pub(crate) fn device_usage_identity(value: impl std::hash::Hash) -> String {
    use std::hash::{BuildHasher, RandomState};
    static IDENTITIES: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
    format!(
        "{:016x}",
        IDENTITIES.get_or_init(RandomState::new).hash_one(value)
    )
}

pub type HandoverAccountNonce = uuid::Uuid;

/// A fresh login check. The process identity still matches the displayed preview
/// and live session. The proof only compares fresh observations for one handoff.
pub struct HandoverAccountProbe {
    pub login: LoginState,
    pub identity: Option<String>,
    pub binding: Option<ticketd_core::HandoverAccountBinding>,
}

impl HandoverAccountProbe {
    pub fn without_binding(login: LoginState, identity: Option<String>) -> Self {
        Self {
            login,
            identity,
            binding: None,
        }
    }

    pub fn with_binding(
        login: LoginState,
        identity: Option<String>,
        nonce: uuid::Uuid,
        account: &[Option<&str>],
    ) -> Self {
        use sha2::{Digest, Sha256};
        let binding = (login == LoginState::SignedIn
            && identity.is_some()
            && account
                .first()
                .is_some_and(|first| first.is_some_and(|id| !id.trim().is_empty())))
        .then(|| {
            let encoded = serde_json::json!(account).to_string();
            let digest = Sha256::new()
                .chain_update(b"ticketd:handoff:account:v1")
                .chain_update(nonce.as_bytes())
                .chain_update(encoded)
                .finalize();
            ticketd_core::HandoverAccountBinding {
                nonce,
                proof: format!("{digest:x}"),
            }
        });
        Self {
            login,
            identity,
            binding,
        }
    }
}

/// Effective support for one operation, with the behavior it has and why we believe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capability<B> {
    Supported { behavior: B, evidence: String },
    Unsupported { reason: String },
    Unknown { reason: String },
}

impl<B> Capability<B> {
    pub fn behavior(&self) -> Option<&B> {
        match self {
            Self::Supported { behavior, .. } => Some(behavior),
            Self::Unsupported { .. } | Self::Unknown { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteeringBehavior {
    /// Applying steering input may interrupt tools that are already running.
    pub interrupts_tools: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Adding input to the active turn. Without it the supervisor queues.
    pub steering: Capability<SteeringBehavior>,
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub generation: RuntimeGeneration,
    /// The Chat the runtime serves, given to the harness process as
    /// `ticketd_core::CHAT_ID_VARIABLE` so the ticketd CLI it runs credits that Chat.
    pub chat_id: String,
    /// Per-process proof, omitted for probes or opens without a saved Chat.
    pub secret: Option<ticketd_core::app_channel::SessionSecret>,
    pub codex_account: Option<ticketd_core::CodexAccount>,
    pub working_directory: PathBuf,
    pub session: SessionStart,
    /// Set for the Chat of an Automation run. `None` leaves the model, permissions and
    /// tools to the harness's own configuration, with the person there to approve.
    pub unattended: Option<Unattended>,
    /// The settings to apply before opening the session for dispatch. A permission
    /// restart carries over the session's confirmed values and any later picks.
    /// An unattended run leaves it empty: its model comes from `unattended`.
    pub settings: StartSettings,
    /// What the harness last reported in effect for this Chat, as recorded
    /// (`ticketd_core::Chat::effective_settings`). A harness whose resumed session
    /// does not keep its settings opens it with these where nothing was picked.
    pub recorded_settings: Option<String>,
    /// The ticketd CLI executable. Its folder goes first on the harness process's
    /// `PATH`, so the agent runs it by its name, `ticketd`, and never needs its path.
    pub ticketd_cli: Option<PathBuf>,
    /// The Chat began as an Automation run's (its session, if any, started unattended),
    /// and is the person's now, resumed or opened fresh: the harness must be told the person's own
    /// approvals and sandbox, or it would keep the agent's.
    pub taken_over: bool,
    /// The session answers for a saved Agent: the Harness's own shared memory is turned
    /// off for it, so it neither reads nor keeps what that Agent is told.
    pub isolate_memory: bool,
    /// The Agent's scratchpad, which exists: the harness is let write there without
    /// asking, for this session only. `None` for an Automation that may not edit files.
    pub scratchpad: Option<PathBuf>,
    /// A person's own Chat, not an adviser's: the session is given the tool that runs
    /// the Design commands without a question for each (ADR 0081). An adapter that has
    /// no way to give one leaves the Agent its shell, which asks.
    pub design_tool: bool,
    /// The Chat that builds a template (ADR 0119): the session gets the ticketd command
    /// line and nothing else, as [`draft_only_tools`] says, with the person there. An
    /// adapter that cannot limit a session so must refuse to open it.
    pub draft_only: bool,
}

/// How a harness runs when nobody is there to approve: it never asks, and anything
/// outside `tools` is denied. An adapter must never widen this to full access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unattended {
    /// The Automation run, given to the harness process as
    /// `ticketd_core::AUTOMATION_RUN_ID_VARIABLE` so the ticketd CLI it runs logs its
    /// writes as an Automation's.
    pub run_id: String,
    /// The saved Automation Agent, absent for a Today helper using an app directly.
    pub agent: Option<String>,
    /// `None` is the harness's default model.
    pub model: Option<String>,
    /// The agent's switches as saved. Codex reads through its shell, which needs
    /// both `run_commands` and `any_command`.
    pub tools: ticketd_core::AutomationAgentTools,
    /// How many turns the agent may take, where the harness can cap them. Codex
    /// cannot.
    pub turn_limit: u32,
    /// The Agent of a Workflow step: it gets only the tools its access names.
    pub for_step: bool,
}

/// The commands of the tool a template builder's Chat in Claude Code has for its draft:
/// Claude Code's "don't ask" mode refuses a shell command that carries a whole file.
pub(crate) const DRAFT_VERBS: [&str; 2] = ["show", "save"];
/// The Chat's own draft is the only one it may save.
pub(crate) const DRAFT_REFUSED_OPTIONS: [&str; 1] = ["--id"];
pub(crate) const DRAFT_TOOL_DESCRIPTION: &str = "Read or save this Chat's template draft. \
    `arguments` are what would follow `ticketd template draft`, one string each: [\"show\"], or \
    [\"save\", \"--file\", \"-\", \"--revision\", \"N\"] with the whole JSON file in `stdin`. Always save \
    with this tool: a shell command that carries the file is refused.";

/// What a template builder's Chat may use: nothing but the ticketd command line, which
/// refuses that Chat everything except reading and saving its own draft.
pub(crate) fn draft_only_tools() -> Unattended {
    Unattended {
        run_id: String::new(),
        agent: None,
        model: None,
        tools: ticketd_core::AutomationAgentTools {
            read_files: false,
            edit_files: false,
            use_web: false,
            run_commands: false,
            any_command: false,
            allowed_commands: Vec::new(),
        },
        // A person's conversation has no end of its own.
        turn_limit: 10_000,
        for_step: true,
    }
}

/// Settings a session opens with. `None` leaves the harness's own setting.
/// Values are option ids the harness listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartSettings {
    pub model: Option<String>,
    /// With no `model`, the harness's default rather than the one the Chat last ran
    /// with (`OpenRequest::recorded_settings`), which another participant used.
    pub forget_recorded_model: bool,
    pub effort: Option<String>,
    /// A confirmed effort carried across a permission restart and model change.
    /// The harness can keep the new model's default if it no longer offers this level.
    pub retain_effort_if_supported: bool,
    pub permission: Option<String>,
}

impl StartSettings {
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.effort.is_none() && self.permission.is_none()
    }
}

/// Resuming restores native history only. It never resubmits input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionStart {
    New,
    Resume(NativeSessionId),
    /// Non-destructively forks `session` inclusively through `up_to`.
    Branch {
        session: NativeSessionId,
        up_to: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    pub submission: SubmissionId,
    pub generation: RuntimeGeneration,
    pub kind: SubmissionKind,
    /// The person's words. Without `context` this is all the Harness is given, and it
    /// already holds what ticketd adds to an ordinary input.
    pub text: String,
    /// Labelled parts of an addressed input, to be supplied ahead of `text` in this order.
    pub context: Vec<String>,
    pub attachments: Vec<ticketd_core::ChatAttachmentContent>,
}

/// Holds one Automation run's dispatch fence from the final ownership check
/// through its Prompt's transport write.
pub struct AutomationPromptAdmission {
    pub(crate) fence: Arc<Mutex<()>>,
    pub(crate) open_workspace: crate::host::WorkspaceOpener,
    pub(crate) lifecycle: Arc<crate::host::HostLifecycle>,
    pub(crate) workspace_generation: u64,
    pub(crate) chat_id: String,
    pub(crate) run_id: String,
    pub(crate) chat: Option<Arc<crate::advice::ChatPromptAdmission>>,
}

/// The last check, under the transport writer lock, before handing a Prompt to a Harness.
pub enum PromptAdmission {
    Automation(AutomationPromptAdmission),
    Chat(Arc<crate::advice::ChatPromptAdmission>),
}

impl PromptAdmission {
    pub async fn lock(&self) -> Option<OwnedMutexGuard<()>> {
        match self {
            Self::Automation(run) => Some(run.fence.clone().lock_owned().await),
            Self::Chat(_) => None,
        }
    }

    pub fn check(&self) -> Result<(), Refusal> {
        match self {
            Self::Automation(run) => run.check(),
            Self::Chat(input) => input.check(),
        }
    }

    pub(crate) async fn for_write(
        admission: Option<Self>,
    ) -> Result<Option<OwnedMutexGuard<()>>, Refusal> {
        if let Some(admission) = admission {
            let guard = admission.lock().await;
            admission.check()?;
            Ok(guard)
        } else {
            Ok(None)
        }
    }
}

impl AutomationPromptAdmission {
    /// Rechecks independently ended runs immediately before attempting the write.
    pub fn check(&self) -> Result<(), Refusal> {
        self.check_owner()?;
        self.chat.as_ref().map_or(Ok(()), |chat| chat.check())
    }

    pub(crate) fn check_owner(&self) -> Result<(), Refusal> {
        if !self
            .lifecycle
            .serves_workspace_generation(self.workspace_generation)
        {
            return Err(Refusal::RuntimeClosed);
        }
        let workspace = (self.open_workspace)();
        // A checkout can itself refuse once a replacement begins. Check the
        // generation again before interpreting its error as failed storage.
        // The lease pins the file until this check is finished. Admission also
        // owns the input pipe, which restore must quiesce before swapping files.
        if !self
            .lifecycle
            .serves_workspace_generation(self.workspace_generation)
        {
            return Err(Refusal::RuntimeClosed);
        }
        let workspace = workspace.map_err(|_| Refusal::AutomationPromptOwnershipUnavailable)?;
        match workspace.unattended_chat_owned_by_run(&self.chat_id, &self.run_id) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::AutomationPromptNotAllowed),
            Err(_) => Err(Refusal::AutomationPromptOwnershipUnavailable),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmissionKind {
    /// Expects no active turn.
    StartTurn,
    /// Expects `expected_turn` to still be the active turn.
    Steer { expected_turn: NativeTurnId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionResponse {
    pub generation: RuntimeGeneration,
    pub request: NativeRequestId,
    pub answer: InteractionAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractionAnswer {
    Approval(ApprovalDecision),
    NativeApproval(String),
    Answers(Vec<QuestionAnswer>),
    /// The host refused admission. Carry the reason to the harness without choosing an answer.
    Refuse(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    Allow,
    AllowForSession,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionAnswer {
    pub question_id: String,
    pub values: Vec<String>,
}

/// One harness setting a person can choose for the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKey {
    Model,
    Effort,
    Permission,
}

/// Asks the harness to use `value` (an option id it reported) for `setting`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingChange {
    pub generation: RuntimeGeneration,
    pub setting: SettingKey,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptRequest {
    pub generation: RuntimeGeneration,
    pub expected_turn: NativeTurnId,
}

/// Asks the harness to stop one sub-agent and what it started, leaving the main agent and
/// every other sub-agent running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopSubAgentRequest {
    pub generation: RuntimeGeneration,
    pub sub_agent: NativeSubAgentId,
}

/// Asks the harness to stop one background task, leaving the turn, the sub-agents and
/// every other task running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopBackgroundTaskRequest {
    pub generation: RuntimeGeneration,
    pub task: NativeBackgroundTaskId,
    /// The sub-agent that owns the task; `None` for the main agent. Codex needs the
    /// thread the process runs on.
    pub owner: Option<NativeSubAgentId>,
}

/// Sends text to one known sub-agent in this runtime. The adapter checks that the same
/// run is still active for a steer, or that no run has begun for a new message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendSubAgentRequest {
    pub generation: RuntimeGeneration,
    pub sub_agent: NativeSubAgentId,
    pub submission: SubmissionId,
    pub kind: SubmissionKind,
    pub text: String,
}

// ---------------------------------------------------------------------------
// Command outcomes
// ---------------------------------------------------------------------------

/// Why a command was refused before anything was written to the harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The command names a generation other than this runtime's.
    StaleGeneration { current: RuntimeGeneration },
    /// The expected turn is not the active turn.
    TurnMismatch { active: Option<NativeTurnId> },
    /// The harness has not confirmed the previous start.
    StartUnconfirmed,
    /// No live request has this identity: never issued, already answered or withdrawn.
    UnknownRequest,
    /// No sub-agent with this identity runs now.
    UnknownSubAgent,
    /// No background task with this identity runs now.
    UnknownBackgroundTask,
    /// The effective capabilities do not include this operation.
    Unsupported,
    /// The active harness or model explicitly excludes image input.
    ImageInputUnsupported,
    /// An image exceeds this harness's input size limit.
    ImageInputTooLarge,
    /// The host could not prepare a readable handoff copy from a saved snapshot.
    AttachmentUnavailable,
    /// The runtime was closed, replaced or lost before the write.
    RuntimeClosed,
    /// The named Codex account must be checked before accepting new input.
    CodexAccountUnavailable,
    /// The login approved for an opening handoff could not be verified.
    SystemCodexAccountChanged,
    /// The Automation has lost ownership at the write boundary.
    AutomationPromptNotAllowed,
    /// The Host could not read Automation ownership at the write boundary.
    AutomationPromptOwnershipUnavailable,
    /// The opening can no longer go to that Agent or continue that assignment.
    HandoverDestinationGone,
    /// The opening contains private context that changed before the write.
    HandoverContextChanged,
    /// The Host could not verify the opening at the write boundary.
    HandoverContextUnavailable,
    /// A pending change of who does the Chat's work holds it.
    Held,
}

impl Refusal {
    /// Why a command was not sent, as a person reads it after "because".
    pub fn reason(&self) -> &'static str {
        match self {
            Self::StaleGeneration { .. } => "the harness session had been replaced",
            Self::TurnMismatch { .. } => "the turn it was meant for had ended",
            Self::StartUnconfirmed => "the harness has not confirmed the previous message",
            Self::UnknownRequest => "the request was no longer open",
            Self::UnknownSubAgent => "the sub-agent was no longer running",
            Self::UnknownBackgroundTask => "the background task was no longer running",
            Self::Unsupported => "the harness can't do that here",
            Self::ImageInputUnsupported => "image input is unavailable for this Chat",
            Self::ImageInputTooLarge => "an attached image is too large for the harness",
            Self::AttachmentUnavailable => {
                "the Chat could not prepare an attachment file for the harness"
            }
            Self::RuntimeClosed => "the harness session had closed",
            Self::CodexAccountUnavailable => {
                "the original Codex account must be checked in Settings"
            }
            Self::SystemCodexAccountChanged => {
                "the system Codex login changed or could not be verified"
            }
            Self::Held => "a handoff is waiting in this Chat",
            Self::HandoverDestinationGone => {
                "the new Agent or its assignment was no longer available"
            }
            Self::HandoverContextChanged => "what was agreed to for this handoff changed",
            Self::HandoverContextUnavailable => "ticketd could not check the handoff context",
            Self::AutomationPromptNotAllowed => "the Automation no longer had confirmed ownership",
            Self::AutomationPromptOwnershipUnavailable => {
                "ticketd could not check whether the Automation still owned this Chat"
            }
        }
    }

    pub(crate) fn attachment_error(&self) -> ticketd_core::Error {
        ticketd_core::Error::Chat(format!(
            "Chat attachments could not be sent: {}.",
            self.reason()
        ))
    }
}

/// Submission evidence available when `submit` returns. It never describes task
/// completion; the terminal outcome is [`EventKind::TurnEnded`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// Known not sent. Safe to queue or dispatch again.
    NotSent(Refusal),
    /// Handed to the harness; acknowledgment is pending and may arrive later as
    /// [`EventKind::SubmissionEvidence`]. Possibly delivered: never resend.
    Written,
    /// The harness acknowledged the input for this turn.
    Acknowledged { turn: NativeTurnId },
    /// The harness explicitly refused the input. Safe to queue.
    Rejected { reason: String },
    /// Written, then the runtime was lost before any reply. Never resend.
    UnknownAfterLoss,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespondOutcome {
    /// The answer was written to the live request. Resolution is observed separately.
    Sent,
    NotSent(Refusal),
    UnknownAfterLoss,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterruptOutcome {
    /// The harness accepted the request. The turn ends only with
    /// [`EventKind::TurnEnded`]; tools may still be running.
    Acknowledged,
    NotSent(Refusal),
    /// Written without an acknowledgment: timeout or loss of contact.
    Unconfirmed,
}

/// What the harness did with a [`StopBackgroundTaskRequest`]. The task's own end is
/// reported as [`EventKind::BackgroundTaskEnded`], stopped by the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopBackgroundTaskOutcome {
    /// The harness was asked and took the request.
    Asked,
    /// The harness does not run it now.
    NotRunning,
    /// Not sent: `Refusal::Unsupported` when the harness cannot stop one task alone.
    NotSent(Refusal),
    /// The harness refused, or answered with a failure.
    Refused { reason: String },
    /// Written without an answer in time, or contact was lost.
    Unconfirmed,
}

/// What the harness did with a [`StopSubAgentRequest`]. The sub-agent's own end is reported
/// as [`EventKind::SubAgentEnded`], by the person when the harness was asked to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopSubAgentOutcome {
    /// The harness was asked and took the request.
    Asked,
    /// The harness does not run it now.
    NotRunning,
    /// This harness cannot stop one sub-agent alone.
    Unsupported,
    /// The harness refused, or answered with a failure.
    Refused { reason: String },
    /// Written without an answer in time, or contact was lost.
    Unconfirmed,
}

/// What the harness did with a [`SettingChange`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingOutcome {
    /// The harness accepted it; it takes effect as [`Setting::applies_from`] says.
    Applied,
    /// The harness, or ticketd before writing, refused it.
    Refused { reason: String },
    /// Written without an answer in time: the harness may still use the old value.
    Unconfirmed,
    /// A permission change requires replacing the process and resuming the session.
    /// The adapter confirms the requested settings before returning the replacement.
    ReopenSession,
    /// This harness cannot change this setting from ticketd.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseOutcome {
    /// Every owned process was observed to exit.
    Confirmed { exit_code: Option<i32> },
    /// Cleanup ran out of time or could not observe the whole process tree.
    Unconfirmed { reason: String },
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

pub type EventStream = mpsc::Receiver<RuntimeEvent>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeEvent {
    pub generation: RuntimeGeneration,
    pub kind: EventKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    SessionIdentified {
        native_session: NativeSessionId,
    },
    /// Evidence about an earlier submission, including one whose `submit` already
    /// returned `Written` or timed out, or one made in an earlier generation.
    SubmissionEvidence {
        submission: SubmissionId,
        evidence: DeliveryEvidence,
    },
    TurnStarted {
        turn: NativeTurnId,
        /// Who started the turn when the person did not: the harness, resuming the main
        /// agent by itself (naming the sub-agent whose finish it follows when it is
        /// known), or ticketd waking it. `None`: the person's message did.
        origin: Option<TurnOrigin>,
    },
    /// Latest inclusive main-agent branch point observed during `turn` (e.g. a Claude Code
    /// chain entry UUID).
    TurnBranchPoint {
        turn: NativeTurnId,
        branch_point: String,
    },
    /// Streamed text. May be coalesced or lost; `MessageCompleted` is authoritative.
    TextDelta {
        turn: NativeTurnId,
        item: NativeItemId,
        text: String,
    },
    /// The full final text of one assistant message, replacing its deltas.
    MessageCompleted {
        turn: NativeTurnId,
        item: NativeItemId,
        text: String,
    },
    /// The latest state of one tool item. `output` is whatever the harness reported so
    /// far; the supervisor bounds what it stores.
    ToolUpdated {
        turn: NativeTurnId,
        item: NativeItemId,
        title: String,
        status: ToolStatus,
        output: Option<String>,
        detail: Option<ProviderDetail>,
    },
    /// A sub-agent began, or was resumed for another run. It opens no turn: the run is
    /// recorded in the turn that is active, if one is. A sub-agent seen again with the
    /// same `run` changes nothing; one with another `run` is a resume.
    SubAgentStarted(SubAgentStart),
    /// A known thread loaded again and can report fresh input availability.
    SubAgentDirectInputRefreshNeeded(NativeSubAgentId),
    /// The loaded sub-agent's current ability to receive a person's input.
    SubAgentDirectInput {
        sub_agent: NativeSubAgentId,
        available: bool,
    },
    /// A thread unloaded before the adapter confirmed this start. This releases
    /// the reservation while late delivery evidence can still arrive.
    SubAgentStartInvalidated {
        sub_agent: NativeSubAgentId,
        submission: SubmissionId,
    },
    /// Native acknowledgment or a correlated echo of a person-sent sub-agent message.
    SubAgentInputAccepted {
        sub_agent: NativeSubAgentId,
        submission: SubmissionId,
        run: NativeTurnId,
        /// The adapter has processed the native start reply or seen the echoed run's lifecycle.
        launch_confirmed: bool,
    },
    /// An accepted start's run was seen only after ending. No live run or
    /// owned interaction changes as a result.
    SubAgentInputEnded {
        sub_agent: NativeSubAgentId,
        submission: SubmissionId,
        run: NativeTurnId,
        outcome: SubAgentOutcome,
        detail: Option<String>,
    },
    /// A reply refusing a direct message after the caller stopped waiting.
    SubAgentInputRejected {
        sub_agent: NativeSubAgentId,
        submission: SubmissionId,
    },
    /// More is known of a sub-agent: its words, or that it moved to the background.
    SubAgentUpdated {
        sub_agent: NativeSubAgentId,
        run: Option<String>,
        background: Option<bool>,
        /// A JSON object merged over what the Chat keeps of what the harness said.
        native: Option<Value>,
    },
    /// A run of a sub-agent ended. It never ends a turn.
    SubAgentEnded {
        sub_agent: NativeSubAgentId,
        run: Option<String>,
        outcome: SubAgentOutcome,
        /// What the harness said went wrong, for a run that failed.
        detail: Option<String>,
    },
    /// The latest state of one tool item of a sub-agent: a Step it owns. It belongs to
    /// no turn of its own, so it opens none.
    SubAgentToolUpdated {
        sub_agent: NativeSubAgentId,
        item: NativeItemId,
        title: String,
        status: ToolStatus,
        output: Option<String>,
        detail: Option<ProviderDetail>,
    },
    /// One complete message of a sub-agent, its own words and not the main agent's reply:
    /// said in the turn that is active, if one is, and opening none.
    SubAgentMessage {
        sub_agent: NativeSubAgentId,
        item: NativeItemId,
        text: String,
    },
    /// The latest state of one reasoning item of a sub-agent. Times are milliseconds
    /// since the Unix epoch. `run` is the harness's ID for the run it belongs to.
    SubAgentReasoningUpdated {
        sub_agent: NativeSubAgentId,
        run: Option<String>,
        item: NativeItemId,
        running: bool,
        started_at: Option<i64>,
        ended_at: Option<i64>,
        text: Option<String>,
    },
    /// The files a sub-agent's run changed, as of now: its own list, apart from the
    /// main agent's `FilesChanged`.
    SubAgentFilesChanged {
        sub_agent: NativeSubAgentId,
        run: Option<String>,
        files: Vec<FileChange>,
    },
    /// A background task began, or was seen for the first time. A task seen again with
    /// the same `run` changes nothing; one with a newer `run` replaces the older run.
    /// It opens no turn. Ambient and housekeeping tasks are never reported.
    BackgroundTaskStarted(BackgroundTaskStart),
    /// More is known of a running task: its title, summary or tool. Only the fields set
    /// are applied. A frame whose `run` is older than the task's newest is dropped.
    BackgroundTaskUpdated(BackgroundTaskUpdate),
    /// A running task's progress: a summary line and token usage.
    BackgroundTaskProgress(BackgroundTaskProgress),
    /// New output of a running task, appended in order.
    BackgroundTaskOutputDelta(BackgroundTaskOutputDelta),
    /// A task ended. It never ends a turn.
    BackgroundTaskEnded(BackgroundTaskEnd),
    /// Every task the harness says is running now, for one owner scope or the whole Chat
    /// (level-triggered reconciliation). A live task absent from `running` and not
    /// recently ended is stale; the supervisor settles it only after a grace window, so a
    /// trailing `BackgroundTaskEnded` still carries its real outcome.
    BackgroundTasksSnapshot(BackgroundTasksSnapshot),
    InteractionRequested(InteractionRequest),
    /// The live request is gone; later answers to it are refused.
    InteractionResolved {
        request: NativeRequestId,
        resolution: InteractionResolution,
    },
    /// What the adapter saw that bears on how `turn` ended, sent just before its
    /// [`EventKind::TurnEnded`] and only when there is something to say. The adapter
    /// reports; the supervisor decides how the turn reads (see [`TurnEvidence`]).
    TurnEvidence {
        turn: NativeTurnId,
        evidence: TurnEvidence,
    },
    /// Terminal outcome of a turn, with the submissions the harness correlated to it.
    /// `outcome` is what the harness itself said happened.
    TurnEnded {
        turn: NativeTurnId,
        outcome: TurnOutcome,
        submissions: Vec<SubmissionId>,
    },
    /// The provider process or its transport is gone. Always the last event.
    RuntimeLost {
        exit_code: Option<i32>,
        /// Diagnostic detail, which may include a bounded tail of stderr.
        diagnostics: String,
    },
    /// A non-terminal observation about the session or a turn. It never starts, ends
    /// or fails a turn; a turn named here stays active.
    Notice {
        turn: Option<NativeTurnId>,
        kind: NoticeKind,
        message: String,
        detail: Option<ProviderDetail>,
    },
    /// The latest state of one reasoning item, replacing its earlier state. Times are
    /// milliseconds since the Unix epoch, as the harness reported them or as its
    /// events were observed; `text` is only what the harness showed, and is `None`
    /// when it showed nothing or redacted it.
    ReasoningUpdated {
        turn: NativeTurnId,
        item: NativeItemId,
        running: bool,
        started_at: Option<i64>,
        ended_at: Option<i64>,
        text: Option<String>,
        /// A heading the harness itself marked, never one made from the text's words.
        heading: Option<String>,
    },
    /// The turn's whole plan as the harness reported it, replacing its earlier one.
    PlanUpdated {
        turn: NativeTurnId,
        plan: Plan,
    },
    /// Every file the turn changed so far, replacing the earlier list.
    FilesChanged {
        turn: NativeTurnId,
        files: Vec<FileChange>,
    },
    /// How full the session's context window is, as the harness reported it.
    ContextUsage(ContextUsage),
    /// Live rate-limit update reported by the harness during a running session.
    RateLimitsUpdated(LiveRateLimitUpdate),
    /// The harness compacted the session's context.
    Compacted,
    /// The session's choosable settings and their current values, replacing the earlier.
    SettingsState(HarnessSettings),
    /// The slash commands the harness lists for the session, replacing the earlier.
    CommandsListed(Vec<HarnessCommand>),
    /// Provider traffic the adapter does not model. Never completion or approval.
    Unknown {
        summary: String,
        detail: ProviderDetail,
    },
}

/// Who started a turn the person did not, as the harness or ticketd said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOrigin {
    pub by: TurnStarter,
    /// The sub-agent whose finish this turn follows, when that is known.
    pub sub_agent: Option<NativeSubAgentId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnStarter {
    /// The harness resumed the main agent by itself.
    Harness,
    /// ticketd sent the message that woke the main agent after a sub-agent finished.
    Ticketd,
    /// ticketd continued the Chat after a usage limit reset, as the person asked.
    TicketdContinue,
}

/// A sub-agent run beginning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubAgentStart {
    pub sub_agent: NativeSubAgentId,
    /// The harness's ID for this run, when it names runs.
    pub run: Option<String>,
    /// The sub-agent that started this one; `None` when the main agent did.
    pub parent: Option<NativeSubAgentId>,
    /// The tool item (a Step) that started it.
    pub tool: Option<NativeItemId>,
    pub background: bool,
    /// A direct message started this run, independently of any Main Chat turn.
    pub started_by_person: bool,
    /// What the harness said about it, as one JSON object (`description`,
    /// `subagent_type`, `prompt`, `model`): stored as given and read when a view is built.
    pub native: Value,
}

/// How a sub-agent run ended, as the harness said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubAgentOutcome {
    Completed,
    Failed,
    /// Stopped, and by whom as far as the harness can tell.
    Stopped(SubAgentStopper),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubAgentStopper {
    Person,
    MainAgent,
}

/// What kind of work a background task is, as the adapter classified it.
pub use ticketd_core::BackgroundTaskKind;

/// A background task beginning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTaskStart {
    pub task: NativeBackgroundTaskId,
    /// The harness's ID for this run of the task, when it names runs; orders frames.
    pub run: Option<String>,
    pub kind: BackgroundTaskKind,
    /// The sub-agent that owns it; `None` when the main agent started it.
    pub owner: Option<NativeSubAgentId>,
    /// The tool item (a Step) that started it.
    pub tool: Option<NativeItemId>,
    /// What the harness calls it (a description); the supervisor falls back to `command`.
    pub title: Option<String>,
    pub command: Option<String>,
    pub output_file: Option<String>,
}

/// A change to a running task. Every field but `task` is optional: only what is set
/// is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTaskUpdate {
    pub task: NativeBackgroundTaskId,
    pub run: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub tool: Option<NativeItemId>,
    pub output_file: Option<String>,
    /// The task moved into (or out of) the owner's foreground.
    pub background: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTaskProgress {
    pub task: NativeBackgroundTaskId,
    pub run: Option<String>,
    pub summary: Option<String>,
    pub usage: Option<BackgroundTaskUsage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BackgroundTaskUsage {
    pub total_tokens: u64,
    pub tool_uses: Option<u64>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTaskOutputDelta {
    pub task: NativeBackgroundTaskId,
    pub run: Option<String>,
    /// The text appended; the supervisor bounds what it keeps.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTaskEnd {
    pub task: NativeBackgroundTaskId,
    pub run: Option<String>,
    pub outcome: BackgroundTaskOutcome,
    pub summary: Option<String>,
    /// Exit code, when the harness reported one.
    pub exit_code: Option<i32>,
    /// What the harness said went wrong, for a task that failed.
    pub detail: Option<String>,
    pub output_file: Option<String>,
}

/// How a background task ended, as the harness said. The supervisor sets `Stopped` by
/// the person when ticketd asked for the stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundTaskOutcome {
    Completed,
    Failed,
    /// Stopped, and by whom as far as the harness can tell.
    Stopped(BackgroundTaskStopper),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundTaskStopper {
    Person,
    MainAgent,
    /// The harness ended it by itself (a restart, a timeout).
    Harness,
}

/// The running tasks of the whole Chat, whoever owns them: a snapshot is never scoped to one
/// sub-agent, so a task missing from it is stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTasksSnapshot {
    /// The tasks the harness lists as running, in any order.
    pub running: Vec<BackgroundTaskStart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<PlanStep>,
    /// The harness's own note about the plan.
    pub explanation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStepStatus,
    /// The words the harness shows while this step runs ("Running tests").
    pub active_label: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// As the harness named it: absolute, or relative to the working directory.
    pub path: String,
    pub kind: FileChangeKind,
    /// Line counts only when the harness reported the change's lines.
    pub added_lines: Option<u32>,
    pub removed_lines: Option<u32>,
    /// The harness reported the change as made, not only as attempted.
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed { from: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextUsage {
    /// Tokens in use.
    pub used: u64,
    /// The window's size in tokens.
    pub window: u64,
    /// What the harness says fills the window; empty when it did not say.
    pub categories: Vec<ContextCategory>,
    /// Where the harness compacts on its own, in tokens.
    pub compacts_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextCategory {
    pub name: String,
    pub tokens: u64,
}

/// A slash command the harness offers, as the composer's `/` menu lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessCommand {
    /// Without its slash: "review".
    pub name: String,
    pub description: Option<String>,
}

/// A skill the harness can invoke by name in the Chat's folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HarnessSkill {
    pub name: String,
    pub description: String,
}

/// The settings a harness reports for the session. `None` is a setting it did not
/// report, which is never offered as a choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HarnessSettings {
    pub model: Option<Setting>,
    pub effort: Option<Setting>,
    pub permission: Option<Setting>,
}

impl HarnessSettings {
    pub fn get(&self, key: SettingKey) -> Option<&Setting> {
        match key {
            SettingKey::Model => self.model.as_ref(),
            SettingKey::Effort => self.effort.as_ref(),
            SettingKey::Permission => self.permission.as_ref(),
        }
    }

    pub fn get_mut(&mut self, key: SettingKey) -> Option<&mut Setting> {
        match key {
            SettingKey::Model => self.model.as_mut(),
            SettingKey::Effort => self.effort.as_mut(),
            SettingKey::Permission => self.permission.as_mut(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// The option id in effect, when the harness said.
    pub current: Option<String>,
    /// In the harness's order; effort levels from lowest to highest.
    pub options: Vec<SettingOption>,
    /// Why ticketd cannot change it, when it cannot.
    pub unchangeable: Option<String>,
    pub applies_from: AppliesFrom,
    /// The model the harness says answered, when it is not the one chosen.
    pub answered_by: Option<String>,
}

impl Setting {
    /// Why `value` cannot be chosen, or `None` when it can.
    pub fn refusal(&self, value: &str) -> Option<String> {
        if let Some(reason) = &self.unchangeable {
            return Some(reason.clone());
        }
        match self.options.iter().find(|option| option.id == value) {
            None => Some(format!("{value} is not one of the choices it offers")),
            Some(option) if !option.allowed => {
                Some(format!("{} is not allowed by its settings", option.label))
            }
            Some(_) => None,
        }
    }
}

/// What a harness offers before any session exists, as it reported it: the models it
/// lists, each with its own effort levels, and its permission modes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HarnessOptions {
    pub models: Vec<ModelChoice>,
    /// Why model discovery failed when permission choices are still available.
    pub model_list_error: Option<String>,
    /// `current` is the harness's own setting when it said; `unchangeable` when
    /// ticketd cannot choose it.
    pub permission: Option<Setting>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub model: SettingOption,
    /// From lowest to highest; `is_default` marks the model's own default.
    pub efforts: Vec<SettingOption>,
    /// The model this choice runs, by name, when the harness lists it as an alias
    /// ("Default" runs "Opus 5.5"). `None` when it is its own name or unknown.
    pub runs_as: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub is_default: bool,
    /// For a model option, the model id the harness says this row runs ("haiku" runs
    /// "claude-haiku-5-5"), when it names one other than its own `id`.
    pub resolved: Option<String>,
    /// For a permission option, what it allows, when known.
    pub permission: Option<PermissionKind>,
    /// The harness's own policy allows choosing it.
    pub allowed: bool,
}

/// The harness's own name for the model an agent reported, from the models it lists:
/// the row with that id, else the row that runs it ("haiku" runs "claude-haiku-5-5";
/// never the harness's `default` row, which names no model), each also when the
/// reported id carries a date the listing leaves off. `None` when none lists it. The one
/// rule behind every place a model is named (the ticket's label, a sub-agent's brief
/// and tooltip).
pub fn model_display_name(reported: &str, options: &[SettingOption]) -> Option<String> {
    let dated = |id: &str| id.len() > 3 && reported.starts_with(id);
    let by = |matches: &dyn Fn(&SettingOption) -> bool| {
        options
            .iter()
            .filter(|option| matches(option))
            .max_by_key(|option| option.id.len())
    };
    by(&|option| option.id == reported)
        .or_else(|| {
            by(&|option| !option.is_default && option.resolved.as_deref() == Some(reported))
        })
        .or_else(|| by(&|option| dated(&option.id)))
        .or_else(|| {
            by(&|option| !option.is_default && option.resolved.as_deref().is_some_and(dated))
        })
        .map(|option| option.label.clone())
}

impl SettingOption {
    pub(crate) fn from_permission(
        choice: &ticketd_core::harnesses::PermissionChoice,
        allowed: bool,
    ) -> Self {
        use ticketd_core::harnesses::PermissionSemantics;
        Self {
            id: choice.id.to_owned(),
            label: choice.label.to_owned(),
            description: choice.description.map(str::to_owned),
            is_default: choice.is_default,
            resolved: None,
            permission: match choice.semantics {
                PermissionSemantics::OwnSettings => None,
                PermissionSemantics::Ask => Some(PermissionKind::Ask),
                PermissionSemantics::AcceptEdits => Some(PermissionKind::AcceptEdits),
                PermissionSemantics::ReadOnly => Some(PermissionKind::ReadOnly),
                PermissionSemantics::FullAccess => Some(PermissionKind::FullAccess),
            },
            allowed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    ReadOnly,
    Ask,
    AcceptEdits,
    /// Runs every tool without asking, outside any sandbox. The person's choice for
    /// their own Chat; an Automation's agent never runs with it (`Unattended`).
    FullAccess,
}

/// When a change the harness accepted takes effect in the harness itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppliesFrom {
    NextTurn,
    /// From the harness's next model request, which may be inside a running turn.
    NextRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// The harness is retrying on its own. Do not submit an application-level retry.
    Retrying,
    /// A harness warning, such as a rerouted model or a configuration problem.
    Warning,
    /// The settings the harness reports as in effect for this session, in `detail`.
    EffectiveSettings,
    /// An optional tool, MCP server or model the session asked for is unavailable.
    /// `message` names it and is kept as a notice in the conversation. It is never the
    /// Chat's problem: the rest of the session goes on and ticketd substitutes nothing.
    CapabilityUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryEvidence {
    /// An explicit provider acknowledgment of the input.
    Acknowledged { turn: NativeTurnId },
    /// Provider output correlated to the input, without an explicit acknowledgment.
    Processing { turn: NativeTurnId },
    /// The provider refused the input after `submit` had returned.
    Rejected { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Succeeded,
    Failed,
    /// The person declined it when the harness asked, so it never ran.
    Declined,
    /// It reported failure after an interrupt had been written for its turn. The
    /// failure is the interrupt's doing, not the tool's; the supervisor leaves the
    /// tool unfinished rather than failed.
    FailedAfterInterrupt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionRequest {
    pub request: NativeRequestId,
    /// The turn the request arrived in. `None` for a sub-agent's request: it is not the
    /// turn's, and does not end with it.
    pub turn: Option<NativeTurnId>,
    /// The sub-agent that asked; `None` when the main agent did. A request lives as long
    /// as its asker: a sub-agent's is withdrawn when that sub-agent's run ends (the
    /// adapter then reports [`EventKind::InteractionResolved`]), never because the
    /// turn it arrived in did.
    pub owner: Option<NativeSubAgentId>,
    /// The tool item an approval is about, when the harness names it: its decision is
    /// told on that step.
    pub item: Option<NativeItemId>,
    pub kind: InteractionKind,
    pub detail: Option<ProviderDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractionKind {
    Approval {
        /// What would run or change: the command, or a summary of the action. When the
        /// harness gave only its reason, that reason.
        description: String,
        /// Why the harness asks, kept apart from `description`.
        reason: Option<String>,
        /// The decisions this harness accepts for this request.
        decisions: Vec<ApprovalDecision>,
        /// Live proposed text. An empty list means this edit has no reliable preview.
        proposed_edits: Option<Vec<ChatFileDiff>>,
    },
    NativeApproval {
        description: String,
        reason: Option<String>,
        options: Vec<ApprovalOption>,
        proposed_edits: Option<Vec<ChatFileDiff>>,
    },
    Question {
        questions: Vec<Question>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalOption {
    pub id: String,
    pub label: String,
    pub warning: Option<String>,
    /// The provider's own presentation kind, when understood. Selection still uses the ID.
    pub kind: Option<ApprovalOptionKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalOptionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

impl InteractionKind {
    /// An approval of `subject` asked for `reason`. With only a reason, the reason is the
    /// description, so it is never dropped; with neither, `fallback` is.
    pub fn approval(
        subject: Option<&str>,
        reason: Option<&str>,
        fallback: &str,
        decisions: Vec<ApprovalDecision>,
    ) -> Self {
        let (description, reason) = match (subject, reason) {
            (Some(subject), reason) => (subject, reason),
            (None, Some(reason)) => (reason, None),
            (None, None) => (fallback, None),
        };
        Self::Approval {
            description: description.to_owned(),
            reason: reason.map(str::to_owned),
            decisions,
            proposed_edits: None,
        }
    }

    pub(crate) fn with_proposed_edits(mut self, edits: Vec<ChatFileDiff>) -> Self {
        if let Self::Approval { proposed_edits, .. } = &mut self {
            *proposed_edits = Some(edits);
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub prompt: String,
    /// Empty when the answer is free text.
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
}

/// One choice of a question. Its label is what is shown and what is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionOption {
    pub label: String,
    /// What the harness says about the choice, when it says anything.
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionResolution {
    Answered,
    /// The harness cancelled the request before an answer arrived.
    Withdrawn,
}

/// Observations about the end of a turn that the harness did not put into its own
/// outcome. An adapter reports them as it saw them and never decides what they mean:
/// how the turn and its tools read is settled in one place, the supervisor's
/// `outcome` module, so every harness is read by the same rules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnEvidence {
    /// The adapter wrote an interrupt for this turn before it ended. Reported by an
    /// adapter whose harness does not itself say that a turn was interrupted (Claude
    /// Code ends it with an unsuccessful result); a harness that does (Codex) leaves
    /// this unset.
    pub interrupt_written: bool,
    /// An unattended session's allowed tools denied something during the turn, in the
    /// adapter's words: the tool, or the file it could not change. Nobody approves
    /// for such a session, so the agent did not do what it set out to do with it,
    /// whatever else it then said.
    pub denied: Option<String>,
    /// An unattended session's harness could not start a command, and why. Set only
    /// by a harness that reports that on the command itself.
    pub not_started: Option<String>,
}

impl TurnEvidence {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What the harness itself reported about how a turn ended. The evidence sent with it
/// can change how the turn reads (see [`TurnEvidence`]); this alone never does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnOutcome {
    Completed,
    Interrupted,
    Failed(Problem),
}

/// A failure the UI explains alongside the activity state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub message: String,
    pub detail: Option<ProviderDetail>,
    /// When the provider said the limit behind this failure resets, in seconds since
    /// the Unix epoch, read with [`reset_time`]. `None` when it did not say.
    pub resets_at: Option<i64>,
}

/// A provider's reset time as seconds since the Unix epoch, or `None` when the value
/// is not a time: not a whole number, negative, or past year 9999. A value too large
/// for seconds is read as milliseconds.
pub fn reset_time(value: &serde_json::Value) -> Option<i64> {
    let at = value.as_i64()?;
    let seconds = if at > ticketd_core::CHAT_RESET_TIME_MAX {
        at / 1000
    } else {
        at
    };
    (0..=ticketd_core::CHAT_RESET_TIME_MAX)
        .contains(&seconds)
        .then_some(seconds)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    NotInstalled,
    IncompatibleVersion,
    LoginRequired,
    QuotaExhausted,
    /// Native history for a resume is missing or unreadable.
    NativeHistoryUnavailable,
    SessionInUse,
    /// A required permission or sandbox capability is unavailable.
    PermissionUnavailable,
    /// An unattended turn used up its turn limit before finishing.
    TurnLimitReached,
    /// An unattended turn tried a tool outside its allowed tools.
    ToolDenied,
    Other,
}

/// Provider-specific data kept for display or diagnosis, bounded at construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDetail {
    kind: String,
    payload: String,
    original_bytes: usize,
}

impl ProviderDetail {
    /// `kind` is the provider's name for the payload, such as a method or message type.
    pub fn new(kind: impl Into<String>, payload: &str) -> Self {
        let mut end = payload.len().min(MAX_PROVIDER_DETAIL_BYTES);
        while !payload.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            kind: kind.into(),
            payload: payload[..end].to_owned(),
            original_bytes: payload.len(),
        }
    }

    /// A reader can compact a JSON payload to its own evidence budget before it
    /// reaches storage. Cutting the serialized string here would break its shape.
    pub(crate) fn from_compacted_tool_input(
        kind: &str,
        payload: String,
        original_bytes: usize,
    ) -> Self {
        Self {
            kind: kind.to_owned(),
            payload,
            original_bytes,
        }
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn payload(&self) -> &str {
        &self.payload
    }

    pub fn original_bytes(&self) -> usize {
        self.original_bytes
    }

    pub fn truncated(&self) -> bool {
        self.payload.len() < self.original_bytes
    }
}

// ---------------------------------------------------------------------------
// Adapter interface
// ---------------------------------------------------------------------------

/// One harness integration. Opening starts a provider process for a single Chat.
#[async_trait]
pub trait HarnessAdapter: Send + Sync {
    fn harness(&self) -> Harness;

    /// Reads verified in-memory preview bytes scoped to the Chat they came from.
    fn read_step_picture(&self, _chat_id: &str, _id: &str, _original: bool) -> Option<Vec<u8>> {
        None
    }

    /// The current Step picture availability for this Chat, with observed local loss.
    fn list_step_pictures(&self, _chat_id: &str) -> Vec<crate::StepPictureAvailability> {
        Vec::new()
    }

    /// Static attachment constraints. The live runtime rechecks the current model and
    /// permissions when it prepares the saved input for delivery.
    fn attachment_refusal(
        &self,
        attachments: &[ticketd_core::ChatAttachmentContent],
    ) -> Option<Refusal> {
        (!attachments.is_empty()).then_some(Refusal::Unsupported)
    }

    /// Whether this harness supports device-local named account profiles.
    fn supports_profiles(&self) -> bool {
        false
    }

    /// Whether [`Self::probe_target`] combines readiness and usage in a single pass.
    fn combines_readiness_and_usage(&self) -> bool {
        false
    }

    /// Validates that `target` names this adapter and (when unsupported) no profile.
    fn validate_target(&self, target: HarnessTarget) -> Result<(), String> {
        if target.harness_id != self.harness().key.as_str() {
            return Err(format!(
                "target harness '{}' does not match adapter '{}'",
                target.harness_id,
                self.harness().key.as_str()
            ));
        }
        if target.profile_id.is_some() && !self.supports_profiles() {
            return Err(format!(
                "{} does not support named account profiles",
                self.harness().name
            ));
        }
        Ok(())
    }

    /// Probes readiness, optional usage, and optional catalog facts for `target` in one pass.
    async fn probe_target(&self, target: HarnessTarget) -> TargetProbe {
        if let Err(reason) = self.validate_target(target) {
            return TargetProbe {
                inspection: Inspection::ProbeFailed { reason },
                usage: None,
                options: None,
            };
        }
        let inspection = self.inspect_target(target).await;
        let usage = if matches!(inspection, Inspection::Installed { .. })
            && self.harness().supports_usage
        {
            Some(self.read_usage_target(target).await)
        } else {
            None
        };
        TargetProbe {
            inspection,
            usage,
            options: None,
        }
    }

    /// Observes the system login for a handoff. The identity is opaque and may
    /// only be compared within this process. An adapter whose account observation
    /// can go stale should make a fresh one here.
    async fn probe_handover_account(&self, _nonce: uuid::Uuid) -> HandoverAccountProbe {
        let found = self
            .probe_target(HarnessTarget::system(self.harness().key.as_str()))
            .await;
        let login = match found.inspection {
            Inspection::Installed { login, .. } => login,
            _ => LoginState::Unknown,
        };
        HandoverAccountProbe::without_binding(login, found.usage.and_then(|usage| usage.identity))
    }

    /// Probes installation and login state for `target`.
    async fn inspect_target(&self, target: HarnessTarget) -> Inspection {
        if let Err(reason) = self.validate_target(target) {
            return Inspection::ProbeFailed { reason };
        }
        self.inspect().await
    }

    /// Reads account and usage state for `target`.
    async fn read_usage_target(&self, target: HarnessTarget) -> HarnessUsage {
        if target.harness_id != self.harness().key.as_str() {
            return HarnessUsage::empty(UsageState::Unavailable);
        }
        match target.profile_id {
            Some(id) => self.read_profile_usage(id).await,
            None => self.read_usage().await,
        }
    }

    /// Lists options (models, efforts, permissions) for `target`.
    async fn options_target(&self, target: HarnessTarget) -> Result<HarnessOptions, String> {
        self.validate_target(target)?;
        self.options().await
    }

    /// Lists enabled skills in `folder` for `target`.
    async fn skills_target(
        &self,
        target: HarnessTarget,
        folder: &std::path::Path,
    ) -> Result<Vec<HarnessSkill>, String> {
        self.validate_target(target)?;
        self.skills(folder).await
    }

    /// Starts a provider process for `target` with `request.generation`.
    async fn open_target(
        &self,
        target: HarnessTarget,
        request: OpenRequest,
    ) -> Result<OpenedRuntime, Problem> {
        if let Err(message) = self.validate_target(target) {
            return Err(Problem {
                kind: ProblemKind::Other,
                message,
                detail: None,
                resets_at: None,
            });
        }
        self.open(request).await
    }

    /// Releases any idle warm helper processes before updating the harness executable.
    async fn prepare_update(&self) {}

    /// Closes and removes any cached warm helper targeting `target` (e.g., before removing an account).
    async fn evict_target(&self, _target: HarnessTarget) {}

    /// Probes the installation, login and capabilities without starting a session.
    async fn inspect(&self) -> Inspection;

    /// Device-local named profiles available for tracking, and the configured default.
    fn usage_profiles(&self) -> std::io::Result<(Vec<uuid::Uuid>, Option<uuid::Uuid>)> {
        Ok((Vec::new(), None))
    }

    /// Installation facts shared by a harness with multiple local accounts.
    async fn inspect_installation(&self) -> Option<Installations> {
        None
    }

    /// Cheap device-local change detection across competing executable candidates.
    fn installation_fingerprint(&self) -> Option<u64> {
        None
    }

    /// Checks one login against the shared installation.
    async fn inspect_login(
        &self,
        _executable: &std::path::Path,
        _account_id: Option<uuid::Uuid>,
    ) -> LoginState {
        LoginState::Unknown
    }

    /// Reads usage for a verified named account without opening a Chat.
    async fn read_profile_usage(&self, _account_id: uuid::Uuid) -> HarnessUsage {
        HarnessUsage::empty(UsageState::NotReported)
    }

    async fn read_usage_at(
        &self,
        executable: &std::path::Path,
        account_id: Option<uuid::Uuid>,
    ) -> HarnessUsage {
        let _ = executable;
        match account_id {
            Some(id) => self.read_profile_usage(id).await,
            None => self.read_usage().await,
        }
    }

    /// Reads the harness's account and usage without opening a Chat.
    async fn read_usage(&self) -> HarnessUsage {
        HarnessUsage::empty(UsageState::NotReported)
    }

    /// Starts a provider process for `request.generation` with a new or resumed
    /// native session.
    async fn open(&self, request: OpenRequest) -> Result<OpenedRuntime, Problem>;

    /// Asks the installed harness what it offers, without starting a session or
    /// sending anything to a model. `Err` says why it could not tell.
    async fn options(&self) -> Result<HarnessOptions, String> {
        Err("this harness does not report its options before a session".to_owned())
    }

    /// Lists enabled skills for a folder without starting a session.
    async fn skills(&self, _folder: &std::path::Path) -> Result<Vec<HarnessSkill>, String> {
        Ok(Vec::new())
    }

    /// The permission a session opened for a person's Chat would start with, shown
    /// while none runs: `picked`, the person's choice for that session, else what the
    /// Chat's record (`OpenRequest::recorded_settings`) says it runs with when opened
    /// again. It is what opening does, so a Chat in Full access says so before its
    /// next message. `None` when the harness's own configuration would decide.
    fn permission_before_session(
        &self,
        recorded: Option<&str>,
        picked: Option<&str>,
    ) -> Option<Setting> {
        let _ = (recorded, picked);
        None
    }

    /// The Chat's record (`recorded`) with `value` as the permission a session opened
    /// for it again starts with, saved as soon as the person's change is accepted: a
    /// restart before the next message must not bring back a mode they left. `None`
    /// when there is no record to change.
    fn record_permission(&self, recorded: Option<&str>, value: &str) -> Option<String> {
        let _ = (recorded, value);
        None
    }
}

#[derive(Debug)]
pub struct OpenedRuntime {
    pub runtime: Arc<dyn HarnessRuntime>,
    pub events: EventStream,
    /// Capabilities in effect for this session, which may differ from inspection.
    pub capabilities: Capabilities,
}

/// A live provider process bound to one runtime generation. Methods may be called
/// concurrently and must not block the adapter's protocol reader.
#[async_trait]
pub trait HarnessRuntime: Send + Sync + std::fmt::Debug {
    /// Whether the selected model accepts image input, if the harness reported it.
    fn supports_image_input(&self) -> Option<bool> {
        None
    }

    /// A running turn can be served by a different model from the next turn.
    fn supports_steer_image_input(&self) -> Option<bool> {
        self.supports_image_input()
    }

    /// Hands input to the harness after rechecking generation and expected turn
    /// immediately before the write.
    async fn submit(&self, submission: Submission) -> DispatchOutcome;

    /// The built-in runtimes check admission at the bounded transport
    /// write, then release it before waiting for evidence from the harness.
    async fn submit_with_admission(
        &self,
        submission: Submission,
        admission: Option<PromptAdmission>,
    ) -> DispatchOutcome {
        let _guard = match PromptAdmission::for_write(admission).await {
            Ok(guard) => guard,
            Err(refusal) => return DispatchOutcome::NotSent(refusal),
        };
        self.submit(submission).await
    }

    /// Answers a live approval or question. Each request accepts one answer.
    async fn respond(&self, response: InteractionResponse) -> RespondOutcome;

    /// Requests interruption of the expected active turn.
    async fn interrupt(&self, request: InterruptRequest) -> InterruptOutcome;

    /// Interrupts the work of every sub-agent the harness still runs, whether or not a
    /// turn is active: a harness that keeps them running when the main agent's turn is
    /// interrupted (Codex's child threads) must be told about each one. Each sub-agent's
    /// own end is reported as [`EventKind::SubAgentEnded`]. Nothing to do by default.
    async fn interrupt_sub_agents(&self, generation: RuntimeGeneration) {
        let _ = generation;
    }

    /// Stops one sub-agent, and the sub-agents it started, whether or not a turn is active.
    /// The harness reports each one's end as [`EventKind::SubAgentEnded`]; ticketd asked,
    /// so it is the person's stop. A harness that cannot stop one alone says so.
    async fn stop_sub_agent(&self, request: StopSubAgentRequest) -> StopSubAgentOutcome {
        let _ = request;
        StopSubAgentOutcome::Unsupported
    }

    /// Stops one background task, whether or not a turn is active. The harness reports
    /// its end as [`EventKind::BackgroundTaskEnded`]; ticketd asked, so it is the
    /// person's stop. A harness that cannot stop one alone says so.
    async fn stop_background_task(
        &self,
        request: StopBackgroundTaskRequest,
    ) -> StopBackgroundTaskOutcome {
        let _ = request;
        StopBackgroundTaskOutcome::NotSent(Refusal::Unsupported)
    }

    /// Refreshes input availability for a known live sub-agent. The adapter reports
    /// the result in its ordered event stream alongside the thread's other lifetime events.
    async fn refresh_sub_agent_direct_input(&self, _sub_agent: NativeSubAgentId) {}

    /// Sends a direct message or steer to a sub-agent whose harness confirms support.
    async fn send_sub_agent(&self, request: SendSubAgentRequest) -> DispatchOutcome {
        self.send_sub_agent_with_admission(request, None).await
    }

    async fn send_sub_agent_with_admission(
        &self,
        request: SendSubAgentRequest,
        admission: Option<PromptAdmission>,
    ) -> DispatchOutcome {
        let _ = (request, admission);
        DispatchOutcome::NotSent(Refusal::Unsupported)
    }

    /// Changes a session setting. The supervisor calls it only between turns, so each
    /// turn runs on one set of settings.
    async fn change_setting(&self, change: SettingChange) -> SettingOutcome {
        let _ = change;
        SettingOutcome::Unsupported
    }

    /// Stops the owned process with bounded cleanup and ends the event stream.
    /// The host may call this again to check for exit after an unconfirmed result.
    async fn close(&self) -> CloseOutcome;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_detail_truncates_on_a_character_boundary_and_reports_it() {
        let payload = "é".repeat(MAX_PROVIDER_DETAIL_BYTES);

        let detail = ProviderDetail::new("item/unknown", &payload);

        assert_eq!(detail.payload().len(), MAX_PROVIDER_DETAIL_BYTES);
        assert_eq!(detail.original_bytes(), 2 * MAX_PROVIDER_DETAIL_BYTES);
        assert!(detail.truncated());
        assert!(!ProviderDetail::new("item/unknown", "short").truncated());
    }
}
