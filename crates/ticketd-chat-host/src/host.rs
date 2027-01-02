//! The host-facing Chat interface: one supervisor per Chat behind a small set of
//! commands and a subscription. A later step maps it onto Tauri commands and events.

mod automation_control;

use automation_control::{Control, ReplyPayload, ReplyRoute, TakeoverStage};

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, TryLockError};
use std::time::Duration;

use ticketd_core::{
    ChatAttachmentContent, ChatInputChange, ChatInputReceipt, ChatLink, ChatMessage,
    ChatMessageNote, ChatQueueEdit, ChatSnapshot, Error, FailureKind, ManagedWorktreeUse,
    Workspace, WorkspaceGuard,
};
use tokio::sync::{Mutex as AsyncMutex, oneshot, watch};
use tokio::time::{Instant, sleep, timeout, timeout_at};

use crate::AddressSource;
use crate::StopReason;
use crate::monitor::HarnessMonitor;
use crate::supervisor::{Command, CommandSender, Reply, Route, Sources, Supervisor, bounded_close};
use crate::unattended::{UnattendedChat, set_aside_first_message};
use crate::{
    ContextUsage, EventKind, HarnessAdapter, HarnessCommand, HarnessRuntime, HarnessSettings,
    InteractionAnswer, InteractionKind, NativeSessionId, OpenRequest, Problem, ProblemKind,
    RuntimeGeneration, SessionStart, SettingKey, SettingOutcome, StartSettings, SteeringBehavior,
    Subscription,
};
use ticketd_core::Addressing;

/// Provisional bounds, to be measured in #267.
pub const TEXT_UPDATE_INTERVAL: Duration = Duration::from_millis(100);
pub const TEXT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(1);
/// How long Stop waits for the turn to end before reporting it unconfirmed.
pub const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound for each cleanup step (interrupt, final event, exit) when a runtime is stopped.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
// Bounds shutdown as a whole, including time spent waiting behind another command.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(45);
/// How long an adapter waits for its process to exit before killing it. It stays below
/// `CLOSE_TIMEOUT`, so the kill has happened by the time the supervisor stops waiting.
pub const ADAPTER_CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
const _: () = assert!(ADAPTER_CLOSE_TIMEOUT.as_millis() < CLOSE_TIMEOUT.as_millis());
/// How long one write to a harness may take before the harness counts as not reading.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a harness check waits for sign-in and its options before it reports
/// what it found without them.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a written new turn may go without any confirmation before its delivery is
/// recorded as uncertain and the Chat stops showing as working. Provisional (#267).
pub const DELIVERY_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(120);
/// History items in the snapshot a view receives on attach.
pub const SNAPSHOT_ITEMS: usize = 200;

/// Lends the workspace for one short operation, as every other desktop command has it:
/// from the desktop's warm session (ADR 0016), which lets go of the file for a restore.
pub type WorkspaceOpener = Arc<dyn Fn() -> Result<WorkspaceGuard, Error> + Send + Sync>;

/// The ticketd context for a Chat (see `context::for_chat`), given the Chat ID and
/// its Agent's scratchpad, read when a harness
/// session starts. `Ok(None)` sends nothing; an error is told to the person and the
/// session starts without context. It may block, so it runs off the async threads.
pub type ContextSource =
    Arc<dyn Fn(&str, Option<&std::path::Path>) -> Result<Option<String>, String> + Send + Sync>;

/// The name of the tool record that keeps the context text a session was started with,
/// so the transcript shows what the agent was given apart from the person's words.
pub const CONTEXT_RECORD_NAME: &str = "ticketd context";

pub use ticketd_core::AGENT_CHANGES_RECORD_NAME;

/// The detail recorded on a turn ticketd itself stopped on Quit (see [`crate::StopReason`]).
pub const STOPPED_BY_TICKETD: &str = "ticketd stopped this Chat";

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// A command failed before it could proceed, leaving the Chat usable.
    #[error(transparent)]
    Core(Error),
    #[error(
        "Chat storage failed: {0}. No new work is accepted; work already sent may have continued"
    )]
    StorageFailed(String),
    #[error("this request is no longer waiting for an answer")]
    InteractionExpired,
    #[error("This Chat already has eight open questions.")]
    QuestionQueueFull,
    #[error("Could not save the approval prompt in the Workspace.")]
    ApprovalPromptNotSaved(#[source] Box<HostError>),
    #[error("contact with the harness was lost; whether the answer arrived is unknown")]
    ContactLost,
    #[error(
        "The Chat is waiting for the previous harness to exit. Tools it started may still be running."
    )]
    PermissionRestartCleanupUnconfirmed,
    #[error("{}", .0.message)]
    Harness(Problem),
    #[error("no adapter is available for harness '{0}'")]
    HarnessUnavailable(String),
    #[error("that sub-agent is not running")]
    SubAgentGone,
    #[error("the harness did not stop the sub-agent: {0}")]
    SubAgentNotStopped(String),
    #[error("that background task is not running")]
    BackgroundTaskGone,
    #[error("the harness did not stop the background task: {0}")]
    BackgroundTaskNotStopped(String),
    #[error("the harness did not confirm stopping the background task in time")]
    BackgroundTaskUnconfirmed,
    #[error("Message to the sub-agent was not sent: {}", .0.reason())]
    SubAgentInputRefused(crate::Refusal),
    #[error("The harness refused the message to the sub-agent: {0}")]
    SubAgentInputRejected(String),
    #[error(
        "The harness did not confirm the message to the sub-agent. Check its transcript before sending it again."
    )]
    SubAgentInputUnconfirmed,
    #[error("The destination sign-in changed or could not be verified. Review it and send again.")]
    HandoverAccountChanged,
    #[error("the Chat is already starting its harness")]
    Busy,
    #[error("the Chat is working; try again when it has finished")]
    Working,
    #[error("ticketd is quitting")]
    Quitting,
    #[error("the workspace is being restored from a backup; try again when it has finished")]
    Restoring,
    #[error("Chat is turned off")]
    TurnedOff,
}

/// Both publication and tool calls use the same one-shot Chat approval.
pub enum PromptOutcome {
    Allowed,
    Declined,
    Expired,
    Full,
    NotSaved,
    Closing,
    Unavailable,
}

impl PromptOutcome {
    pub fn from_host(answer: Option<Result<crate::ApprovalDecision, HostError>>) -> Self {
        use crate::ApprovalDecision;
        match answer {
            Some(Ok(ApprovalDecision::Allow)) => Self::Allowed,
            Some(Ok(ApprovalDecision::Deny)) => Self::Declined,
            Some(Err(HostError::InteractionExpired)) => Self::Expired,
            Some(Err(HostError::QuestionQueueFull)) => Self::Full,
            Some(Err(HostError::ApprovalPromptNotSaved(_) | HostError::StorageFailed(_))) => {
                Self::NotSaved
            }
            Some(Err(HostError::Quitting)) => Self::Closing,
            Some(Ok(ApprovalDecision::AllowForSession))
            | Some(Err(
                HostError::Core(_)
                | HostError::ContactLost
                | HostError::PermissionRestartCleanupUnconfirmed
                | HostError::Harness(_)
                | HostError::HarnessUnavailable(_)
                | HostError::SubAgentGone
                | HostError::SubAgentNotStopped(_)
                | HostError::BackgroundTaskGone
                | HostError::BackgroundTaskNotStopped(_)
                | HostError::BackgroundTaskUnconfirmed
                | HostError::SubAgentInputRefused(_)
                | HostError::SubAgentInputRejected(_)
                | HostError::SubAgentInputUnconfirmed
                | HostError::HandoverAccountChanged
                | HostError::Busy
                | HostError::Working
                | HostError::Restoring
                | HostError::TurnedOff,
            ))
            | None => Self::Unavailable,
        }
    }
}

impl From<Error> for HostError {
    fn from(error: Error) -> Self {
        if is_refusal(&error) || error.kind() == FailureKind::WorkspaceLocked {
            Self::Core(error)
        } else {
            Self::StorageFailed(error.to_string())
        }
    }
}

/// Errors that mean the core rejected one request, as opposed to storage failing.
pub(crate) fn is_refusal(error: &Error) -> bool {
    matches!(
        error,
        Error::Chat(_)
            | Error::InvalidToday(_)
            | Error::ChatNotFound(_)
            | Error::ChatTrashed(_)
            | Error::ChatSubmissionUnresolved(_)
            | Error::ChatHandoverPending(_)
            | Error::HandoverWaits { .. }
            | Error::RestartScheduled { .. }
            | Error::RequestConflict(_)
            | Error::UploadLimit { .. }
            | Error::NotFound(_)
            | Error::DocumentNotFound(_)
            | Error::ProjectNotFound(_)
            | Error::ProjectArchived(_)
            | Error::AutomationAgentNotFound(_)
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    /// Start a turn when idle; steer the active turn when the harness supports
    /// steering; otherwise queue.
    Auto,
    /// Save to the visible queue without steering.
    Queue,
    /// Start a turn when idle; otherwise wait in the queue until the turn ends.
    AfterTurn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeMode {
    /// Reopen the Chat's native session in a replacement process.
    Native,
    /// Reopen after a readiness check only when the Chat is idle.
    NativeIfIdle,
    /// Start a new native session for the same Chat. `history` is the text the person
    /// selected; it is prepended to the next input and nothing is replayed.
    FreshSession { history: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Working,
    WaitingForYou,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopState {
    Requested,
    /// The harness accepted the interruption; the turn has not ended yet.
    Acknowledged,
    /// No confirmation arrived in time. Tools may still be running.
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatProblem {
    RuntimeLost {
        detail: String,
    },
    /// The harness did not start. After a failed native resume, offer a fresh session.
    OpenFailed {
        problem: Problem,
        native_resume: bool,
    },
    /// The harness did not accept a new turn; the input is back in the queue.
    DispatchRefused {
        detail: String,
    },
    StorageFailed {
        detail: String,
    },
    /// Stopping the harness could not be confirmed; processes may remain.
    CleanupUnconfirmed {
        reason: String,
    },
}

/// A request that can be answered right now. Stored interactions are history only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveInteraction {
    pub interaction_id: String,
    pub kind: InteractionKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatLive {
    pub activity: Activity,
    /// A provider process is running for this Chat.
    pub running: bool,
    /// How many sub-agents run now (nested ones too). With no turn they hold the Chat
    /// working: `activity` is `Working` and the person's Stop stops them.
    pub sub_agents: usize,
    /// How many background tasks run now, of any kind. They never hold the Chat working:
    /// the status reads them (see `attention`), and the person's Send is never held back.
    pub background_tasks: usize,
    /// A direct sub-agent start is on its way without a confirmed run yet.
    pub sub_agent_starting: bool,
    /// Native IDs of the loaded sub-agents that explicitly accept direct input.
    pub sub_agent_direct_input: HashSet<String>,
    /// The last sub-agent just finished with no turn running, and the main agent is about to
    /// resume, by itself or because ticketd tells it so: still working, with no turn yet.
    pub waking: bool,
    /// Work waits on a harness session that has not started a turn yet, and how that
    /// session opens. A process alone is not a working session: the harness can take
    /// seconds after it starts before the first turn runs.
    pub opening: Option<ticketd_core::ChatSessionOrigin>,
    /// What steering does when a send would steer; `None` means a send queues.
    pub steering: Option<SteeringBehavior>,
    /// Whether steering the running turn interrupts its tools. Unlike `steering`, a held
    /// permission change does not clear it: a steer already running keeps what it does.
    pub steering_interrupts_tools: bool,
    /// Whether a known model restriction rules an image out of the running turn.
    pub steering_images_refused: bool,
    /// A new turn was handed to the harness and nothing confirmed it yet.
    pub delivery_unconfirmed: bool,
    /// Observations are accepted locally and still await a Workspace commit.
    pub saving: bool,
    /// Input the person sent that is held to go out as soon as the session can take it,
    /// in order. It waits for no queue; see `ChatMessage::standing_while`.
    pub sending: Vec<String>,
    /// Queued input IDs held from automatic dispatch until their edits are adopted.
    pub prepared_queue_edits: HashSet<String>,
    pub interactions: Vec<LiveInteraction>,
    pub stop: Option<StopState>,
    /// Stop can retry cleanup of a retained harness even if the Chat has gone idle.
    pub can_retry_stop: bool,
    /// A pending handover holds the Chat: nothing starts or feeds a Turn in it.
    pub held: bool,
    /// Held, with no work left that this Chat's program reports: the moment to ask for
    /// its release.
    pub held_idle: bool,
    /// What the pending handover still waits for, as last asked. Empty without one.
    pub outstanding: Vec<crate::OutstandingWork>,
    pub problem: Option<ChatProblem>,
    /// The live session's last context report; a new session starts without one.
    pub context: Option<ContextReport>,
    /// The live session's settings, when its harness reported them. Boxed: it is
    /// large and most updates do not carry it changed.
    pub settings: Option<Box<LiveSettings>>,
    /// The slash commands the live session's harness lists; empty when it lists none.
    pub commands: Vec<HarnessCommand>,
}

impl ChatLive {
    /// A Chat with nothing running and nothing asked.
    pub fn idle() -> Self {
        Self {
            activity: Activity::Idle,
            running: false,
            held_idle: false,
            outstanding: Vec::new(),
            sub_agents: 0,
            background_tasks: 0,
            sub_agent_starting: false,
            sub_agent_direct_input: HashSet::new(),
            waking: false,
            opening: None,
            steering: None,
            steering_interrupts_tools: false,
            steering_images_refused: false,
            delivery_unconfirmed: false,
            saving: false,
            sending: Vec::new(),
            prepared_queue_edits: HashSet::new(),
            interactions: Vec::new(),
            stop: None,
            can_retry_stop: false,
            held: false,
            problem: None,
            context: None,
            settings: None,
            commands: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextReport {
    pub usage: ContextUsage,
    /// When it was reported, in milliseconds since the Unix epoch.
    pub at: i64,
    /// When the session last compacted its context, if it did since it started.
    pub compacted_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSettings {
    pub reported: HarnessSettings,
    /// The latest change the person asked for, per setting.
    pub changes: Vec<LiveSettingChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSettingChange {
    pub setting: SettingKey,
    pub value: String,
    pub state: SettingChangeState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingChangeState {
    /// Held while a turn runs; it is sent when the turn ends.
    Held,
    /// Sent to the harness; no answer yet.
    Sent,
    Done(SettingOutcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatView {
    pub snapshot: ChatSnapshot,
    pub live: ChatLive,
    /// Tools whose displayed output differs from the saved snapshot.
    pub preview_tool_ids: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnconfirmedCleanup {
    pub chat_id: String,
    pub reason: String,
}

/// The result of closing an Automation agent’s Harness.
#[derive(Clone)]
pub(crate) struct Closed {
    /// Why its shutdown could not be confirmed, if it could not.
    unconfirmed: Option<String>,
    settled: bool,
}

/// Outcome of calling [`ChatHost::end_owned_unattended`], preserving whether this
/// caller started cleanup separately from the shared close outcome.
#[derive(Clone)]
pub(crate) struct OwnedClose {
    pub(crate) started: bool,
    pub(crate) closed: Option<Closed>,
}

#[derive(Clone)]
pub struct ChatHost {
    inner: Arc<Inner>,
}

#[derive(Clone)]
pub(crate) struct WeakChatHost(std::sync::Weak<Inner>);

impl WeakChatHost {
    pub(crate) fn upgrade(&self) -> Option<ChatHost> {
        self.0.upgrade().map(|inner| ChatHost { inner })
    }
}

pub(crate) type FindCli = fn() -> Option<std::path::PathBuf>;

/// What every Chat's supervisor last reported, for readers that have no view attached:
/// the Chats list, the counts, and the checks before Quit or turning Chat off.
pub(crate) struct Board {
    /// Each entry with the supervisor that reported it (see `report`).
    live: Mutex<HashMap<String, (u64, ChatLive)>>,
    changed: watch::Sender<u64>,
    running_changed: watch::Sender<u64>,
    /// One signal per Chat that something is waiting on (an Automation run's agent), so
    /// the wait wakes for its own Chat and not for every Chat's every step.
    signals: Mutex<HashMap<String, watch::Sender<u64>>>,
}

impl Board {
    pub(crate) fn new() -> Self {
        Self {
            live: Mutex::new(HashMap::new()),
            changed: watch::channel(0).0,
            running_changed: watch::channel(0).0,
            signals: Mutex::new(HashMap::new()),
        }
    }

    fn live(&self) -> MutexGuard<'_, HashMap<String, (u64, ChatLive)>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(&self) -> HashMap<String, ChatLive> {
        self.live()
            .iter()
            .map(|(chat_id, (_, live))| (chat_id.clone(), live.clone()))
            .collect()
    }

    /// Called by a supervisor after each step; `None` once it has stopped.
    /// `supervisor` increases with each supervisor started, so a late report from
    /// one that was still stopping can't replace or clear its replacement's entry.
    pub(crate) fn report(&self, chat_id: &str, supervisor: u64, live: Option<ChatLive>) {
        let running_toggled = {
            let mut board = self.live();
            match live {
                Some(live) => {
                    let was_running = match board.get(chat_id) {
                        Some((owner, existing))
                            if *owner > supervisor
                                || (*owner == supervisor && existing == &live) =>
                        {
                            return;
                        }
                        Some((_, existing)) => existing.running,
                        None => false,
                    };
                    let now_running = live.running;
                    board.insert(chat_id.to_owned(), (supervisor, live));
                    was_running != now_running
                }
                None => {
                    if board.get(chat_id).map(|(owner, _)| *owner) != Some(supervisor) {
                        return;
                    }
                    board
                        .remove(chat_id)
                        .is_some_and(|(_, previous)| previous.running)
                }
            }
        };
        self.changed
            .send_modify(|count| *count = count.wrapping_add(1));
        if running_toggled {
            self.running_changed
                .send_modify(|count| *count = count.wrapping_add(1));
        }
        self.notify(chat_id);
    }

    fn signals(&self) -> MutexGuard<'_, HashMap<String, watch::Sender<u64>>> {
        self.signals.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes whoever waits on this Chat. Called when its supervisor reports and when
    /// its unattended running ends.
    pub(crate) fn notify(&self, chat_id: &str) {
        if let Some(signal) = self.signals().get(chat_id) {
            signal.send_modify(|count| *count = count.wrapping_add(1));
        }
    }

    /// Starts listening for this Chat; a change from now on wakes the receiver.
    pub(crate) fn listen(&self, chat_id: &str) -> watch::Receiver<u64> {
        self.signals()
            .entry(chat_id.to_owned())
            .or_insert_with(|| watch::channel(0).0)
            .subscribe()
    }

    /// Stops keeping a signal for this Chat once nothing waits on it.
    pub(crate) fn stop_listening(&self, chat_id: &str) {
        let mut signals = self.signals();
        if signals
            .get(chat_id)
            .is_some_and(|signal| signal.receiver_count() == 0)
        {
            signals.remove(chat_id);
        }
    }
}

struct Inner {
    open_workspace: WorkspaceOpener,
    persistence: Arc<crate::persistence::Persistence>,
    context: Option<ContextSource>,
    addressing: std::sync::OnceLock<AddressSource>,
    /// How a session finds the `ticketd` program; unset means [`crate::cli::executable`].
    find_cli: std::sync::OnceLock<FindCli>,
    board: Arc<Board>,
    adapters: HashMap<&'static str, Arc<dyn HarnessAdapter>>,
    monitor: Arc<HarnessMonitor>,
    chats: Mutex<HashMap<String, CommandSender>>,
    handover_turns: crate::handover::HandoverTurns,
    journal_rebind: RwLock<()>,
    /// The settings of each Chat that is running unattended, read when its
    /// supervisor starts.
    unattended: Mutex<HashMap<String, Arc<UnattendedChat>>>,
    automation_control: Control,
    closing_agents: Mutex<HashMap<String, watch::Receiver<Option<Closed>>>>,
    lifecycle: Arc<HostLifecycle>,
}

#[derive(Clone)]
struct RetiredRuntime {
    handle: Arc<dyn HarnessRuntime>,
    blocks_restore: bool,
    _worktree_use: Option<ManagedWorktreeUse>,
    closing: Arc<AsyncMutex<()>>,
    closed: watch::Sender<()>,
}

/// Eligibility and process cleanup outlive any one supervisor.
#[derive(Default)]
pub(crate) struct HostLifecycle {
    advice_stops: Mutex<crate::advice::AdviceStops>,
    pub(crate) sessions: crate::caller::SessionCalls,
    quitting: AtomicBool,
    /// Set while the workspace is being replaced by a backup. Checked where `quitting`
    /// is, so every clone of the host refuses to start or reach a supervisor.
    restoring: AtomicBool,
    /// Detached Prompt work must never cross a restore into a replacement file.
    workspace_generation: AtomicU64,
    /// Set while Chat is switched off in Settings, for the same reason.
    off: AtomicBool,
    // Only the old process handle survives Restore. The next supervisor reads
    // the Chat, its settings and its queue from the current Workspace.
    retired_permission_runtimes: Mutex<HashMap<String, RetiredRuntime>>,
    pending_open_cleanup: Mutex<HashSet<String>>,
    /// Lost programs of ordinary Chats whose exit isn't confirmed yet. Unlike a retired
    /// one, they don't keep the Chat from opening again.
    lost_runtimes: Mutex<HashMap<String, Vec<Arc<dyn HarnessRuntime>>>>,
    pub(crate) handovers: crate::handover::HandoverSignals,
}

impl HostLifecycle {
    pub(crate) fn advice_stops(&self) -> MutexGuard<'_, crate::advice::AdviceStops> {
        self.advice_stops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn workspace_generation(&self) -> u64 {
        self.workspace_generation.load(Ordering::SeqCst)
    }

    pub(crate) fn serves_workspace_generation(&self, generation: u64) -> bool {
        self.serving().is_ok() && self.workspace_generation() == generation
    }

    pub(crate) fn is_off(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }

    pub(crate) fn serving(&self) -> Result<(), HostError> {
        if self.quitting.load(Ordering::SeqCst) {
            return Err(HostError::Quitting);
        }
        if self.restoring.load(Ordering::SeqCst) {
            return Err(HostError::Restoring);
        }
        if self.is_off() {
            return Err(HostError::TurnedOff);
        }
        Ok(())
    }

    fn pending_open_cleanup(&self) -> MutexGuard<'_, HashSet<String>> {
        self.pending_open_cleanup
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn has_pending_open_cleanup(&self, chat_id: &str) -> bool {
        self.pending_open_cleanup().contains(chat_id)
    }

    pub(crate) fn hold_pending_open_cleanup(&self, chat_id: &str) {
        self.pending_open_cleanup().insert(chat_id.to_owned());
    }

    pub(crate) fn release_pending_open_cleanup(&self, chat_id: &str) {
        self.pending_open_cleanup().remove(chat_id);
    }

    fn retired_permission_runtimes(&self) -> MutexGuard<'_, HashMap<String, RetiredRuntime>> {
        self.retired_permission_runtimes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn has_retired_permission_runtime(&self, chat_id: &str) -> bool {
        self.retired_permission_runtimes().contains_key(chat_id)
    }

    pub(crate) fn watch_retired_runtime_cleanup(
        &self,
        chat_id: &str,
    ) -> Option<watch::Receiver<()>> {
        let retired = self.retired_permission_runtimes();
        Some(retired.get(chat_id)?.closed.subscribe())
    }

    pub(crate) fn has_runtime_cleanup(&self, chat_id: &str) -> bool {
        // A late open retires its handle before releasing the pending-open hold.
        self.has_pending_open_cleanup(chat_id) || self.has_retired_permission_runtime(chat_id)
    }

    pub(crate) fn retire_runtime(
        self: &Arc<Self>,
        chat_id: &str,
        handle: Arc<dyn HarnessRuntime>,
        blocks_restore: bool,
        worktree_use: Option<ManagedWorktreeUse>,
    ) {
        let observe_exit = worktree_use.is_some();
        let closing = Arc::new(AsyncMutex::new(()));
        self.retired_permission_runtimes().insert(
            chat_id.to_owned(),
            RetiredRuntime {
                handle,
                blocks_restore,
                _worktree_use: worktree_use,
                closing: Arc::clone(&closing),
                closed: watch::channel(()).0,
            },
        );
        if observe_exit {
            let lifecycle = Arc::clone(self);
            let chat_id = chat_id.to_owned();
            tokio::spawn(async move {
                loop {
                    let previous = lifecycle
                        .retired_permission_runtimes()
                        .get(&chat_id)
                        .cloned();
                    let Some(previous) =
                        previous.filter(|entry| Arc::ptr_eq(&entry.closing, &closing))
                    else {
                        break;
                    };
                    if lifecycle
                        .close_retired_runtime(&chat_id, previous)
                        .await
                        .is_none()
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            });
        }
    }

    async fn confirm_restore_cleanup(self: &Arc<Self>) -> Result<Vec<String>, UnconfirmedCleanup> {
        let mut retired = {
            // A late startup retires a live handle before clearing its open
            // marker. This snapshot sees unfinished cleanup in either place.
            let opens = self.pending_open_cleanup();
            if let Some(chat_id) = opens.iter().min() {
                return Err(UnconfirmedCleanup {
                    chat_id: chat_id.clone(),
                    reason: "a harness is still opening or stopping".to_owned(),
                });
            }
            self.retired_permission_runtimes()
                .iter()
                .filter(|(_, runtime)| runtime.blocks_restore)
                .map(|(chat_id, _)| chat_id.clone())
                .collect::<Vec<_>>()
        };
        retired.sort_unstable();
        if retired.is_empty() {
            return Ok(retired);
        }
        let mut set = tokio::task::JoinSet::new();
        for (index, chat_id) in retired.iter().cloned().enumerate() {
            let lifecycle = Arc::clone(self);
            set.spawn(async move {
                let unconfirmed = lifecycle.close_retired_permission_runtime(&chat_id).await;
                (index, chat_id, unconfirmed)
            });
        }
        let mut first_error: Option<(usize, UnconfirmedCleanup)> = None;
        while let Some(res) = set.join_next().await {
            if let Ok((index, chat_id, Some(reason))) = res
                && first_error.as_ref().is_none_or(|(best, _)| index < *best)
            {
                first_error = Some((index, UnconfirmedCleanup { chat_id, reason }));
            }
        }
        if let Some((_, error)) = first_error {
            return Err(error);
        }
        Ok(retired)
    }

    fn stopping_for_workspace(&self) -> bool {
        self.restoring.load(Ordering::SeqCst) || self.quitting.load(Ordering::SeqCst)
    }

    /// Keeps the handle of a program ticketd lost contact with and closes it in the
    /// background. One whose exit isn't confirmed stays here to be closed again.
    pub(crate) fn keep_lost_runtime(
        self: &Arc<Self>,
        chat_id: &str,
        handle: Arc<dyn HarnessRuntime>,
    ) {
        self.lost_runtimes()
            .entry(chat_id.to_owned())
            .or_default()
            .push(handle);
        let lifecycle = Arc::clone(self);
        let chat_id = chat_id.to_owned();
        tokio::spawn(async move { lifecycle.close_lost_runtimes(&chat_id).await });
    }

    fn lost_runtimes(&self) -> MutexGuard<'_, HashMap<String, Vec<Arc<dyn HarnessRuntime>>>> {
        self.lost_runtimes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Closes this Chat's lost programs again, and answers why one is still not
    /// confirmed to have exited.
    pub(crate) async fn close_lost_runtimes(&self, chat_id: &str) -> Option<String> {
        let lost = self
            .lost_runtimes()
            .get(chat_id)
            .cloned()
            .unwrap_or_default();
        let mut unconfirmed = None;
        for handle in lost {
            if let Some(reason) = bounded_close(handle.as_ref()).await {
                unconfirmed = Some(reason);
                continue;
            }
            let mut all = self.lost_runtimes();
            if let Some(kept) = all.get_mut(chat_id) {
                kept.retain(|other| !Arc::ptr_eq(other, &handle));
                if kept.is_empty() {
                    all.remove(chat_id);
                }
            }
        }
        unconfirmed
    }

    pub(crate) async fn close_retired_permission_runtime(&self, chat_id: &str) -> Option<String> {
        let previous = self.retired_permission_runtimes().get(chat_id)?.clone();
        self.close_retired_runtime(chat_id, previous).await
    }

    async fn close_retired_runtime(
        &self,
        chat_id: &str,
        previous: RetiredRuntime,
    ) -> Option<String> {
        let _closing = previous.closing.lock().await;
        if !self
            .retired_permission_runtimes()
            .get(chat_id)
            .is_some_and(|current| Arc::ptr_eq(&current.closing, &previous.closing))
        {
            return None;
        }
        let unconfirmed = bounded_close(previous.handle.as_ref()).await;
        if unconfirmed.is_none() {
            let mut retired = self.retired_permission_runtimes();
            if retired
                .get(chat_id)
                .is_some_and(|current| Arc::ptr_eq(&current.closing, &previous.closing))
            {
                retired.remove(chat_id);
                previous.closed.send_replace(());
            }
        }
        unconfirmed
    }
}

/// Inputs for non-destructively forking a harness session through an inclusive turn/message boundary.
#[derive(Debug, Clone)]
pub struct BranchSessionRequest {
    /// The Chat the source session belongs to: the program opened on it is marked there.
    pub source_chat_id: String,
    pub harness: String,
    pub codex_account: Option<ticketd_core::CodexAccount>,
    pub working_directory: std::path::PathBuf,
    pub source_session: NativeSessionId,
    pub up_to: String,
    pub settings: StartSettings,
    pub recorded_settings: Option<String>,
}

/// Workspace state that must still hold when a ticket start reaches the input queue.
pub type StartAdmission = Box<dyn FnOnce(&Workspace) -> Result<(), Error> + Send + Sync>;

struct SendWithChange<'a> {
    chat_id: &'a str,
    command_id: Option<&'a str>,
    text: &'a str,
    mode: SendMode,
    attachments: Vec<ChatAttachmentContent>,
    change: Option<ChatInputChange>,
    note: Option<ChatMessageNote>,
    admission: Option<StartAdmission>,
}

impl ChatHost {
    pub fn admit_caller(
        &self,
        proof: Option<ticketd_core::app_channel::SessionSecret>,
        claims: &ticketd_core::app_channel::CallerClaims,
    ) -> Result<crate::CallerAdmission, crate::CallerError> {
        self.inner
            .lifecycle
            .sessions
            .admit(&self.inner.lifecycle, proof, claims)
    }

    /// Starts the host. Stored state from an earlier process has no runtime behind it,
    /// so accepted history is replayed before reconciling lost contact.
    /// Decides what a session finds as `ticketd`, so that a test never depends on
    /// which programs happen to lie beside the test program.
    #[cfg(test)]
    pub(crate) fn set_find_cli(&self, find_cli: FindCli) {
        let _ = self.inner.find_cli.set(find_cli);
    }

    pub fn new(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
    ) -> Result<Self, HostError> {
        Self::with_context(open_workspace, adapters, None)
    }

    /// As `new`, giving each new harness session the ticketd context from `context`.
    pub fn with_context(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
    ) -> Result<Self, HostError> {
        Self::with_context_and_locator(
            open_workspace,
            adapters,
            context,
            crate::cli::Locator::shared(),
        )
    }

    /// As `with_context`, sharing the supplied [`crate::cli::Locator`] with
    /// [`HarnessMonitor`].
    pub fn with_context_and_locator(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        locator: Arc<crate::cli::Locator>,
    ) -> Result<Self, HostError> {
        Self::with_durable_store_and_locator(
            open_workspace,
            adapters,
            context,
            locator,
            crate::persistence::MAX_PENDING_BYTES,
            #[cfg(any(test, feature = "test-support"))]
            None,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_durable_store(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        max_bytes: usize,
        #[cfg(any(test, feature = "test-support"))] before_cleanup: Option<
            crate::persistence::BeforeCleanup,
        >,
    ) -> Result<Self, HostError> {
        Self::with_durable_store_and_locator(
            open_workspace,
            adapters,
            context,
            crate::cli::Locator::shared(),
            max_bytes,
            #[cfg(any(test, feature = "test-support"))]
            before_cleanup,
        )
    }

    pub(crate) fn with_durable_store_and_locator(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        locator: Arc<crate::cli::Locator>,
        max_bytes: usize,
        #[cfg(any(test, feature = "test-support"))] before_cleanup: Option<
            crate::persistence::BeforeCleanup,
        >,
    ) -> Result<Self, HostError> {
        let mut workspace = open_workspace()?;
        let store = Box::new(crate::persistence::DurableStore::open(
            &workspace,
            max_bytes,
            #[cfg(any(test, feature = "test-support"))]
            before_cleanup,
        )?);
        Self::start(
            open_workspace,
            adapters,
            context,
            locator,
            &mut workspace,
            store,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_observation_store(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        store: Box<dyn crate::persistence::PendingStore>,
    ) -> Result<Self, HostError> {
        let mut workspace = open_workspace()?;
        Self::start(
            open_workspace,
            adapters,
            context,
            crate::cli::Locator::shared(),
            &mut workspace,
            store,
        )
    }

    fn start(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        locator: Arc<crate::cli::Locator>,
        workspace: &mut WorkspaceGuard,
        mut store: Box<dyn crate::persistence::PendingStore>,
    ) -> Result<Self, HostError> {
        let lifecycle = Arc::new(HostLifecycle::default());
        crate::persistence::replay_before_reconciliation(workspace, store.as_mut(), &lifecycle)?;
        if let Err(cause) = workspace.finish_interrupted_worktree_operations() {
            tracing::warn!(
                error_kind = cause.kind().code(),
                "could not reconcile worktrees at startup"
            );
        }
        // Before any command is served.
        lifecycle.load_holds(workspace)?;
        let persistence = crate::persistence::Persistence::new(
            open_workspace.clone(),
            lifecycle.clone(),
            workspace.chat_receipt_reader(),
            store,
        );
        let monitor = Arc::new(HarnessMonitor::new(adapters.clone(), locator));
        let host = Self {
            inner: Arc::new(Inner {
                open_workspace,
                persistence,
                context,
                addressing: std::sync::OnceLock::new(),
                find_cli: std::sync::OnceLock::new(),
                board: Arc::new(Board::new()),
                adapters: adapters
                    .into_iter()
                    .map(|adapter| (adapter.harness().key.as_str(), adapter))
                    .collect(),
                monitor,
                chats: Mutex::new(HashMap::new()),
                journal_rebind: RwLock::new(()),
                handover_turns: Default::default(),
                unattended: Mutex::new(HashMap::new()),
                automation_control: Control::default(),
                closing_agents: Mutex::new(HashMap::new()),
                lifecycle,
            }),
        };
        host.start_handover_loop();
        Ok(host)
    }

    /// Deep device-local monitor owning readiness, usage, coalesced options/skills
    /// caching, cold-paint hydration, and live mid-turn usage ingestion.
    pub fn monitor(&self) -> &Arc<HarnessMonitor> {
        &self.inner.monitor
    }

    /// Asks `source` about each ordinary-or-addressed input before it is sent. Set it
    /// right after starting the host: a Chat already open keeps what it started with,
    /// and a second call changes nothing.
    pub fn set_addressing(&self, source: AddressSource) {
        let lifecycle = Arc::clone(&self.inner.lifecycle);
        let _ = self
            .inner
            .addressing
            .set(Arc::new(move |core, chat, message| {
                let pending = lifecycle.advice_stops().pending(chat);
                if pending
                    && core
                        .is_agent_request_input(chat, message)
                        .map_err(|error| error.to_string())?
                {
                    return Ok(Addressing::Held {
                        reason: "you stopped this request".to_owned(),
                    });
                }
                source(core, chat, message)
            }));
    }

    pub(crate) fn has_addressing(&self) -> bool {
        self.inner.addressing.get().is_some()
    }

    /// Whether a Stop still waits to be saved. Nothing publishes until it is.
    pub fn stops_unsaved(&self) -> bool {
        self.advice_stops().unsaved()
    }

    pub(crate) fn advice_stops(&self) -> MutexGuard<'_, crate::advice::AdviceStops> {
        self.inner.lifecycle.advice_stops()
    }

    /// Live state of every Chat that has a supervisor. A Chat that is absent is idle
    /// with no harness process.
    pub fn live(&self) -> HashMap<String, ChatLive> {
        self.inner.board.snapshot()
    }

    /// Reads an inline Step picture while its Harness session retains it in memory.
    pub fn read_step_picture(&self, chat_id: &str, id: &str, original: bool) -> Option<Vec<u8>> {
        self.inner
            .adapters
            .values()
            .find_map(|adapter| adapter.read_step_picture(chat_id, id, original))
    }

    pub fn list_step_pictures(&self, chat_id: &str) -> Vec<crate::StepPictureAvailability> {
        self.inner
            .adapters
            .values()
            .flat_map(|adapter| adapter.list_step_pictures(chat_id))
            .collect()
    }

    pub fn compare_step_pictures(
        &self,
        chat_id: &str,
        before: &str,
        after: &str,
    ) -> Option<crate::PictureComparison> {
        let before_png = self.read_step_picture(chat_id, before, true)?;
        let after_png = self.read_step_picture(chat_id, after, true)?;
        let comparison = crate::step_pictures::compare_pixels(&before_png, &after_png)?;
        // The original can disappear while full-size pixels are being compared.
        let available = self.list_step_pictures(chat_id);
        let present = |id: &str| {
            available.iter().any(|entry| {
                matches!(entry, crate::StepPictureAvailability::Available(key) if key == id)
            })
        };
        (present(before) && present(after)).then_some(comparison)
    }

    /// Live state of one Chat, without cloning the rest of the board.
    pub fn live_for(&self, chat_id: &str) -> ChatLive {
        self.inner
            .board
            .live()
            .get(chat_id)
            .map_or_else(ChatLive::idle, |(_, live)| live.clone())
    }

    /// Number of Chats with work in progress or a request waiting, without cloning live state.
    pub fn working_count(&self) -> usize {
        self.inner
            .board
            .live()
            .values()
            .filter(|(_, live)| live.activity != Activity::Idle)
            .count()
    }

    /// IDs of Chats with active work or running background tasks, without cloning live state.
    pub fn stopping_chat_ids(&self) -> HashSet<String> {
        self.inner
            .board
            .live()
            .iter()
            .filter(|(_, (_, live))| live.activity != Activity::Idle || live.background_tasks > 0)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// IDs whose harness process is still in use, without cloning live Chat state.
    pub fn running_chat_ids(&self) -> std::collections::HashSet<String> {
        self.inner
            .board
            .live()
            .iter()
            .filter(|(_, (_, live))| live.running)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Moves whenever any Chat's records or live state may have changed. It can move
    /// without a visible difference, so readers compare what they show.
    pub fn changed(&self) -> watch::Receiver<u64> {
        self.inner.board.changed.subscribe()
    }

    /// Moves only when any Chat's `running` flag transitions (`false <-> true` or a
    /// running supervisor stops), letting callers track running Chats without waking
    /// on streaming deltas.
    pub fn running_changed(&self) -> watch::Receiver<u64> {
        self.inner.board.running_changed.subscribe()
    }

    /// Starts listening for changes to one Chat only; see `Board::listen`.
    pub(crate) fn listen(&self, chat_id: &str) -> watch::Receiver<u64> {
        self.inner.board.listen(chat_id)
    }

    pub(crate) fn stop_listening(&self, chat_id: &str) {
        self.inner.board.stop_listening(chat_id);
    }

    /// A snapshot and the updates that follow it. Attaching never starts a harness.
    pub async fn attach(&self, chat_id: &str) -> Result<(ChatView, Subscription), HostError> {
        self.attach_with_history(chat_id, None, false).await
    }

    /// Reconnect from the same first history item, optionally extending the window.
    pub async fn attach_with_history(
        &self,
        chat_id: &str,
        start: Option<i64>,
        load_earlier: bool,
    ) -> Result<(ChatView, Subscription), HostError> {
        self.ask(chat_id, |reply| Command::Attach {
            start,
            load_earlier,
            reply,
        })
        .await
    }

    /// Checks static attachment constraints without opening a harness.
    pub fn check_attachment_input(
        &self,
        harness: &str,
        attachments: &[ChatAttachmentContent],
    ) -> Result<(), HostError> {
        if attachments.is_empty() {
            return Ok(());
        }
        let adapter = self
            .inner
            .adapters
            .get(harness)
            .ok_or_else(|| HostError::HarnessUnavailable(harness.to_owned()))?;
        match adapter.attachment_refusal(attachments) {
            Some(refusal) => Err(refusal.attachment_error().into()),
            None => Ok(()),
        }
    }

    /// The person's message. Saves the input, then dispatches, steers or queues it.
    /// Returns once it is saved; delivery is reported through the Chat's records.
    /// A reply and the takeover of its Automation run are saved together.
    pub async fn send(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
    ) -> Result<ChatMessage, HostError> {
        self.send_with_attachments(chat_id, command_id, text, mode, Vec::new())
            .await
    }

    pub async fn send_with_attachments(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
    ) -> Result<ChatMessage, HostError> {
        self.send_replacing(chat_id, command_id, text, mode, attachments, Vec::new())
            .await?
            .into_message()
            .map_err(HostError::from)
    }

    pub async fn send_replacing(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
        replaces: Vec<String>,
    ) -> Result<ChatInputReceipt, HostError> {
        let edit = (!replaces.is_empty()).then_some(ChatQueueEdit {
            replaces,
            links: Vec::new(),
        });
        self.send_with_edit(chat_id, command_id, text, mode, attachments, edit)
            .await
    }

    pub async fn send_with_edit(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
        edit: Option<ChatQueueEdit>,
    ) -> Result<ChatInputReceipt, HostError> {
        self.send_with_change(SendWithChange {
            chat_id,
            command_id,
            text,
            mode,
            attachments,
            change: edit.map(ChatInputChange::Edit),
            note: None,
            admission: None,
        })
        .await
    }

    /// As [`Self::send_linking`], under an ID the caller chose, so that what it recorded
    /// under that ID beforehand, such as a recipient, belongs to this input.
    pub async fn send_identified(
        &self,
        chat_id: &str,
        command_id: &str,
        text: &str,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
        links: Vec<ChatLink>,
    ) -> Result<ChatMessage, HostError> {
        self.send_with_change(SendWithChange {
            chat_id,
            command_id: Some(command_id),
            text,
            mode,
            attachments,
            change: (!links.is_empty()).then_some(ChatInputChange::Link(links)),
            note: None,
            admission: None,
        })
        .await?
        .into_message()
        .map_err(HostError::from)
    }

    /// Saves a person's links with their input before updating the harness context.
    pub async fn send_linking(
        &self,
        chat_id: &str,
        text: &str,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
        links: Vec<ChatLink>,
    ) -> Result<ChatMessage, HostError> {
        self.send_with_change(SendWithChange {
            chat_id,
            command_id: None,
            text,
            mode,
            attachments,
            change: Some(ChatInputChange::Link(links)),
            note: None,
            admission: None,
        })
        .await?
        .into_message()
        .map_err(HostError::from)
    }

    /// Saves the first message of a branched Chat along with its ticketd note before dispatch.
    pub async fn send_branched(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        attachments: Vec<ChatAttachmentContent>,
        links: Vec<ChatLink>,
        note: Option<ChatMessageNote>,
    ) -> Result<ChatMessage, HostError> {
        let change = (!links.is_empty()).then_some(ChatInputChange::Link(links));
        self.send_with_change(SendWithChange {
            chat_id,
            command_id,
            text,
            mode: SendMode::Auto,
            attachments,
            change,
            note,
            admission: None,
        })
        .await?
        .into_message()
        .map_err(HostError::from)
    }

    /// Sends a first input if its ticket or Today start still holds at admission.
    pub async fn send_start(
        &self,
        chat_id: &str,
        command_id: &str,
        text: &str,
        attachments: Vec<ChatAttachmentContent>,
        admission: StartAdmission,
    ) -> Result<ChatMessage, HostError> {
        self.send_with_change(SendWithChange {
            chat_id,
            command_id: Some(command_id),
            text,
            mode: SendMode::Auto,
            attachments,
            change: None,
            note: None,
            admission: Some(admission),
        })
        .await?
        .into_message()
        .map_err(HostError::from)
    }

    /// Non-destructively forks `source_session` inclusively through `up_to` via the
    /// harness adapter before creating the new Chat row. Never leaves a Chat on failure.
    pub async fn branch_session(
        &self,
        branch: BranchSessionRequest,
    ) -> Result<NativeSessionId, HostError> {
        let BranchSessionRequest {
            source_chat_id,
            harness,
            codex_account,
            working_directory,
            source_session,
            up_to,
            settings,
            recorded_settings,
        } = branch;
        self.serving()?;
        // A branch opens a program on the source's session, which a handover is closing.
        if let Some(held) = self.inner.lifecycle.advice_stops().held(&source_chat_id) {
            return Err(ticketd_core::Error::ChatHandoverPending(held.to_owned()).into());
        }
        let adapter = self
            .inner
            .adapters
            .get(harness.as_str())
            .cloned()
            .ok_or(HostError::HarnessUnavailable(harness))?;
        if !adapter.harness().can_branch {
            return Err(HostError::Harness(Problem {
                kind: ProblemKind::Other,
                message: format!(
                    "{} does not support branching from an earlier message yet.",
                    adapter.harness().name
                ),
                detail: None,
                resets_at: None,
            }));
        }
        let request = OpenRequest {
            secret: None,
            generation: RuntimeGeneration(0),
            chat_id: String::new(),
            codex_account,
            working_directory,
            session: SessionStart::Branch {
                session: source_session.clone(),
                up_to,
            },
            unattended: None,
            settings,
            recorded_settings,
            isolate_memory: false,
            scratchpad: None,
            ticketd_cli: None,
            taken_over: false,
            design_tool: false,
            draft_only: false,
        };
        let open_workspace = self.inner.open_workspace.clone();
        let marks = tokio::task::spawn_blocking(move || {
            Ok::<_, HostError>(open_workspace()?.chat_program_marks(&source_chat_id)?)
        })
        .await
        .map_err(|error| {
            HostError::Harness(Problem {
                kind: ProblemKind::Other,
                message: error.to_string(),
                detail: None,
                resets_at: None,
            })
        })??;
        let mut opened = crate::stdio::OPENING_CHAT_MARKS
            .scope(marks, adapter.open(request))
            .await
            .map_err(HostError::Harness)?;
        let result = timeout(Duration::from_secs(30), async {
            while let Some(event) = opened.events.recv().await {
                if let EventKind::SessionIdentified { native_session } = event.kind {
                    return Ok(native_session);
                }
            }
            Err(HostError::Harness(Problem {
                kind: ProblemKind::Other,
                message: format!(
                    "{} did not report the branched session ID.",
                    adapter.harness().name
                ),
                detail: None,
                resets_at: None,
            }))
        })
        .await
        .unwrap_or_else(|_| {
            Err(HostError::Harness(Problem {
                kind: ProblemKind::Other,
                message: format!(
                    "{} timed out while branching the session.",
                    adapter.harness().name
                ),
                detail: None,
                resets_at: None,
            }))
        });
        let _ = bounded_close(opened.runtime.as_ref()).await;
        let forked = result?;
        if forked == source_session {
            return Err(HostError::Harness(Problem {
                kind: ProblemKind::Other,
                message: format!(
                    "{} returned the original session instead of a branched session.",
                    adapter.harness().name
                ),
                detail: None,
                resets_at: None,
            }));
        }
        Ok(forked)
    }

    async fn send_with_change(
        &self,
        send: SendWithChange<'_>,
    ) -> Result<ChatInputReceipt, HostError> {
        let SendWithChange {
            chat_id,
            command_id,
            text,
            mode,
            attachments,
            change,
            note,
            admission,
        } = send;
        self.serving()?;
        // Warm routes preserve mailbox and takeover admission order.
        if (!self.has_live_route(chat_id) && self.settings(chat_id).is_none())
            || self.journal_needs_rebind()?
        {
            self.route_io(|host| host.refresh_journal_workspace())
                .await?;
        }
        let generation = self.workspace_generation();
        if self.check_agent_cleanup(chat_id).is_err()
            && let Some(command_id) = command_id
        {
            let workspace = self.workspace()?;
            let receipt = workspace.read(|workspace| {
                let replay = if workspace.automation_chat_run_id(chat_id)?.is_some() {
                    ticketd_core::Workspace::replay_automation_chat_reply_with_change
                } else {
                    ticketd_core::Workspace::replay_chat_input_with_change
                };
                replay(
                    workspace,
                    command_id,
                    chat_id,
                    text,
                    &attachments,
                    change.as_ref(),
                )
            })?;
            if let Some(receipt) = receipt {
                return Ok(receipt);
            }
        }
        let payload = ReplyPayload {
            attachments,
            change,
        };
        let (sender, payload) =
            if let Some(sender) = self.cached_ordinary_sender(chat_id, generation)? {
                (sender, payload)
            } else {
                let payload = match self
                    .try_automation_reply(chat_id, command_id, text, mode, generation, payload)
                    .await?
                {
                    ReplyRoute::Saved(receipt) => return Ok(*receipt),
                    ReplyRoute::Ordinary(payload) => payload,
                };
                (
                    self.routed_sender(chat_id, Some(generation), false).await?,
                    payload,
                )
            };
        let ReplyPayload {
            attachments,
            change,
        } = payload;
        let (command_id, text) = (command_id.map(str::to_owned), text.to_owned());
        Self::ask_sender(sender, |reply| Command::Send {
            command_id,
            text,
            mode,
            attachments,
            change,
            note,
            admission,
            reply,
        })
        .await
    }

    /// The person's Stop for one sub-agent, by its native ID: it and what it started stop,
    /// and the main agent and every other sub-agent run on. Refused as
    /// [`HostError::SubAgentGone`] when it does not run now (or runs in the foreground,
    /// where it ends with its turn).
    pub async fn stop_sub_agent(&self, chat_id: &str, native_id: &str) -> Result<(), HostError> {
        let native_id = native_id.to_owned();
        self.ask(chat_id, |reply| Command::StopSubAgent { native_id, reply })
            .await
    }

    /// The person's Stop for one background task, by its native ID: only it stops, and
    /// the turn, the sub-agents and every other task run on. Refused as
    /// [`HostError::BackgroundTaskGone`] when it does not run now,
    /// [`HostError::BackgroundTaskNotStopped`] when the harness cannot or will not stop one
    /// task alone, and [`HostError::BackgroundTaskUnconfirmed`] when it did not answer. The
    /// task's record changes when the harness reports its end, never before.
    pub async fn stop_background_task(
        &self,
        chat_id: &str,
        native_id: &str,
    ) -> Result<(), HostError> {
        let native_id = native_id.to_owned();
        self.ask(chat_id, |reply| Command::StopBackgroundTask {
            native_id,
            reply,
        })
        .await
    }

    /// Sends text to one sub-agent in the current live session.
    pub async fn send_sub_agent(
        &self,
        chat_id: &str,
        native_id: &str,
        text: &str,
    ) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::SendSubAgent {
            native_id: native_id.to_owned(),
            text: text.to_owned(),
            reply,
        })
        .await
    }

    /// Closes the agents an Automation run had working in `chat_ids`, because ticketd
    /// ended the run (the person stopped it, turned its Automation off or deleted
    /// it): each unattended harness is closed, after an open in progress, which also
    /// ends the wait in `run_unattended`, and the turn it ends is recorded as
    /// `StopReason::RunEnded`. An interrupt alone would miss a turn not begun
    /// (#387 M4). A Chat that is no longer unattended, because the person took it
    /// over meanwhile, is left alone. Returns the harnesses whose shutdown could not
    /// be confirmed.
    pub async fn end_run_agents(&self, chat_ids: &[String]) -> Vec<UnconfirmedCleanup> {
        self.end_run_agents_for(chat_ids, None).await
    }

    async fn end_run_agents_for(
        &self,
        chat_ids: &[String],
        generation: Option<u64>,
    ) -> Vec<UnconfirmedCleanup> {
        if chat_ids.is_empty() {
            return Vec::new();
        }
        let mut set = tokio::task::JoinSet::new();
        for (index, chat_id) in chat_ids.iter().enumerate() {
            let host = self.clone();
            let chat_id = chat_id.clone();
            set.spawn(async move {
                let (started, closed) = host
                    .close_agent_for(&chat_id, StopReason::RunEnded, None, generation)
                    .await;
                let unconfirmed = if started
                    && let Some(Closed {
                        unconfirmed: Some(reason),
                        ..
                    }) = closed
                {
                    Some(UnconfirmedCleanup { chat_id, reason })
                } else {
                    None
                };
                (index, unconfirmed)
            });
        }
        let mut results = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok((index, Some(entry))) = res {
                results.push((index, entry));
            }
        }
        results.sort_unstable_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, entry)| entry).collect()
    }

    /// Wakes the ordinary queue without bypassing pause, queue order, or a running turn.
    pub async fn schedule_review_handoff(&self, chat_id: &str) -> Result<(), HostError> {
        self.check_agent_cleanup(chat_id)?;
        self.ask(chat_id, Command::ScheduleReviewHandoff).await
    }

    /// Lets queued input dispatch again after Stop or a problem.
    pub async fn resume_queue(&self, chat_id: &str) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::ResumeQueue(None, reply))
            .await
    }

    pub async fn resume_start_queue(
        &self,
        chat_id: &str,
        admission: StartAdmission,
    ) -> Result<(), HostError> {
        self.ask(chat_id, |reply| {
            Command::ResumeQueue(Some(admission), reply)
        })
        .await
    }

    /// Runs the Chat's usage-limit restart that is due at `now`: dispatches queued
    /// messages if any wait, or sends one short continuation prompt without saving a
    /// user message. The Chat takes the restart itself, so one held by a handoff keeps
    /// it and one with nothing due does nothing.
    pub async fn continue_after_limit(
        &self,
        chat_id: &str,
        now: std::time::SystemTime,
    ) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::ContinueAfterLimit(now, reply))
            .await
    }

    /// Continue an interrupted turn once, if it is still the Chat's current work.
    pub async fn continue_interrupted(
        &self,
        chat_id: &str,
        turn_id: &str,
    ) -> Result<(), HostError> {
        let turn_id = turn_id.to_owned();
        self.ask(chat_id, |reply| Command::ContinueInterrupted {
            turn_id,
            reply,
        })
        .await
    }

    /// Sends one queued input now, alone: it steers the turn in progress or starts one,
    /// and a paused queue stays paused. Refused with `Working` while a turn that cannot
    /// be steered runs. Returns once it is held to send; delivery is reported as usual.
    pub async fn send_queued_now(&self, chat_id: &str, message_id: &str) -> Result<(), HostError> {
        let message_id = message_id.to_owned();
        self.ask(chat_id, |reply| Command::SendQueuedNow {
            message_id,
            reply,
        })
        .await
    }

    /// Reorders the person's visible queue on the same supervisor that dispatches it.
    pub async fn reorder_queued(
        &self,
        chat_id: &str,
        expected_order: Vec<String>,
        order: Vec<String>,
    ) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::ReorderQueued {
            expected_order,
            order,
            reply,
        })
        .await
    }

    /// Reads a queued message and its snapshots, holding it from automatic dispatch.
    /// A delivered preparation is released by confirmation, Resume, Send now, or removal.
    pub async fn prepare_queue_edit(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(String, Vec<ChatAttachmentContent>), HostError> {
        let message_id = message_id.to_owned();
        self.ask(chat_id, |reply| Command::PrepareQueueEdit {
            message_id,
            reply,
        })
        .await
    }

    /// Holds the original message and snapshots after the composer accepts them.
    /// The original is excluded from dispatch and remains until a replacement saves
    /// or the person removes it.
    pub async fn confirm_queue_edit(
        &self,
        chat_id: &str,
        message_id: &str,
        transfer_id: &str,
    ) -> Result<bool, HostError> {
        self.ask(chat_id, |reply| Command::ConfirmQueueEdit {
            message_id: message_id.to_owned(),
            transfer_id: transfer_id.to_owned(),
            reply,
        })
        .await
    }

    /// Ask the person in the caller's Chat. The owning desktop operation waits
    /// for the answer and can withdraw its own question by dropping this future.
    pub async fn ask_connector_approval(
        &self,
        admission: crate::CallerAdmission,
        approval: ticketd_core::connector_calls::ConnectorApproval,
    ) -> Result<crate::ApprovalDecision, HostError> {
        let chat_id = admission.identity().chat_id.clone();
        self.ask(&chat_id, |reply| Command::AskConnectorApproval {
            admission,
            approval: Box::new(approval),
            reply,
        })
        .await
    }

    pub async fn respond(
        &self,
        chat_id: &str,
        interaction_id: &str,
        answer: InteractionAnswer,
    ) -> Result<(), HostError> {
        let interaction_id = interaction_id.to_owned();
        self.ask(chat_id, |reply| Command::Respond {
            interaction_id,
            answer,
            reply,
        })
        .await
    }

    /// Asks the live session to use `value` for `setting` from the next turn. While a
    /// turn runs the change is held and sent when it ends, so every turn runs on one
    /// set of settings. Returns where the change stands; later states are in
    /// `ChatLive::settings`. A value the harness did not offer, or does not allow, is
    /// refused without being sent.
    pub async fn change_setting(
        &self,
        chat_id: &str,
        setting: SettingKey,
        value: &str,
    ) -> Result<SettingChangeState, HostError> {
        // An unattended session runs on its agent's settings and is never widened:
        // the person takes the run over (a reply or Stop) before changing anything.
        if self.is_unattended(chat_id) {
            return Ok(SettingChangeState::Done(SettingOutcome::Refused {
                reason:
                    "An Automation is running this Chat. Reply or stop it to take it over first."
                        .to_owned(),
            }));
        }
        if setting == SettingKey::Permission {
            let id = chat_id.to_owned();
            let generation = self.workspace_generation();
            let open = self.inner.persistence.workspace_opener(generation);
            let (planning, builder) = tokio::task::spawn_blocking(move || {
                let workspace = open()?;
                Ok::<_, Error>((
                    workspace.is_today_planning_chat(&id)?,
                    workspace.is_template_builder_chat(&id)?,
                ))
            })
            .await
            .map_err(|_| HostError::Quitting)??;
            self.check_route_workspace(generation)?;
            let fixed = if planning {
                Some("Planning Chats use fixed permissions.")
            } else if builder {
                Some("A template builder's Chat can change only its draft.")
            } else {
                None
            };
            if let Some(reason) = fixed {
                return Ok(SettingChangeState::Done(SettingOutcome::Refused {
                    reason: reason.to_owned(),
                }));
            }
        }
        let value = value.to_owned();
        self.ask(chat_id, |reply| Command::ChangeSetting {
            setting,
            value,
            reply,
        })
        .await
    }

    /// Opens the Chat's next new session with the person's New Chat picks. Sent before
    /// the first message, so its first turn already uses them.
    pub async fn start_with(
        &self,
        chat_id: &str,
        settings: StartSettings,
    ) -> Result<(), HostError> {
        self.routed_sender(chat_id, None, false)
            .await?
            .send(Command::StartWith(settings))
            .await
            .map_err(|_| HostError::Quitting)
    }

    /// Waits for a viable first session before the caller saves its first input.
    /// A retry can use a session that already started.
    pub async fn prepare_first_send(
        &self,
        chat_id: &str,
        settings: StartSettings,
    ) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::PrepareFirstSend {
            settings,
            reply,
        })
        .await
    }

    /// Sends input again although its first delivery is uncertain, because the person
    /// asked for exactly that. Only that input is dispatched, as a new submission, and
    /// the queue is left paused. Refused while the Chat is working.
    pub async fn resend(&self, chat_id: &str, message_id: &str) -> Result<(), HostError> {
        let message_id = message_id.to_owned();
        self.ask(chat_id, |reply| Command::Resend { message_id, reply })
            .await
    }

    /// Reconciles a storage failure without reopening the harness or releasing the queue.
    pub async fn recover_storage(&self, chat_id: &str) -> Result<(), HostError> {
        self.ask(chat_id, Command::RecoverStorage).await
    }

    /// Starts a replacement process. Never called automatically after a failure.
    pub async fn resume(&self, chat_id: &str, mode: ResumeMode) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::Resume { mode, reply })
            .await
    }

    /// Moves the Chat to the trash and stops its work. Returns why cleanup could not be
    /// confirmed, if it could not.
    pub async fn trash(&self, chat_id: &str) -> Result<Option<String>, HostError> {
        // Trash interrupts this Chat without taking over its Automation or
        // stopping another step of the run. Keep the interrupt ahead of storage.
        self.stop_with_advisers(chat_id, self.ask(chat_id, Command::Stop))
            .await?;
        // No step or Continue of its handover runs while the Chat is trashed.
        let _turn = self.handover_turns().take(chat_id).await;
        let open = self.has_open_handover(chat_id).await;
        let trashed = self.ask(chat_id, Command::Trash).await;
        // Trash cancels a pending handover, so the Chat is not held if it comes back.
        let cancelled = open && !self.has_open_handover(chat_id).await;
        if self.sync_hold(chat_id).await {
            self.tell_supervisor(chat_id).await;
        }
        if cancelled {
            self.inner_lifecycle().handovers.discard_stop(chat_id);
            // The handover may have moved the Chat to its destination and back, so
            // the next request must reach a supervisor of the program it names now.
            self.replace_after_give_back(chat_id).await;
        }
        let unconfirmed = trashed?;
        let chat = chat_id.to_owned();
        let open = self.inner.open_workspace.clone();
        // The turn has ended: what is only in the folder is saved before it goes.
        // A folder that could not be removed here goes with a later sweep.
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut core) = open() {
                crate::scratchpad::keep_work(&mut core, &chat);
                crate::scratchpad::remove(&core, &chat);
            }
        })
        .await;
        Ok(unconfirmed)
    }

    pub(crate) fn inner_lifecycle(&self) -> &HostLifecycle {
        &self.inner.lifecycle
    }

    /// For a task of the host's own, which must not keep it alive.
    pub(crate) fn downgrade(&self) -> WeakChatHost {
        WeakChatHost(Arc::downgrade(&self.inner))
    }

    pub(crate) fn handover_turns(&self) -> &crate::handover::HandoverTurns {
        &self.inner.handover_turns
    }

    pub(crate) fn adapter(&self, harness_id: &str) -> Option<Arc<dyn HarnessAdapter>> {
        self.inner.adapters.get(harness_id).cloned()
    }

    /// Tells the Chat's supervisor, when it has one, that its hold changed.
    pub(crate) async fn tell_supervisor(&self, chat_id: &str) {
        let sender = self.chats().get(chat_id).cloned();
        if let Some(sender) = sender {
            // A supervisor that has gone has nothing scheduled.
            let _ = Self::ask_sender(sender, Command::HandoverChanged).await;
        }
    }

    pub(crate) async fn stop_input(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(), HostError> {
        self.ask(chat_id, |reply| Command::StopInput {
            message_id: message_id.to_owned(),
            reply,
        })
        .await
    }

    /// Lets an existing supervisor publish a saved history change without probing
    /// for work or starting a supervisor for a Chat nobody is viewing.
    pub(crate) async fn notify_history_changed(&self, chat_id: &str) {
        let sender = self.chats().get(chat_id).cloned();
        if let Some(sender) = sender {
            let _ = sender.send(Command::HistoryChanged).await;
        }
    }

    /// Publishes Chat changes written directly through the core (title, links, folder,
    /// archive, restore) to attached views.
    pub async fn notify_changed(&self, chat_id: &str) -> Result<(), HostError> {
        if self.sync_hold(chat_id).await {
            self.tell_supervisor(chat_id).await;
        }
        self.routed_sender(chat_id, None, false)
            .await?
            .send(Command::Changed)
            .await
            .map_err(|_| HostError::Quitting)?;
        // What the person just did may be the last thing a handoff waited for.
        if self.advice_stops().held(chat_id).is_some() {
            self.inner.lifecycle.handovers.look_at(chat_id);
        }
        Ok(())
    }

    /// After the Chat's links were changed through the core: a live session is given the
    /// new context with its next new turn, and a resumed one when it differs from what it
    /// was given. Views are told as for `notify_changed`.
    pub async fn links_changed(&self, chat_id: &str) -> Result<(), HostError> {
        self.routed_sender(chat_id, None, false)
            .await?
            .send(Command::LinksChanged)
            .await
            .map_err(|_| HostError::Quitting)
    }

    /// Chat was switched off: refuses every request that would reach or start a
    /// supervisor, on every clone of this host, then stops every running Chat.
    pub async fn turn_off(&self) -> Vec<UnconfirmedCleanup> {
        let lifecycle = &self.inner.lifecycle;
        lifecycle.sessions.suspend(&lifecycle.off);
        self.stop_all(StopReason::TurnedOff).await
    }

    /// Chat was switched on again. A pending permission restart still requires
    /// confirmed exit of the previous harness before it can open a replacement.
    pub fn turn_on(&self) {
        self.inner.lifecycle.off.store(false, Ordering::SeqCst);
    }

    /// Stops every running Chat with bounded cleanup and keeps the host usable.
    pub async fn stop_all(&self, why: StopReason) -> Vec<UnconfirmedCleanup> {
        let turning_off = why == StopReason::TurnedOff;
        let (chats, closing, taking_over) = {
            // Detachment and takeover admission also take this lock. A worker
            // is either still routed here or has a receipt in this snapshot.
            let mut chats = self.chats();
            let closing = self.closing_agents().clone();
            let taking_over = self.inner.automation_control.snapshot();
            let active = if turning_off {
                // Keep actors with pending recovery through a concurrent turn_on.
                chats.clone()
            } else {
                std::mem::take(&mut *chats)
            };
            (active, closing, taking_over)
        };
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        let mut waiting = Vec::new();
        for (chat_id, commands) in chats {
            // The cleanup continues if the caller stops waiting after detaching the route.
            waiting.push(tokio::spawn(async move {
                let (reply, done) = oneshot::channel();
                let cleanup = async move {
                    commands.send(Command::Shutdown(why, reply)).await.ok()?;
                    done.await.unwrap_or_else(|_| {
                        Some("the Chat closed before reporting cleanup".to_owned())
                    })
                };
                let reason = timeout_at(deadline, cleanup).await.unwrap_or_else(|_| {
                    Some("the Chat did not confirm cleanup in time".to_owned())
                });
                reason.map(|reason| UnconfirmedCleanup { chat_id, reason })
            }));
        }
        let mut unconfirmed = Vec::new();
        for cleanup in waiting {
            if let Ok(Some(warning)) = cleanup.await {
                unconfirmed.push(warning);
            }
        }
        for (chat_id, mut done) in closing {
            let reported = match timeout_at(deadline, done.wait_for(Option::is_some)).await {
                Ok(Ok(closed)) => closed
                    .as_ref()
                    .and_then(|closed| closed.unconfirmed.clone()),
                Ok(Err(_)) | Err(_) => {
                    unconfirmed.push(UnconfirmedCleanup {
                        chat_id,
                        reason: "the Automation cleanup did not report completion".to_owned(),
                    });
                    continue;
                }
            };
            if let Some(reason) = reported {
                if self.inner.lifecycle.has_runtime_cleanup(&chat_id) {
                    if !unconfirmed.iter().any(|warning| warning.chat_id == chat_id) {
                        unconfirmed.push(UnconfirmedCleanup { chat_id, reason });
                    }
                } else {
                    let mut closing = self.closing_agents();
                    if closing
                        .get(&chat_id)
                        .is_some_and(|receipt| receipt.same_channel(&done))
                    {
                        closing.remove(&chat_id);
                    }
                }
            }
        }
        for (chat_id, takeovers) in taking_over {
            for mut done in takeovers {
                if timeout_at(
                    deadline,
                    done.wait_for(|stage| *stage != TakeoverStage::Pending),
                )
                .await
                .is_err()
                    && !unconfirmed.iter().any(|warning| warning.chat_id == chat_id)
                {
                    unconfirmed.push(UnconfirmedCleanup {
                        chat_id: chat_id.clone(),
                        reason: "the Automation takeover did not report completion in time"
                            .to_owned(),
                    });
                }
            }
        }
        if turning_off {
            self.chats().retain(|_, commands| !commands.is_closed());
        }
        unconfirmed
    }

    /// Refuses new work, then stops every running Chat. Close storage after this returns.
    pub async fn quit(&self) -> Vec<UnconfirmedCleanup> {
        let lifecycle = &self.inner.lifecycle;
        lifecycle.sessions.suspend(&lifecycle.quitting);
        let unconfirmed = self.stop_all(StopReason::Quit).await;
        let _ = timeout(CLOSE_TIMEOUT, self.inner.persistence.pause_drain()).await;
        unconfirmed
    }

    /// Accept new work again when an installer handoff fails to close the app.
    pub fn cancel_quit(&self) {
        self.inner.persistence.resume_drain();
        self.inner.lifecycle.quitting.store(false, Ordering::SeqCst);
        self.check_open_handovers();
    }

    /// Before the workspace is replaced by a backup: refuses every request that would
    /// reach or start a supervisor, on every clone of this host, then stops every
    /// running Chat. Nothing runs until `finish_restore`.
    pub async fn begin_restore(&self) -> Result<Vec<UnconfirmedCleanup>, UnconfirmedCleanup> {
        let lifecycle = &self.inner.lifecycle;
        lifecycle.sessions.suspend(&lifecycle.restoring);
        let mut warnings = self.stop_all(StopReason::Restore).await;
        // Cleanup may save to the original file. Fence it once restore is
        // ready to hand off to the Workspace's exclusive replacement.
        self.inner
            .lifecycle
            .workspace_generation
            .fetch_add(1, Ordering::SeqCst);
        self.unattended().clear();
        let confirmed = self.inner.lifecycle.confirm_restore_cleanup().await?;
        let mut closing = self.closing_agents();
        for chat_id in &confirmed {
            closing.remove(chat_id);
        }
        warnings.retain(|warning| !confirmed.contains(&warning.chat_id));
        Ok(warnings)
    }

    /// The restore is over, whether or not it replaced anything; requests are served again.
    pub fn finish_restore(&self) {
        // A restored backup has no handover; a refused restore keeps the old ones.
        let loaded = self
            .workspace()
            .and_then(|mut core| Ok(self.inner.lifecycle.load_holds(&mut core)?));
        if loaded.is_err() {
            tracing::warn!("could not load pending handoffs after a restore");
        }
        self.inner
            .lifecycle
            .restoring
            .store(false, Ordering::SeqCst);
        self.check_open_handovers();
    }

    /// Whether Chats are served: `Err` says why not (quitting, restoring, turned off).
    pub fn serving(&self) -> Result<(), HostError> {
        self.inner.lifecycle.serving()
    }

    pub(crate) async fn ask<T>(
        &self,
        chat_id: &str,
        command: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, HostError> {
        Self::ask_sender(self.routed_sender(chat_id, None, false).await?, command).await
    }

    pub(crate) async fn ask_sender<T>(
        sender: CommandSender,
        command: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, HostError> {
        let (reply, answer) = oneshot::channel();
        sender
            .send(command(reply))
            .await
            .map_err(|_| HostError::Quitting)?;
        answer.await.map_err(|_| HostError::Quitting)?
    }

    /// The Chat's supervisor, started on first use.
    // ponytail: supervisors and idle runtimes live until quit or trash; add an idle
    // timeout when the number of open harness processes becomes a cost.
    #[cfg(test)]
    fn sender(&self, chat_id: &str) -> Result<CommandSender, HostError> {
        self.sender_for(chat_id, None, false)
    }

    async fn routed_sender(
        &self,
        chat_id: &str,
        generation: Option<u64>,
        takeover: bool,
    ) -> Result<CommandSender, HostError> {
        let current = generation.unwrap_or_else(|| self.workspace_generation());
        if self.has_live_route(chat_id)
            && !self.journal_needs_rebind()?
            && let Some(sender) = self.cached_sender_for(chat_id, current, takeover)?
        {
            return Ok(sender);
        }
        let chat_id = chat_id.to_owned();
        self.route_io(move |host| host.sender_for(&chat_id, generation, takeover))
            .await
    }

    pub(crate) async fn route_io<T: Send + 'static>(
        &self,
        operation: impl FnOnce(Self) -> Result<T, HostError> + Send + 'static,
    ) -> Result<T, HostError> {
        let host = self.clone();
        tokio::task::spawn_blocking(move || operation(host))
            .await
            .map_err(|error| HostError::StorageFailed(error.to_string()))?
    }

    /// Checked with the route lock, so a restore cannot finish before this route
    /// is either installed or refused.
    pub(crate) fn workspace_generation(&self) -> u64 {
        self.inner.lifecycle.workspace_generation()
    }

    pub(crate) fn check_route_workspace(&self, generation: u64) -> Result<(), HostError> {
        self.serving()?;
        if self.inner.lifecycle.workspace_generation() != generation {
            return Err(HostError::Restoring);
        }
        Ok(())
    }

    fn journal_needs_rebind(&self) -> Result<bool, HostError> {
        let checking = match self.inner.journal_rebind.try_read() {
            Ok(checking) => checking,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(HostError::Restoring),
        };
        let needs_rebind = self.inner.persistence.needs_rebind();
        drop(checking);
        Ok(needs_rebind?)
    }

    /// External replacement can leave this host alive at the same path. Before routing
    /// to the replacement, detach supervisors and recover its own generation.
    pub(crate) fn refresh_journal_workspace(&self) -> Result<(), HostError> {
        if !self.journal_needs_rebind()? {
            return Ok(());
        }
        let _rebind = self
            .inner
            .journal_rebind
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if !self.inner.persistence.needs_rebind()? {
            return Ok(());
        }
        let mut workspace = self.workspace()?;
        {
            let mut chats = self.chats();
            self.serving()?;
            self.inner
                .lifecycle
                .workspace_generation
                .fetch_add(1, Ordering::SeqCst);
            chats.clear();
            // An old unattended waiter still holds a sender for its supervisor.
            // Wake it to observe the replaced ownership and release that sender.
            let retired = std::mem::take(&mut *self.unattended());
            for chat_id in retired.into_keys() {
                self.inner.board.notify(&chat_id);
            }
            self.inner.automation_control.clear();
            self.closing_agents().clear();
        }
        self.inner.persistence.resume_on_workspace(&mut workspace)?;
        self.inner.lifecycle.load_holds(&mut workspace)?;
        Ok(())
    }

    fn cached_ordinary_sender(
        &self,
        chat_id: &str,
        generation: u64,
    ) -> Result<Option<CommandSender>, HostError> {
        let chats = self.chats();
        self.check_route_workspace(generation)?;
        let Some(sender) = chats
            .get(chat_id)
            .filter(|sender| sender.is_ordinary_at(generation) && !sender.is_closed())
        else {
            return Ok(None);
        };
        self.check_agent_cleanup(chat_id)?;
        Ok(Some(sender.clone()))
    }

    fn has_live_route(&self, chat_id: &str) -> bool {
        self.chats()
            .get(chat_id)
            .is_some_and(|sender| !sender.is_closed())
    }

    fn cached_sender_for(
        &self,
        chat_id: &str,
        generation: u64,
        takeover: bool,
    ) -> Result<Option<CommandSender>, HostError> {
        let chats = self.chats();
        self.check_route_workspace(generation)?;
        if !takeover {
            self.check_agent_cleanup(chat_id)?;
        }
        Ok(chats
            .get(chat_id)
            .filter(|sender| !sender.is_closed())
            .cloned())
    }

    fn sender_for(
        &self,
        chat_id: &str,
        generation: Option<u64>,
        takeover: bool,
    ) -> Result<CommandSender, HostError> {
        self.serving()?;
        self.refresh_journal_workspace()?;
        let workspace_generation = generation.unwrap_or_else(|| self.workspace_generation());
        if let Some(sender) = self.cached_sender_for(chat_id, workspace_generation, takeover)? {
            return Ok(sender);
        }
        let open = self
            .inner
            .persistence
            .workspace_opener(workspace_generation);
        let opened = open();
        self.check_route_workspace(workspace_generation)?;
        let opened = opened?;
        let (chat, ordinary_workspace) = opened.read(|workspace| {
            // Automation ownership is set when its Chat is created and can only
            // be cleared. A replacement Workspace invalidates this route.
            let ordinary = workspace.automation_chat_run_id(chat_id)?.is_none();
            Ok((
                workspace.chat(chat_id)?,
                ordinary.then_some(workspace_generation),
            ))
        })?;
        drop(opened);
        let adapter = self.inner.adapters.get(chat.harness.as_str()).cloned();
        let mut chats = self.chats();
        // Checked again under the lock `stop_all` uses, so a request racing shutdown
        // cannot add a supervisor after the running ones were stopped.
        self.check_route_workspace(workspace_generation)?;
        if !takeover {
            self.check_agent_cleanup(chat_id)?;
        }
        let unattended = if takeover {
            None
        } else {
            self.settings(chat_id)
        };
        let commands = chats
            .entry(chat_id.to_owned())
            .and_modify(|commands| {
                if commands.is_closed() {
                    *commands = self
                        .spawn(&chat, adapter.clone(), unattended.clone())
                        .with_ordinary_workspace(ordinary_workspace);
                }
            })
            .or_insert_with(|| {
                self.spawn(&chat, adapter, unattended)
                    .with_ordinary_workspace(ordinary_workspace)
            });
        Ok(commands.clone())
    }

    /// The supervisor for an Automation run's agent that is about to work in the
    /// Chat, started with the agent's settings, or `None` when the Chat is no
    /// longer registered as unattended: the run was taken over or stopped first.
    /// The registration is read under the lock `close` takes a supervisor out
    /// with. So whoever ends the Chat's unattended running either did it before,
    /// and no agent starts, or does it after and finds this supervisor to stop.
    /// An agent's first message never starts an ordinary harness.
    pub(crate) fn unattended_sender(
        &self,
        chat_id: &str,
        unattended: &Arc<UnattendedChat>,
    ) -> Result<Option<CommandSender>, HostError> {
        self.serving()?;
        self.refresh_journal_workspace()?;
        let generation = unattended.workspace_generation;
        self.check_route_workspace(generation)?;
        let opened = self.inner.persistence.workspace_opener(generation)();
        self.check_route_workspace(generation)?;
        let workspace = opened?;
        if !workspace.unattended_chat_owned_by_run(chat_id, &unattended.settings.run_id)? {
            return Ok(None);
        }
        let chat = workspace.chat(chat_id)?;
        let adapter = self.inner.adapters.get(chat.harness.as_str()).cloned();
        let descriptor = adapter
            .as_ref()
            .map(|adapter| adapter.harness())
            .or_else(|| ticketd_core::harnesses::descriptor(&chat.harness));
        if let Some(descriptor) = descriptor
            && let ticketd_core::harnesses::UnattendedSupport::Unsupported { reason } =
                descriptor.unattended
        {
            return Err(Error::InvalidAutomationAgent(format!(
                "{} does not support Automations. {reason}",
                descriptor.name
            ))
            .into());
        }
        let mut chats = self.chats();
        self.check_route_workspace(generation)?;
        if !self.owns_unattended(chat_id, unattended) {
            return Ok(None);
        }
        if let Some(commands) = chats.get(chat_id).filter(|c| !c.is_closed()) {
            return Ok(Some(commands.clone()));
        }
        let commands = self.spawn(&chat, adapter, Some(unattended.clone()));
        chats.insert(chat_id.to_owned(), commands.clone());
        Ok(Some(commands))
    }

    fn spawn(
        &self,
        chat: &ticketd_core::Chat,
        adapter: Option<Arc<dyn HarnessAdapter>>,
        unattended: Option<Arc<UnattendedChat>>,
    ) -> CommandSender {
        self.spawn_on(chat, adapter, unattended, Route::new())
    }

    fn spawn_on(
        &self,
        chat: &ticketd_core::Chat,
        adapter: Option<Arc<dyn HarnessAdapter>>,
        unattended: Option<Arc<UnattendedChat>>,
        route: Route,
    ) -> CommandSender {
        self.start_handover_loop();
        Supervisor::spawn(
            chat,
            self.inner.persistence.clone(),
            adapter,
            Sources {
                context: self.inner.context.clone(),
                addressing: self.inner.addressing.get().cloned(),
                find_cli: self
                    .inner
                    .find_cli
                    .get()
                    .copied()
                    .unwrap_or(crate::cli::executable),
            },
            self.inner.board.clone(),
            self.inner.monitor.clone(),
            unattended,
            self.inner.lifecycle.clone(),
            route,
        )
    }

    /// Gives the Chat a fresh supervisor for the program its saved binding names now:
    /// the same Chat, none of the last program's state. No command is lost or run twice.
    /// The caller has changed the binding and seen that the old one has no program.
    pub(crate) async fn replace_supervisor(
        &self,
        chat_id: &str,
    ) -> Result<CommandSender, HostError> {
        let generation = self.workspace_generation();
        let id = chat_id.to_owned();
        let chat = self
            .route_io(move |host| Ok(host.workspace()?.chat(&id)?))
            .await?;
        let mut route = Route::new();
        route.sender = route.sender.with_ordinary_workspace(Some(generation));
        // Everyone who asks from here on waits in the new mailbox.
        let old = {
            let mut chats = self.chats();
            self.check_route_workspace(generation)?;
            if let Some(old) = chats.get(chat_id) {
                route.sender.count_stops_with(old);
            }
            chats.insert(chat_id.to_owned(), route.sender.clone())
        };
        if let Some(old) = old {
            let retired = timeout(SHUTDOWN_TIMEOUT, old.retire_into(&route.sender))
                .await
                .ok()
                .flatten();
            let Some(retired) = retired else {
                // The old one may still run its program, so it stays the way to it.
                // Once it has gone, dropping the mailbox lets the next request start over.
                if !old.is_closed() {
                    let mut chats = self.chats();
                    if chats
                        .get(chat_id)
                        .is_some_and(|held| held.same_route(&route.sender))
                    {
                        chats.insert(chat_id.to_owned(), old.clone());
                        old.take_back(route.mailbox);
                    }
                }
                return Err(Error::Chat("The Chat did not finish in time.".to_owned()).into());
            };
            route.mailbox.inherit(retired.commands);
            route.accepted_stop_epoch = retired.accepted_stop_epoch;
        }
        let adapter = self.inner.adapters.get(chat.harness.as_str()).cloned();
        let fresh = self.spawn_on(&chat, adapter, None, route);
        self.inner.lifecycle.handovers.stale().remove(chat_id);
        Ok(fresh)
    }

    /// The registration for a run that can still work in this Chat.
    pub(crate) fn settings(&self, chat_id: &str) -> Option<Arc<UnattendedChat>> {
        self.unattended()
            .get(chat_id)
            .filter(|unattended| {
                unattended.workspace_generation == self.workspace_generation()
                    && !*unattended.turned_off.borrow()
            })
            .cloned()
    }

    fn unattended(&self) -> MutexGuard<'_, HashMap<String, Arc<UnattendedChat>>> {
        self.inner
            .unattended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn register_unattended(
        &self,
        chat_id: &str,
        unattended: Arc<UnattendedChat>,
    ) -> Result<bool, HostError> {
        let generation = unattended.workspace_generation;
        let opened = self.inner.persistence.workspace_opener(generation)();
        // Checkout can wait for storage. Registration and cleanup must still
        // check their ownership against the same set of routes.
        let _chats = self.chats();
        if self.inner.lifecycle.stopping_for_workspace() {
            self.serving()?;
        }
        if self.workspace_generation() != generation {
            return Err(HostError::Restoring);
        }
        if !opened?.unattended_chat_owned_by_run(chat_id, &unattended.settings.run_id)? {
            return Ok(false);
        }
        let mut registered = self.unattended();
        let std::collections::hash_map::Entry::Vacant(entry) = registered.entry(chat_id.to_owned())
        else {
            return Ok(false);
        };
        entry.insert(unattended);
        Ok(true)
    }

    /// Whether an Automation run's agent can still work in this Chat.
    pub(crate) fn is_unattended(&self, chat_id: &str) -> bool {
        self.settings(chat_id).is_some()
    }

    pub(crate) fn owns_unattended(&self, chat_id: &str, owner: &Arc<UnattendedChat>) -> bool {
        self.settings(chat_id)
            .is_some_and(|current| Arc::ptr_eq(&current, owner))
    }

    pub(crate) fn save_confirmations(&self) -> watch::Receiver<crate::persistence::Confirmation> {
        self.inner.persistence.confirmations()
    }

    pub(crate) async fn end_owned_unattended(
        &self,
        chat_id: &str,
        owner: &Arc<UnattendedChat>,
        why: StopReason,
    ) -> OwnedClose {
        let (started, closed) = self
            .close_agent_for(chat_id, why, Some(owner), Some(owner.workspace_generation))
            .await;
        OwnedClose { started, closed }
    }

    async fn close_agent_for(
        &self,
        chat_id: &str,
        why: StopReason,
        owner: Option<&Arc<UnattendedChat>>,
        generation: Option<u64>,
    ) -> (bool, Option<Closed>) {
        let (started, done) = self.start_agent_close(chat_id, why, owner, generation);
        let Some(mut done) = done else {
            return (started, None);
        };
        let result = done
            .wait_for(|closed| closed.as_ref().is_some_and(|closed| closed.settled))
            .await;
        (started, result.ok().and_then(|closed| closed.clone()))
    }

    fn start_agent_close(
        &self,
        chat_id: &str,
        why: StopReason,
        owner: Option<&Arc<UnattendedChat>>,
        generation: Option<u64>,
    ) -> (bool, Option<watch::Receiver<Option<Closed>>>) {
        let mut chats = self.chats();
        if generation.is_some_and(|generation| self.workspace_generation() != generation) {
            return (false, None);
        }
        let mut closing = self.closing_agents();
        if let Some(done) = closing.get(chat_id) {
            (false, Some(done.clone()))
        } else {
            let unattended = {
                let mut registered = self.unattended();
                if let Some(owner) = owner
                    && !registered
                        .get(chat_id)
                        .is_some_and(|current| Arc::ptr_eq(current, owner))
                {
                    return (false, None);
                }
                let Some(unattended) = registered.remove(chat_id) else {
                    return (false, None);
                };
                unattended
            };
            // Chat Off already shut down this run's supervisor. The entry now
            // may hold a person-driven supervisor or pending storage recovery.
            if *unattended.turned_off.borrow() || self.inner.lifecycle.stopping_for_workspace() {
                let (_, done) = watch::channel(Some(Closed {
                    unconfirmed: None,
                    settled: true,
                }));
                return (true, Some(done));
            }
            self.inner.lifecycle.sessions.revoke_chat(chat_id);
            let commands = chats.remove(chat_id);
            // This live Stop's takeover transaction sets its first Prompt aside.
            let prompt_settled_by_takeover = owner.is_some() && why == StopReason::TakenOver;
            let (finished, done) = watch::channel(None);
            closing.insert(chat_id.to_owned(), done.clone());
            let host = self.clone();
            let chat_id = chat_id.to_owned();
            let generation = self.workspace_generation();
            tokio::spawn(async move {
                let shutdown = match &commands {
                    Some(commands) => Self::close_unattended(commands, why).await,
                    None => None,
                };
                let closed = Closed {
                    unconfirmed: shutdown.clone().flatten(),
                    settled: false,
                };
                finished.send_replace(Some(closed.clone()));
                if !prompt_settled_by_takeover
                    && let Some(message_id) = unattended.first_message.get()
                {
                    let saved = match unattended.shutdown_position().await {
                        Ok(Some(position)) => host
                            .wait_for_unattended_save(position, generation)
                            .await
                            .is_ok(),
                        Err(_) => false,
                        Ok(None) => true,
                    };
                    if saved {
                        host.set_aside_first_prompt(&chat_id, message_id, why, generation)
                            .await;
                    }
                }
                // A RunEnded supervisor leaves its receiver open only when
                // Retry storage still needs its observed ending.
                if why == StopReason::RunEnded
                    && shutdown.is_some()
                    && let Some(commands) = commands.filter(|commands| !commands.is_closed())
                {
                    let mut chats = host.chats();
                    if host.workspace_generation() == generation
                        && !host.inner.lifecycle.stopping_for_workspace()
                    {
                        chats.entry(chat_id.clone()).or_insert(commands);
                    }
                }
                host.inner.board.notify(&chat_id);
                let mut closing = host.closing_agents();
                let confirmed = closed.unconfirmed.is_none();
                finished.send_replace(Some(Closed {
                    settled: true,
                    ..closed
                }));
                // A later takeover also has to see an unconfirmed close.
                if confirmed
                    && closing
                        .get(&chat_id)
                        .is_some_and(|current| current.same_channel(&finished.subscribe()))
                {
                    closing.remove(&chat_id);
                }
            });
            (true, Some(done))
        }
    }

    async fn set_aside_first_prompt(
        &self,
        chat_id: &str,
        message_id: &str,
        why: StopReason,
        generation: u64,
    ) {
        let open = self.inner.persistence.workspace_opener(generation);
        let (chat_id, message_id) = (chat_id.to_owned(), message_id.to_owned());
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut workspace) = open() {
                let _ = set_aside_first_message(&mut workspace, &chat_id, &message_id, why);
            }
        })
        .await;
    }

    fn closing_agents(&self) -> MutexGuard<'_, HashMap<String, watch::Receiver<Option<Closed>>>> {
        self.inner
            .closing_agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn check_agent_cleanup(&self, chat_id: &str) -> Result<(), HostError> {
        if self.inner.automation_control.pending(chat_id)
            || self.closing_agents().get(chat_id).is_some_and(|closed| {
                closed
                    .borrow()
                    .as_ref()
                    .is_none_or(|closed| !closed.settled)
            })
        {
            return Err(HostError::Working);
        }
        if self.inner.lifecycle.has_pending_open_cleanup(chat_id) {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        Ok(())
    }

    pub(crate) fn workspace(&self) -> Result<WorkspaceGuard, HostError> {
        Ok((self.inner.open_workspace)()?)
    }

    fn chats(&self) -> MutexGuard<'_, HashMap<String, CommandSender>> {
        self.inner
            .chats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The name a failed turn's problem kind is stored under.
pub fn problem_key(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::NotInstalled => "not_installed",
        ProblemKind::IncompatibleVersion => "incompatible_version",
        ProblemKind::LoginRequired => "login_required",
        ProblemKind::QuotaExhausted => "quota_exhausted",
        ProblemKind::NativeHistoryUnavailable => "native_history_unavailable",
        ProblemKind::SessionInUse => "session_in_use",
        ProblemKind::PermissionUnavailable => "permission_unavailable",
        ProblemKind::TurnLimitReached => "turn_limit_reached",
        ProblemKind::ToolDenied => "tool_denied",
        ProblemKind::Other => "other",
    }
}

/// The problem kind stored under `key`; an unknown name reads as `Other`.
pub fn problem_kind(key: &str) -> ProblemKind {
    [
        ProblemKind::NotInstalled,
        ProblemKind::IncompatibleVersion,
        ProblemKind::LoginRequired,
        ProblemKind::QuotaExhausted,
        ProblemKind::NativeHistoryUnavailable,
        ProblemKind::SessionInUse,
        ProblemKind::PermissionUnavailable,
        ProblemKind::TurnLimitReached,
        ProblemKind::ToolDenied,
    ]
    .into_iter()
    .find(|kind| problem_key(*kind) == key)
    .unwrap_or(ProblemKind::Other)
}

#[cfg(test)]
impl ChatHost {
    /// Runs `hook` on the write worker just before the Chat next writes a message note.
    pub(crate) async fn before_next_note_write(
        &self,
        chat_id: &str,
        hook: Box<dyn FnOnce() + Send + Sync>,
    ) {
        let route = self.sender(chat_id).expect("the Chat has a supervisor");
        route
            .send(Command::BeforeNextNoteWrite(hook))
            .await
            .expect("the supervisor runs");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unattended;
    use ticketd_core::{
        AutomationAgentSettings, AutomationDefinition, AutomationRunStatus, RunAction, Step,
        StepAction, StepOutcome, Trigger, Workspace, WorkspaceSession,
    };

    fn board() -> Board {
        Board {
            live: Mutex::new(HashMap::new()),
            changed: watch::channel(0).0,
            running_changed: watch::channel(0).0,
            signals: Mutex::new(HashMap::new()),
        }
    }

    #[tokio::test]
    async fn restore_refuses_a_harness_whose_close_during_a_claimed_write_is_unconfirmed() {
        use crate::testing::{FakeAdapter, Written};
        use crate::{CloseOutcome, InterruptOutcome};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let fake = FakeAdapter::codex();
        let host = ChatHost::new(
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.send(&chat.id, Some("first"), "Open a Harness", SendMode::Auto)
            .await
            .unwrap();
        timeout(Duration::from_secs(3), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let ownership_checks = host
            .inner
            .automation_control
            .ownership_checks
            .load(Ordering::Relaxed);
        assert_eq!(
            ownership_checks, 1,
            "the first Send checks persisted ownership"
        );
        let (entered, claimed) = oneshot::channel();
        let (release, stalled) = std::sync::mpsc::channel();
        let stalled = Mutex::new(stalled);
        let route = host.sender(&chat.id).unwrap();
        route
            .send(Command::StallNextClaimedWrite(Box::new(move || {
                entered.send(()).unwrap();
                stalled
                    .into_inner()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(12))
                    .unwrap();
            })))
            .await
            .unwrap();
        let sending = tokio::spawn({
            let host = host.clone();
            let chat_id = chat.id.clone();
            async move {
                host.send_replacing(
                    &chat_id,
                    Some("second"),
                    "Preserve this receipt",
                    SendMode::Auto,
                    Vec::new(),
                    Vec::new(),
                )
                .await
            }
        });
        timeout(Duration::from_secs(3), claimed)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            host.inner
                .automation_control
                .ownership_checks
                .load(Ordering::Relaxed),
            ownership_checks,
            "a live route with verified ordinary ownership needs no second checkout"
        );
        fake.script_interrupt(InterruptOutcome::Unconfirmed);
        let reason = "The old Harness did not confirm exit.";
        fake.set_close_outcome(CloseOutcome::Unconfirmed {
            reason: reason.into(),
        });
        let refusal = timeout(Duration::from_secs(8), host.begin_restore())
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(refusal.chat_id, chat.id);
        assert_eq!(refusal.reason, reason);
        assert!(
            fake.written()
                .iter()
                .any(|entry| matches!(entry, Written::Close(_)))
        );
        assert!(!sending.is_finished());
        release.send(()).unwrap();
        let receipt = timeout(Duration::from_secs(3), sending)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(
            workspace
                .replay_chat_input_replacing("second", &chat.id, "Preserve this receipt", &[], &[])
                .unwrap(),
            Some(receipt)
        );
        host.finish_restore();
    }

    #[tokio::test]
    async fn a_route_read_started_in_an_earlier_workspace_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let lifecycle = Arc::new(std::sync::OnceLock::<Arc<HostLifecycle>>::new());
        let host = ChatHost::new(
            Arc::new({
                let lifecycle = lifecycle.clone();
                move || {
                    let workspace = WorkspaceSession::for_file(&path)?.workspace()?;
                    if let Some(lifecycle) = lifecycle.get() {
                        lifecycle
                            .workspace_generation
                            .fetch_add(1, Ordering::SeqCst);
                    }
                    Ok(workspace)
                }
            }),
            Vec::new(),
        )
        .unwrap();
        assert!(lifecycle.set(host.inner.lifecycle.clone()).is_ok());

        assert!(matches!(host.sender(&chat.id), Err(HostError::Restoring)));
        let owner = agent(&host, "run");
        assert!(matches!(
            host.unattended_sender(&chat.id, &owner),
            Err(HostError::Restoring)
        ));
        assert!(host.chats().is_empty());
    }

    #[test]
    fn a_stale_opener_is_refused_after_the_replacement_binding_matches() {
        use crate::persistence::{PendingObservation, PendingStore};

        struct RebindingStore(Arc<std::sync::OnceLock<Arc<HostLifecycle>>>);

        impl PendingStore for RebindingStore {
            fn accept(
                &mut self,
                _generation: u64,
                _batch: &ticketd_core::ChatObservationBatch,
            ) -> Result<u64, Error> {
                unreachable!()
            }

            fn first(&self) -> Result<Option<PendingObservation>, Error> {
                Ok(None)
            }

            fn committed(&mut self, _entry: &PendingObservation) -> Result<(), Error> {
                unreachable!()
            }

            fn matches_workspace(&self, _workspace: &Workspace) -> Result<bool, Error> {
                // The binding the opener inspects became visible after replacement
                // advanced the host's generation, while verification was in progress.
                self.0
                    .get()
                    .unwrap()
                    .workspace_generation
                    .store(1, Ordering::SeqCst);
                Ok(true)
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let lifecycle = Arc::new(std::sync::OnceLock::new());
        let host = ChatHost::with_observation_store(
            crate::test_hooks::warm_opener(&path),
            Vec::new(),
            None,
            Box::new(RebindingStore(lifecycle.clone())),
        )
        .unwrap();
        assert!(lifecycle.set(host.inner.lifecycle.clone()).is_ok());

        let stale = host.inner.persistence.workspace_opener(0);
        assert!(matches!(stale(), Err(Error::ChatJournal(_))));
        let current = host.inner.persistence.workspace_opener(1);
        assert!(current().is_ok());
    }

    /// An Automation run's agent waits on its own Chat: what other Chats do wakes the
    /// host-wide watch (the Chats list) and not this wait.
    #[test]
    fn a_wait_on_one_chat_wakes_for_that_chat_only() {
        let board = board();
        let waiting = board.listen("agent");

        board.report("other", 1, Some(ChatLive::idle()));
        assert!(!waiting.has_changed().unwrap_or(true));

        board.report("agent", 1, Some(ChatLive::idle()));
        assert!(waiting.has_changed().unwrap_or(false));
    }

    /// A supervisor still stopping after a quit timed out can report after its
    /// replacement started; that late report leaves the replacement's state alone.
    #[test]
    fn a_late_report_from_an_older_supervisor_keeps_the_replacements_state() {
        let board = board();
        board.report("chat", 1, Some(ChatLive::idle()));
        board.report("chat", 2, Some(ChatLive::idle()));
        board.report("chat", 1, Some(ChatLive::idle()));
        board.report("chat", 1, None);
        assert_eq!(board.live().get("chat").map(|(owner, _)| *owner), Some(2));

        board.report("chat", 2, None);
        assert!(board.live().is_empty());
    }

    #[test]
    fn a_chat_nobody_waits_on_keeps_no_signal() {
        let board = board();
        board.report("agent", 1, None);
        assert!(board.signals().is_empty());

        drop(board.listen("agent"));
        board.stop_listening("agent");
        assert!(board.signals().is_empty());
    }

    fn running_automation(steps: usize) -> (tempfile::TempDir, ChatHost, String, String) {
        running_automation_with(steps, Vec::new())
    }

    fn running_automation_with(
        steps: usize,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
    ) -> (tempfile::TempDir, ChatHost, String, String) {
        running_automation_with_checkout(steps, adapters, || {})
    }

    fn running_automation_with_checkout(
        steps: usize,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        before_checkout: impl Fn() + Send + Sync + 'static,
    ) -> (tempfile::TempDir, ChatHost, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let agent = workspace
            .create_automation_agent(AutomationAgentSettings::default())
            .unwrap();
        let automation = workspace
            .create_automation(AutomationDefinition {
                name: "Triage".into(),
                trigger: Some(Trigger::TagAdded {
                    tag: "triage".into(),
                }),
                conditions: Vec::new(),
                steps: (0..steps)
                    .map(|index| Step {
                        id: format!("agent-{index}"),
                        action: StepAction::RunAgent {
                            agent_id: Some(agent.id.clone()),
                            execution_folder: Some(dir.path().to_string_lossy().into_owned()),
                            on_failure: None,
                        },
                    })
                    .collect(),
            })
            .unwrap();
        workspace
            .set_automation_enabled(&automation.id, true)
            .unwrap();
        let ticket = workspace.create_ticket("To triage").unwrap();
        workspace.add_tag(&ticket.reference, "triage").unwrap();
        workspace.queue_automation_runs().unwrap();
        let run = workspace.start_automation_runs(1).unwrap().remove(0);
        let RunAction::RunAgent(start) = workspace.advance_automation_run(&run.id, None).unwrap()
        else {
            panic!("the run did not start its agent");
        };
        drop(workspace);

        let host = ChatHost::new(
            Arc::new(move || {
                before_checkout();
                WorkspaceSession::for_file(&path)?.workspace()
            }),
            adapters,
        )
        .unwrap();
        (dir, host, run.id, start.chat_id)
    }

    fn agent(host: &ChatHost, run_id: &str) -> Arc<UnattendedChat> {
        let generation = host.workspace_generation();
        UnattendedChat::new(
            Unattended {
                agent: Some("fixture-agent".into()),
                run_id: run_id.to_owned(),
                model: None,
                tools: AutomationAgentSettings::default().tools,
                turn_limit: 2,
                for_step: false,
            },
            host.prompt_fence(run_id, generation),
            generation,
        )
    }

    fn register_agent(host: &ChatHost, run_id: &str, chat_id: &str) {
        assert!(
            host.register_unattended(chat_id, agent(host, run_id))
                .unwrap()
        );
    }

    #[tokio::test]
    async fn an_automation_reply_stops_waiting_for_a_locked_workspace() {
        let (dir, host, run_id, chat_id) = running_automation(1);
        register_agent(&host, &run_id, &chat_id);
        let lock = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();

        let failure = tokio::time::timeout(
            CLOSE_TIMEOUT + Duration::from_secs(1),
            host.send(
                &chat_id,
                Some("retry-takeover"),
                "Take control",
                SendMode::Queue,
            ),
        )
        .await
        .expect("the reply has its own lock deadline")
        .unwrap_err();
        assert!(
            matches!(&failure, HostError::Core(error) if error.kind() == FailureKind::WorkspaceLocked),
            "expected the Workspace lock failure, got {failure:?}"
        );
        assert!(host.taking_over().is_empty());

        lock.execute_batch("COMMIT").unwrap();
        let saved = host
            .send(
                &chat_id,
                Some("retry-takeover"),
                "Take control",
                SendMode::Queue,
            )
            .await
            .unwrap();
        assert_eq!(saved.text, "Take control");
        assert!(
            host.workspace()
                .unwrap()
                .automation_chat_run_id(&chat_id)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_stalled_takeover_checkout_releases_the_gate_before_the_worker_returns() {
        let checkout_gate = Arc::new(Mutex::new(None));
        let (_dir, host, run_id, chat_id) = running_automation_with_checkout(1, Vec::new(), {
            let gate = checkout_gate.clone();
            move || {
                let pending: Option<(oneshot::Sender<()>, std::sync::mpsc::Receiver<()>)> =
                    gate.lock().unwrap().take();
                if let Some((entered, release)) = pending {
                    let _ = entered.send(());
                    let _ = release.recv();
                }
            }
        });
        register_agent(&host, &run_id, &chat_id);
        let (entered, waiting) = oneshot::channel();
        let (release, held) = std::sync::mpsc::channel();
        *checkout_gate.lock().unwrap() = Some((entered, held));

        let reply = tokio::spawn({
            let host = host.clone();
            let chat_id = chat_id.clone();
            async move {
                host.send(&chat_id, Some("stalled"), "Canceled reply", SendMode::Queue)
                    .await
            }
        });
        waiting.await.unwrap();
        assert!(matches!(
            timeout(CLOSE_TIMEOUT + Duration::from_secs(1), reply)
                .await
                .expect("a stalled checkout cannot hold open Send")
                .unwrap(),
            Err(HostError::Working)
        ));
        assert!(host.taking_over().is_empty());
        let saved = host
            .send(&chat_id, Some("retry"), "Take control", SendMode::Queue)
            .await
            .unwrap();
        assert_eq!(saved.text, "Take control");
        release.send(()).unwrap();
        let queue = host.workspace().unwrap().chat_queue(&chat_id).unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].id, saved.id);
    }

    #[tokio::test]
    async fn canceling_a_reply_waiting_for_the_prompt_fence_releases_its_takeover() {
        let (_dir, host, run_id, chat_id) = running_automation(1);
        register_agent(&host, &run_id, &chat_id);
        let prompt = host
            .prompt_fence(&run_id, host.workspace_generation())
            .lock_owned()
            .await;
        let caller = {
            let host = host.clone();
            let chat_id = chat_id.clone();
            tokio::spawn(async move {
                host.send(
                    &chat_id,
                    Some("canceled-takeover"),
                    "Stop waiting",
                    SendMode::Queue,
                )
                .await
            })
        };
        tokio::time::timeout(CLOSE_TIMEOUT, async {
            while !host.inner.automation_control.pending(&chat_id) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the reply reserved the takeover gate");
        caller.abort();
        assert!(caller.await.unwrap_err().is_cancelled());
        tokio::time::timeout(CLOSE_TIMEOUT, async {
            while host.inner.automation_control.pending(&chat_id) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("canceling before the write releases the takeover gate");
        drop(prompt);
        assert_eq!(
            host.workspace()
                .unwrap()
                .automation_chat_run_id(&chat_id)
                .unwrap()
                .as_deref(),
            Some(run_id.as_str())
        );
        assert!(
            host.workspace()
                .unwrap()
                .chat_queue(&chat_id)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_replacement_workspace_can_register_its_own_agent_for_the_same_chat() {
        let (dir, host, run_id, chat_id) = running_automation(1);
        let path = dir.path().join("workspace.sqlite3");
        let backup = dir.path().join("before.sqlite3");
        host.workspace().unwrap().backup(&backup).unwrap();
        let old = agent(&host, &run_id);
        assert!(host.register_unattended(&chat_id, old.clone()).unwrap());
        let _prompt = old.prompt_fence.lock().await;
        let _takeover = host
            .begin_take_over(&chat_id, &run_id, old.workspace_generation)
            .unwrap();

        WorkspaceSession::for_file(&path)
            .unwrap()
            .exclusive(|path| Workspace::restore(path, &backup))
            .unwrap();
        host.refresh_journal_workspace().unwrap();
        assert!(!host.is_unattended(&chat_id));

        let current = agent(&host, &run_id);
        assert!(!Arc::ptr_eq(&old.prompt_fence, &current.prompt_fence));
        assert!(host.register_unattended(&chat_id, current.clone()).unwrap());
        assert!(
            !host
                .register_unattended(&chat_id, agent(&host, &run_id))
                .unwrap()
        );
        assert!(matches!(
            host.unattended_sender(&chat_id, &old),
            Err(HostError::Restoring)
        ));
        let close = host
            .end_owned_unattended(&chat_id, &old, StopReason::RunEnded)
            .await;
        assert!(!close.started && close.closed.is_none());
        assert!(
            host.unattended_sender(&chat_id, &current)
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn quit_does_not_wait_for_a_replacement_workspaces_checkout() {
        let checkout = Arc::new(Mutex::new(None));
        let (dir, host, _, _) = running_automation_with_checkout(1, Vec::new(), {
            let checkout = checkout.clone();
            move || {
                let delayed: Option<(oneshot::Sender<()>, std::sync::mpsc::Receiver<()>)> =
                    checkout.lock().unwrap().take();
                if let Some((entered, released)) = delayed {
                    let _ = entered.send(());
                    let _ = released.recv();
                }
            }
        });
        let path = dir.path().join("workspace.sqlite3");
        let backup = dir.path().join("before.sqlite3");
        host.workspace().unwrap().backup(&backup).unwrap();
        WorkspaceSession::for_file(&path)
            .unwrap()
            .exclusive(|path| Workspace::restore(path, &backup))
            .unwrap();
        let (entered, checking_out) = oneshot::channel();
        let (release, released) = std::sync::mpsc::channel();
        *checkout.lock().unwrap() = Some((entered, released));
        let reopening = host.clone();
        let recovery = tokio::task::spawn_blocking(move || reopening.refresh_journal_workspace());
        timeout(CLOSE_TIMEOUT, checking_out).await.unwrap().unwrap();

        let quitting = tokio::spawn(async move { host.quit().await });
        let stopped = timeout(Duration::from_secs(1), quitting).await;
        release.send(()).unwrap();
        assert!(
            stopped
                .expect("Quit did not wait for recovery")
                .unwrap()
                .is_empty()
        );
        assert!(matches!(recovery.await.unwrap(), Err(HostError::Quitting)));
    }

    #[tokio::test]
    async fn replacing_a_workspace_wakes_its_silent_unattended_agent_to_close() {
        use crate::testing::{FakeAdapter, Written};
        use crate::{EventKind, InterruptOutcome, NativeTurnId, TurnEnd};

        async fn park_waiter(mut waiting: std::pin::Pin<&mut impl Future>) {
            std::future::poll_fn(|cx| {
                assert!(waiting.as_mut().poll(cx).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
        }

        let fake = FakeAdapter::claude();
        let (dir, host, run_id, chat_id) = running_automation_with(1, vec![Arc::new(fake.clone())]);
        let path = dir.path().join("workspace.sqlite3");
        let backup = dir.path().join("before.sqlite3");
        host.workspace().unwrap().backup(&backup).unwrap();
        let settings = agent(&host, &run_id).settings.clone();
        let mut old = std::pin::pin!(host.run_unattended(
            &chat_id,
            "Original Prompt",
            settings,
            Duration::from_secs(600),
        ));
        timeout(Duration::from_secs(10), async {
            tokio::select! {
                () = fake.wait_for_submissions(1) => {}
                ended = old.as_mut() => panic!("the original agent ended before submitting: {ended:?}"),
            }
        })
        .await
        .unwrap();
        assert!(
            fake.emit(EventKind::TurnStarted {
                turn: NativeTurnId::new("old"),
                origin: None,
            })
            .await
        );
        timeout(Duration::from_secs(10), async {
            while !host.live().get(&chat_id).is_some_and(|live| {
                !live.saving
                    && host
                        .workspace()
                        .unwrap()
                        .chat(&chat_id)
                        .unwrap()
                        .active_turn
                        .is_some()
            }) {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        park_waiter(old.as_mut()).await;
        let original = fake.opens()[0].generation;
        let mut closed = fake.runtime_dropped();
        fake.script_interrupt(InterruptOutcome::Unconfirmed);
        WorkspaceSession::for_file(&path)
            .unwrap()
            .exclusive(|path| Workspace::restore(path, &backup))
            .unwrap();

        host.refresh_journal_workspace().unwrap();
        let limit = Duration::from_secs(10);
        assert_eq!(
            timeout(limit, old).await.unwrap().unwrap(),
            TurnEnd::TakenOver
        );
        timeout(limit, closed.changed()).await.unwrap().unwrap();
        assert!(fake.written().contains(&Written::Close(original)));
        assert!(
            host.workspace()
                .unwrap()
                .chat(&chat_id)
                .unwrap()
                .active_turn
                .is_none()
        );

        let current = agent(&host, &run_id);
        assert!(host.register_unattended(&chat_id, current.clone()).unwrap());
        assert!(
            host.unattended_sender(&chat_id, &current)
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stop_pauses_an_automation_chat_registered_without_a_route() {
        let (_dir, host, run_id, chat) = running_automation(1);
        register_agent(&host, &run_id, &chat);
        let mut core = host.workspace().unwrap();
        let first = core.save_chat_input(None, &chat, "First").unwrap();
        core.save_automation_chat_prompt(&chat, &run_id, "Agent Prompt")
            .unwrap();
        let second = core.save_chat_input(None, &chat, "Second").unwrap();
        assert!(!core.chat(&chat).unwrap().queue_paused);
        assert!(!host.chats().contains_key(&chat));

        host.stop(&chat).await.unwrap();

        assert!(core.chat(&chat).unwrap().queue_paused);
        assert_eq!(core.chat_queue(&chat).unwrap(), [first, second]);
        assert_eq!(
            core.automation_run(&run_id).unwrap().status,
            AutomationRunStatus::TakenOver
        );
        assert!(!host.is_unattended(&chat));
        assert!(!host.chats().contains_key(&chat));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn turning_off_during_a_prompt_checkout_reports_unconfirmed_and_fences_the_prompt() {
        let (dir, original, run_id, chat) = running_automation(1);
        let path = dir.path().join("workspace.sqlite3");
        let opener_path = path.clone();
        let prompt = original
            .workspace()
            .unwrap()
            .save_automation_chat_prompt(&chat, &run_id, "Agent Prompt")
            .unwrap();
        drop(original);

        let (entered, checkout) = oneshot::channel();
        let (release, held) = std::sync::mpsc::channel();
        let stall = Arc::new(Mutex::new(None));
        let opener = stall.clone();
        let host = ChatHost::new(
            Arc::new(move || {
                let stall = opener.lock().unwrap().take();
                if let Some((entered, held)) = stall {
                    let _ = oneshot::Sender::send(entered, ());
                    let _ = std::sync::mpsc::Receiver::recv_timeout(
                        &held,
                        CLOSE_TIMEOUT + Duration::from_secs(4),
                    );
                }
                WorkspaceSession::for_file(&opener_path)?.workspace()
            }),
            Vec::new(),
        )
        .unwrap();
        let registered = agent(&host, &run_id);
        registered.first_message.set(prompt.id.clone()).unwrap();
        assert!(host.register_unattended(&chat, registered).unwrap());
        host.sender(&chat).unwrap();
        *stall.lock().unwrap() = Some((entered, held));

        let turning_off = tokio::spawn({
            let host = host.clone();
            async move { host.turn_off().await }
        });
        timeout(Duration::from_secs(2), checkout)
            .await
            .unwrap()
            .unwrap();
        let warnings = timeout(CLOSE_TIMEOUT + Duration::from_secs(2), turning_off)
            .await
            .unwrap()
            .unwrap();
        assert!(warnings.iter().any(|warning| {
            warning.chat_id == chat
                && warning
                    .reason
                    .contains("Automation Prompt was not confirmed set aside")
        }));

        host.turn_on();
        let mut workspace = Workspace::open(&path).unwrap();
        assert_eq!(
            workspace.chat_queue(&chat).unwrap().as_slice(),
            std::slice::from_ref(&prompt)
        );
        assert!(matches!(workspace.try_record_chat_queue_submission(
            &chat, &prompt.id, "ordinary-attempt", ticketd_core::ChatSubmissionIntent::NewTurn,
        ), Err(Error::Chat(detail)) if detail.contains("owning Automation run")));
        release.send(()).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_a_takeover_keeps_already_closed_siblings_behind_the_gate() {
        for reply in [false, true] {
            takeover_keeps_closed_siblings_behind_the_gate(reply).await;
        }
    }

    async fn takeover_keeps_closed_siblings_behind_the_gate(reply: bool) {
        let (_dir, host, run_id, first) = running_automation(2);
        register_agent(&host, &run_id, &first);
        let RunAction::RunAgent(next) = host
            .workspace()
            .unwrap()
            .advance_automation_run(&run_id, Some(StepOutcome::Completed))
            .unwrap()
        else {
            panic!("the run did not start its second agent");
        };
        register_agent(&host, &run_id, &next.chat_id);
        let (first_route, mut first_mailbox) = CommandSender::channel(1);
        let (second_route, mut second_mailbox) = CommandSender::channel(1);
        host.chats().insert(first.clone(), first_route);
        host.chats().insert(next.chat_id.clone(), second_route);

        let takeover = tokio::spawn({
            let host = host.clone();
            let chat = next.chat_id.clone();
            async move {
                if reply {
                    host.send(&chat, None, "Take over", SendMode::Queue)
                        .await
                        .map(drop)
                } else {
                    host.stop(&chat).await
                }
            }
        });
        // Stop closes the live target immediately. A reply saves the takeover
        // before closing agents in step order.
        if !reply {
            std::mem::swap(&mut first_mailbox, &mut second_mailbox);
        }
        let Some(Command::Shutdown(StopReason::TakenOver, first_reply)) =
            tokio::time::timeout(Duration::from_secs(1), first_mailbox.recv())
                .await
                .unwrap()
        else {
            panic!("the first agent was not asked to close");
        };
        takeover.abort();
        assert!(takeover.await.unwrap_err().is_cancelled());
        first_reply.send(None).unwrap();

        let Some(Command::Shutdown(StopReason::TakenOver, second_reply)) =
            tokio::time::timeout(Duration::from_secs(1), second_mailbox.recv())
                .await
                .unwrap()
        else {
            panic!("the sibling agent was not asked to close");
        };
        assert!(matches!(
            host.resume_queue(&first).await,
            Err(HostError::Working)
        ));
        assert!(matches!(
            host.sender(&next.chat_id),
            Err(HostError::Working)
        ));
        let mut gate = host.taking_over()[&next.chat_id][0].clone();
        second_reply.send(None).unwrap();
        tokio::time::timeout(
            Duration::from_secs(1),
            gate.wait_for(|stage| *stage == TakeoverStage::Finished),
        )
        .await
        .unwrap()
        .unwrap();
        host.resume_queue(&first).await.unwrap();
        assert!(!host.is_unattended(&next.chat_id));
    }

    #[tokio::test]
    async fn releasing_one_takeover_does_not_release_an_overlapping_gate() {
        let (_dir, host, run_id, first) = running_automation(2);
        let mut workspace = host.workspace().unwrap();
        let RunAction::RunAgent(next) = workspace
            .advance_automation_run(&run_id, Some(StepOutcome::Completed))
            .unwrap()
        else {
            panic!("the run did not start its second agent");
        };
        let generation = host.workspace_generation();
        let first_gate = host.begin_take_over(&first, &run_id, generation).unwrap();
        let second_gate = host
            .begin_take_over(&next.chat_id, &run_id, generation)
            .unwrap();
        {
            let _chats = host.chats();
            second_gate.cover_steps(&workspace.automation_run(&run_id).unwrap());
        }

        drop(first_gate);
        assert!(matches!(host.sender(&first), Err(HostError::Working)));
        drop(second_gate);
        assert!(host.sender(&first).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_saved_takeover_reply_waits_for_mailbox_space_before_admitting_later_sends() {
        let (_dir, host, _run, chat) = running_automation(1);
        // An ordinary supervisor already has the route, before the run registers.
        let (sender, mut mailbox) = CommandSender::channel(1);
        assert!(sender.send(Command::Changed).await.is_ok());
        host.chats().insert(chat.clone(), sender);
        let sending = tokio::spawn({
            let host = host.clone();
            let chat = chat.clone();
            async move {
                host.send(&chat, Some("reply"), "Take over", SendMode::Auto)
                    .await
            }
        });
        // The paused clock moves when the takeover and its detached task are both waiting.
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(matches!(host.sender(&chat), Err(HostError::Working)));
        let queue = host.workspace().unwrap().chat_queue(&chat).unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].text, "Take over");

        assert!(matches!(mailbox.recv().await, Some(Command::Changed)));
        let scheduled = tokio::time::timeout(Duration::from_secs(1), mailbox.recv())
            .await
            .unwrap();
        let Some(Command::ScheduleSaved { message_id, reply }) = scheduled else {
            panic!("the saved reply was not scheduled");
        };
        assert_eq!(message_id, queue[0].id);
        assert!(host.sender(&chat).is_ok());
        assert!(!sending.is_finished());
        // Shutdown can cancel the scheduling acknowledgement after the input was saved.
        drop(reply);
        assert_eq!(sending.await.unwrap().unwrap(), queue[0]);
    }

    #[tokio::test(start_paused = true)]
    async fn joining_an_unconfirmed_unattended_close_preserves_the_cleanup_error() {
        let (_dir, host, run_id, chat_id) = running_automation(1);
        let owner = agent(&host, &run_id);
        assert!(host.register_unattended(&chat_id, owner.clone()).unwrap());
        let (route, mut mailbox) = CommandSender::channel(1);
        host.chats().insert(chat_id.clone(), route);

        // Hold `prompt_fence` so the first Stop acquires the takeover gate while `owner`
        // is still registered, letting the second Stop capture the same `owner` and
        // enter `stop_behind_takeover` to start the shared close first.
        let prompt = owner.prompt_fence.clone().lock_owned().await;

        let first = tokio::spawn({
            let host = host.clone();
            let chat_id = chat_id.clone();
            async move { host.stop(&chat_id).await }
        });
        tokio::time::sleep(Duration::from_millis(1)).await;

        let second = tokio::spawn({
            let host = host.clone();
            let chat_id = chat_id.clone();
            async move { host.stop(&chat_id).await }
        });
        let Some(Command::Shutdown(StopReason::TakenOver, first_reply)) =
            tokio::time::timeout(Duration::from_secs(1), mailbox.recv())
                .await
                .unwrap()
        else {
            panic!("the second Stop did not ask the unattended supervisor to close");
        };

        // Release `prompt_fence` so the first Stop wakes, joins the still-pending close,
        // and both callers observe the unconfirmed exit once shutdown replies.
        drop(prompt);
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(host.closing_agents().contains_key(&chat_id));

        first_reply
            .send(Some("the harness did not confirm exit".to_owned()))
            .unwrap();

        assert!(matches!(
            first.await.unwrap(),
            Err(HostError::PermissionRestartCleanupUnconfirmed)
        ));
        assert!(matches!(
            second.await.unwrap(),
            Err(HostError::PermissionRestartCleanupUnconfirmed)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn stop_live_automation_run_after_takeover_wait_rejects_a_replaced_workspace() {
        let (_dir, host, run_id, chat_id) = running_automation(1);
        register_agent(&host, &run_id, &chat_id);
        let generation = host.workspace_generation();
        let gate = host.begin_take_over(&chat_id, &run_id, generation).unwrap();

        let stopping = tokio::spawn({
            let host = host.clone();
            let run_id = run_id.clone();
            async move { host.stop_live_automation_run(&run_id).await }
        });
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(!stopping.is_finished());

        host.inner
            .lifecycle
            .workspace_generation
            .fetch_add(1, Ordering::SeqCst);
        drop(gate);

        assert!(matches!(stopping.await.unwrap(), Err(HostError::Restoring)));
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_a_live_run_does_not_wait_forever_for_another_takeover() {
        let (_dir, host, run_id, chat_id) = running_automation(1);
        register_agent(&host, &run_id, &chat_id);
        let generation = host.workspace_generation();
        let gate = host.begin_take_over(&chat_id, &run_id, generation).unwrap();

        assert!(matches!(
            timeout(
                CLOSE_TIMEOUT + Duration::from_secs(1),
                host.stop_live_automation_run(&run_id),
            )
            .await
            .expect("Stop has its own deadline while the takeover is still in progress"),
            Err(HostError::Working)
        ));
        assert!(host.taking_over().contains_key(&chat_id));
        drop(gate);
        assert!(host.taking_over().is_empty());
    }

    #[tokio::test]
    async fn a_route_fetched_before_a_replacement_reaches_the_new_supervisor() {
        use crate::testing::FakeAdapter;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let host = ChatHost::new(
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(FakeAdapter::codex())],
        )
        .unwrap();
        let old = host.sender(&chat.id).unwrap();

        host.replace_supervisor(&chat.id).await.unwrap();

        ChatHost::ask_sender(old, Command::HandoverChanged)
            .await
            .unwrap();
    }
}
