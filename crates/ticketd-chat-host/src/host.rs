//! The host-facing Chat interface: one supervisor per Chat behind a small set of
//! commands and a subscription. A later step maps it onto Tauri commands and events.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ticketd_core::{
    AutomationRun, ChatAttachmentContent, ChatInputChange, ChatInputReceipt, ChatLink, ChatMessage,
    ChatQueueEdit, ChatSnapshot, Error, FailureKind, ManagedWorktreeUse, PreparedChatInput,
    WorkspaceGuard,
};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, broadcast, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep, timeout};

use crate::StopReason;
use crate::supervisor::{Command, Reply, Supervisor, bounded_close};
use crate::unattended::{UnattendedChat, set_aside_first_message};
use crate::usage_cache::{HarnessUsageUpdate, UsageCache};
use crate::{
    ContextUsage, HarnessAdapter, HarnessCommand, HarnessOptions, HarnessRuntime, HarnessSettings,
    HarnessUsage, Inspection, InteractionAnswer, InteractionKind, Problem, ProblemKind, SettingKey,
    SettingOutcome, StartSettings, SteeringBehavior, Subscription,
};

/// Provisional bounds, to be measured in #267.
pub const TEXT_UPDATE_INTERVAL: Duration = Duration::from_millis(100);
pub const TEXT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(1);
/// How long Stop waits for the turn to end before reporting it unconfirmed.
pub const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound for each cleanup step (interrupt, final event, exit) when a runtime is stopped.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const TAKEOVER_RETRY: Duration = Duration::from_millis(125);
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

/// The ticketd context for a Chat (see `context::for_chat`), read when a harness
/// session starts. `Ok(None)` sends nothing; an error is told to the person and the
/// session starts without context. It may block, so it runs off the async threads.
pub type ContextSource = Arc<dyn Fn(&str) -> Result<Option<String>, String> + Send + Sync>;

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
            | Error::ChatNotFound(_)
            | Error::ChatTrashed(_)
            | Error::ChatSubmissionUnresolved(_)
            | Error::RequestConflict(_)
            | Error::UploadLimit { .. }
            | Error::NotFound(_)
            | Error::DocumentNotFound(_)
            | Error::ProjectNotFound(_)
            | Error::ProjectArchived(_)
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    /// Start a turn when idle; steer the active turn when the harness supports
    /// steering; otherwise queue.
    Auto,
    /// Save to the visible queue without steering.
    Queue,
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

/// What every Chat's supervisor last reported, for readers that have no view attached:
/// the Chats list, the counts, and the checks before Quit or turning Chat off.
pub(crate) struct Board {
    /// Each entry with the supervisor that reported it (see `report`).
    live: Mutex<HashMap<String, (u64, ChatLive)>>,
    changed: watch::Sender<u64>,
    /// One signal per Chat that something is waiting on (an Automation run's agent), so
    /// the wait wakes for its own Chat and not for every Chat's every step.
    signals: Mutex<HashMap<String, watch::Sender<u64>>>,
}

impl Board {
    pub(crate) fn new() -> Self {
        Self {
            live: Mutex::new(HashMap::new()),
            changed: watch::channel(0).0,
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
        {
            let mut board = self.live();
            let current = board.get(chat_id).map(|(owner, _)| *owner);
            match live {
                Some(live) if current.is_none_or(|owner| owner <= supervisor) => {
                    board.insert(chat_id.to_owned(), (supervisor, live));
                }
                None if current == Some(supervisor) => {
                    board.remove(chat_id);
                }
                _ => return,
            }
        }
        self.changed
            .send_modify(|count| *count = count.wrapping_add(1));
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

/// In-flight Prompt write fences by Workspace generation and Automation run ID.
type PromptFences = HashMap<(u64, String), Weak<AsyncMutex<()>>>;

struct Inner {
    open_workspace: WorkspaceOpener,
    persistence: Arc<crate::persistence::Persistence>,
    context: Option<ContextSource>,
    board: Arc<Board>,
    adapters: HashMap<&'static str, Arc<dyn HarnessAdapter>>,
    usage_cache: Arc<UsageCache>,
    chats: Mutex<HashMap<String, mpsc::Sender<Command>>>,
    /// The settings of each Chat that is running unattended, read when its
    /// supervisor starts.
    unattended: Mutex<HashMap<String, Arc<UnattendedChat>>>,
    prompt_fences: Mutex<PromptFences>,
    taking_over: Mutex<HashMap<String, Vec<watch::Receiver<bool>>>>,
    closing_agents: Mutex<HashMap<String, watch::Receiver<Option<Closed>>>>,
    lifecycle: Arc<HostLifecycle>,
}

struct TakeOver {
    host: ChatHost,
    chat_id: String,
    siblings: Vec<String>,
    finished: watch::Sender<bool>,
}

impl TakeOver {
    /// The caller holds the route lock from commit through installing these gates.
    fn cover_steps(&mut self, run: &AutomationRun) {
        let mut taking_over = self.host.taking_over();
        for chat_id in run.steps.iter().filter_map(|step| step.chat_id.as_ref()) {
            if *chat_id != self.chat_id && !self.siblings.contains(chat_id) {
                taking_over
                    .entry(chat_id.clone())
                    .or_default()
                    .push(self.finished.subscribe());
                self.siblings.push(chat_id.clone());
            }
        }
    }
}

impl Drop for TakeOver {
    fn drop(&mut self) {
        let mut taking_over = self.host.taking_over();
        let done = self.finished.subscribe();
        for chat_id in std::iter::once(&self.chat_id).chain(&self.siblings) {
            if let Some(gates) = taking_over.get_mut(chat_id) {
                gates.retain(|gate| !gate.same_channel(&done));
                if gates.is_empty() {
                    taking_over.remove(chat_id);
                }
            }
        }
        self.finished.send_replace(true);
    }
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
}

impl HostLifecycle {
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

    async fn confirm_restore_cleanup(&self) -> Result<Vec<String>, UnconfirmedCleanup> {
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
        for chat_id in &retired {
            if let Some(reason) = self.close_retired_permission_runtime(chat_id).await {
                return Err(UnconfirmedCleanup {
                    chat_id: chat_id.clone(),
                    reason,
                });
            }
        }
        Ok(retired)
    }

    fn stopping_for_workspace(&self) -> bool {
        self.restoring.load(Ordering::SeqCst) || self.quitting.load(Ordering::SeqCst)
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

impl ChatHost {
    /// Starts the host. Stored state from an earlier process has no runtime behind it,
    /// so accepted history is replayed before reconciling lost contact.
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
        Self::with_durable_store(
            open_workspace,
            adapters,
            context,
            crate::persistence::MAX_PENDING_BYTES,
            None,
        )
    }

    pub(crate) fn with_durable_store(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        max_bytes: usize,
        before_cleanup: Option<crate::persistence::BeforeCleanup>,
    ) -> Result<Self, HostError> {
        let mut workspace = open_workspace()?;
        let store = Box::new(crate::persistence::DurableStore::open(
            &workspace,
            max_bytes,
            before_cleanup,
        )?);
        Self::start(open_workspace, adapters, context, &mut workspace, store)
    }

    pub(crate) fn with_observation_store(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        store: Box<dyn crate::persistence::PendingStore>,
    ) -> Result<Self, HostError> {
        let mut workspace = open_workspace()?;
        Self::start(open_workspace, adapters, context, &mut workspace, store)
    }

    fn start(
        open_workspace: WorkspaceOpener,
        adapters: Vec<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        workspace: &mut WorkspaceGuard,
        mut store: Box<dyn crate::persistence::PendingStore>,
    ) -> Result<Self, HostError> {
        let lifecycle = Arc::new(HostLifecycle::default());
        crate::persistence::replay_before_reconciliation(workspace, store.as_mut(), &lifecycle)?;
        let persistence = crate::persistence::Persistence::new(
            open_workspace.clone(),
            lifecycle.clone(),
            workspace.chat_receipt_reader(),
            store,
        );
        Ok(Self {
            inner: Arc::new(Inner {
                open_workspace,
                persistence,
                context,
                board: Arc::new(Board::new()),
                adapters: adapters
                    .into_iter()
                    .map(|adapter| (adapter.harness().key.as_str(), adapter))
                    .collect(),
                usage_cache: Arc::new(UsageCache::default()),
                chats: Mutex::new(HashMap::new()),
                unattended: Mutex::new(HashMap::new()),
                prompt_fences: Mutex::new(HashMap::new()),
                taking_over: Mutex::new(HashMap::new()),
                closing_agents: Mutex::new(HashMap::new()),
                lifecycle,
            }),
        })
    }

    /// Live state of every Chat that has a supervisor. A Chat that is absent is idle
    /// with no harness process.
    pub fn live(&self) -> HashMap<String, ChatLive> {
        self.inner.board.snapshot()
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

    /// Starts listening for changes to one Chat only; see `Board::listen`.
    pub(crate) fn listen(&self, chat_id: &str) -> watch::Receiver<u64> {
        self.inner.board.listen(chat_id)
    }

    pub(crate) fn stop_listening(&self, chat_id: &str) {
        self.inner.board.stop_listening(chat_id);
    }

    pub async fn inspect(&self, harness: &str) -> Result<Inspection, HostError> {
        let adapter = self
            .inner
            .adapters
            .get(harness)
            .ok_or_else(|| HostError::HarnessUnavailable(harness.to_owned()))?;
        Ok(adapter.inspect().await)
    }

    pub fn usage_profiles(
        &self,
        harness: &str,
    ) -> std::io::Result<(Vec<uuid::Uuid>, Option<uuid::Uuid>)> {
        self.inner.adapters.get(harness).map_or_else(
            || Ok((Vec::new(), None)),
            |adapter| adapter.usage_profiles(),
        )
    }

    /// Gives the desktop shared installation facts for account-specific checks.
    pub async fn inspect_installation(&self, harness: &str) -> Option<crate::Installations> {
        self.inner
            .adapters
            .get(harness)?
            .inspect_installation()
            .await
    }

    pub fn installation_fingerprint(&self, harness: &str) -> Option<u64> {
        self.inner.adapters.get(harness)?.installation_fingerprint()
    }

    pub fn bind_usage_executable(
        &self,
        target: crate::UsageTarget,
        path: std::path::PathBuf,
        fingerprint: u64,
    ) {
        self.inner
            .usage_cache
            .bind_executable(target, path, fingerprint);
    }

    pub async fn inspect_login(
        &self,
        target: crate::UsageTarget,
        path: &std::path::Path,
    ) -> crate::LoginState {
        match self.inner.adapters.get(target.harness_id) {
            Some(adapter) => adapter.inspect_login(path, target.account_id).await,
            None => crate::LoginState::Unknown,
        }
    }

    pub async fn read_usage(&self, harness: &str) -> Result<HarnessUsage, HostError> {
        self.read_usage_with(harness, false).await
    }

    pub async fn force_read_usage(&self, harness: &str) -> Result<HarnessUsage, HostError> {
        self.read_usage_with(harness, true).await
    }

    pub async fn read_usage_with(
        &self,
        harness: &str,
        force: bool,
    ) -> Result<HarnessUsage, HostError> {
        let (&key, _) = self
            .inner
            .adapters
            .get_key_value(harness)
            .ok_or_else(|| HostError::HarnessUnavailable(harness.to_owned()))?;
        self.read_target_usage(crate::UsageTarget::system(key), force)
            .await
    }

    pub async fn read_target_usage(
        &self,
        target: crate::UsageTarget,
        force: bool,
    ) -> Result<HarnessUsage, HostError> {
        let adapter = self
            .inner
            .adapters
            .get(target.harness_id)
            .ok_or_else(|| HostError::HarnessUnavailable(target.harness_id.to_owned()))?;
        Ok(self
            .inner
            .usage_cache
            .read(target, adapter.clone(), force)
            .await)
    }

    pub fn trigger_usage_refresh(&self, harness: &str) {
        if let Some((&key, _)) = self.inner.adapters.get_key_value(harness) {
            self.trigger_target_usage(crate::UsageTarget::system(key));
        }
    }

    pub fn trigger_target_usage(&self, target: crate::UsageTarget) {
        if let Some(adapter) = self.inner.adapters.get(target.harness_id) {
            self.inner
                .usage_cache
                .trigger_refresh(target, adapter.clone());
        }
    }

    pub fn cached_usage(&self, harness: &str) -> Option<HarnessUsage> {
        let (&key, _) = self.inner.adapters.get_key_value(harness)?;
        self.inner
            .usage_cache
            .cached(crate::UsageTarget::system(key))
    }

    pub fn usage_generation(&self, harness: &str) -> u64 {
        self.inner
            .adapters
            .get_key_value(harness)
            .map_or(0, |(&key, _)| {
                self.target_usage_generation(crate::UsageTarget::system(key))
            })
    }

    pub fn target_usage_generation(&self, target: crate::UsageTarget) -> u64 {
        self.inner.usage_cache.generation(target)
    }

    pub fn cached_usages(&self) -> Vec<HarnessUsageUpdate> {
        self.inner.usage_cache.cached_all()
    }

    pub fn usage_due_harnesses(&self, keys: &[&'static str], now: Instant) -> Vec<&'static str> {
        let targets: Vec<_> = keys
            .iter()
            .copied()
            .map(crate::UsageTarget::system)
            .collect();
        self.due_usage_targets(&targets, now)
            .into_iter()
            .map(|target| target.harness_id)
            .collect()
    }

    pub fn due_usage_targets(
        &self,
        targets: &[crate::UsageTarget],
        now: Instant,
    ) -> Vec<crate::UsageTarget> {
        self.inner.usage_cache.due_harnesses(targets, now)
    }

    pub fn next_usage_refresh_at(&self, keys: &[&'static str], now: Instant) -> Option<Instant> {
        let targets: Vec<_> = keys
            .iter()
            .copied()
            .map(crate::UsageTarget::system)
            .collect();
        self.next_target_usage_at(&targets, now)
    }

    pub fn next_target_usage_at(
        &self,
        targets: &[crate::UsageTarget],
        now: Instant,
    ) -> Option<Instant> {
        self.inner.usage_cache.next_refresh_at(targets, now)
    }

    pub fn invalidate_usage(&self, harness: &str) {
        if let Some((&key, _)) = self.inner.adapters.get_key_value(harness) {
            self.invalidate_target_usage(crate::UsageTarget::system(key));
        }
    }

    pub fn invalidate_target_usage(&self, target: crate::UsageTarget) {
        self.inner.usage_cache.invalidate(target);
    }

    /// Clears all cached usage readings.
    pub fn invalidate_all_usage(&self) {
        self.inner.usage_cache.invalidate_all();
    }

    /// Subscribes to settled harness usage updates published by the host cache.
    pub fn subscribe_usage(&self) -> broadcast::Receiver<HarnessUsageUpdate> {
        self.inner.usage_cache.subscribe()
    }

    /// Takes a cache snapshot and subscribes only to updates following it.
    pub fn usage_snapshot_and_updates(
        &self,
    ) -> (
        Vec<HarnessUsageUpdate>,
        broadcast::Receiver<HarnessUsageUpdate>,
    ) {
        self.inner.usage_cache.snapshot_and_updates()
    }

    /// Records that a login check finished successfully without changing the executable binding.
    pub fn confirm_usage_login(&self, target: crate::UsageTarget) {
        self.inner.usage_cache.confirm_login(target);
    }

    pub fn usage_login_is_current(&self, update: &HarnessUsageUpdate) -> bool {
        self.inner.usage_cache.login_is_current(update)
    }

    /// Invalidates usage only if this sign-in failure is still the latest observation.
    pub fn invalidate_current_usage_login(&self, update: &HarnessUsageUpdate) -> Option<u64> {
        self.inner.usage_cache.invalidate_current_login(update)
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
        self.send_with_change(
            chat_id,
            command_id,
            text,
            mode,
            attachments,
            edit.map(ChatInputChange::Edit),
        )
        .await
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
        self.send_with_change(
            chat_id,
            None,
            text,
            mode,
            attachments,
            Some(ChatInputChange::Link(links)),
        )
        .await?
        .into_message()
        .map_err(HostError::from)
    }

    async fn send_with_change(
        &self,
        chat_id: &str,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
        change: Option<ChatInputChange>,
    ) -> Result<ChatInputReceipt, HostError> {
        self.serving()?;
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
        let generation = self.workspace_generation();
        let run_id = match self.settings(chat_id) {
            Some(owner) => Some(owner.settings.run_id.clone()),
            None => self.workspace()?.automation_chat_run_id(chat_id)?,
        };
        if let Some(run_id) = run_id {
            let mut gate = self.begin_take_over(chat_id, &run_id, generation)?;
            let open = self.inner.persistence.workspace_opener(generation);
            let saved = {
                let _prompt = self.wait_for_prompt_write(&run_id, generation).await?;
                loop {
                    self.check_route_workspace(generation)?;
                    let attempt = (|| {
                        let mut workspace = open().map_err(HostError::Core)?;
                        self.check_route_workspace(generation)?;
                        let Some(harness) = workspace
                            .automation_chat_harness(chat_id)
                            .map_err(HostError::Core)?
                        else {
                            return Ok(None);
                        };
                        if let Err(refusal) = self.check_attachment_input(&harness, &attachments) {
                            if let Some(command_id) = command_id
                                && let Some(receipt) = workspace
                                    .replay_automation_chat_reply_with_change(
                                        command_id,
                                        chat_id,
                                        text,
                                        &attachments,
                                        change.as_ref(),
                                    )
                                    .map_err(HostError::Core)?
                            {
                                return Ok(Some((receipt, None)));
                            }
                            return Err(refusal);
                        }
                        let reply = PreparedChatInput::new(
                            command_id,
                            chat_id,
                            text,
                            &attachments,
                            change.as_ref(),
                        )?;
                        let _chats = self.chats();
                        self.check_route_workspace(generation)?;
                        let saved = workspace
                            .save_prepared_automation_chat_reply(reply)
                            .map_err(HostError::Core)?;
                        if let (_, Some(run)) = &saved {
                            gate.cover_steps(run);
                        }
                        Ok(Some(saved))
                    })();
                    match attempt {
                        Err(HostError::Core(error))
                            if error.kind() == FailureKind::WorkspaceLocked =>
                        {
                            sleep(TAKEOVER_RETRY).await;
                        }
                        Err(HostError::Core(error)) => return Err(error.into()),
                        other => break other?,
                    }
                }
            };
            if let Some((receipt, run)) = saved {
                if let Some(run) = run {
                    let host = self.clone();
                    let chat_id = chat_id.to_owned();
                    let message_id = receipt.id.clone();
                    // The takeover still completes if the caller loses its reply.
                    tokio::spawn(async move {
                        let (_, unconfirmed) =
                            host.finish_take_over(&chat_id, run, generation).await;
                        if mode == SendMode::Auto
                            && !unconfirmed
                            && let Ok(commands) = host.sender_after_take_over(&gate, generation)
                        {
                            // Keep later sends behind the saved reply while waiting for mailbox space.
                            let (reply, scheduled) = oneshot::channel();
                            let sent = commands
                                .send(Command::ScheduleSaved { message_id, reply })
                                .await;
                            drop(gate);
                            if sent.is_ok() {
                                let _ = scheduled.await;
                            }
                        }
                    })
                    .await
                    .map_err(|_| HostError::Quitting)?;
                }
                return Ok(receipt);
            }
        }
        let (command_id, text) = (command_id.map(str::to_owned), text.to_owned());
        self.ask(chat_id, |reply| Command::Send {
            command_id,
            text,
            mode,
            attachments,
            change,
            reply,
        })
        .await
    }

    /// Stops all agents of the run before allowing a new ordinary session.
    async fn finish_take_over(
        &self,
        chat_id: &str,
        run: AutomationRun,
        generation: u64,
    ) -> (bool, bool) {
        let mut closed = false;
        let mut unconfirmed = false;
        for step in run.steps.iter().filter_map(|step| step.chat_id.as_deref()) {
            let (_, result) = self
                .close_agent_for(step, StopReason::TakenOver, None, Some(generation))
                .await;
            if let Some(result) = result {
                closed |= step == chat_id;
                unconfirmed |= result.unconfirmed.is_some();
            }
        }
        (closed, unconfirmed)
    }

    fn begin_take_over(
        &self,
        chat_id: &str,
        run_id: &str,
        generation: u64,
    ) -> Result<TakeOver, HostError> {
        // Admission and supervisor routing use the same lock.
        let _chats = self.chats();
        self.check_route_workspace(generation)?;
        let siblings: Vec<_> = self
            .unattended()
            .iter()
            .filter(|(id, owner)| {
                owner.workspace_generation == generation
                    && id.as_str() != chat_id
                    && owner.settings.run_id == run_id
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut taking_over = self.taking_over();
        if taking_over.contains_key(chat_id)
            || siblings.iter().any(|id| taking_over.contains_key(id))
        {
            return Err(HostError::Working);
        }
        let (finished, done) = watch::channel(false);
        let chat_id = chat_id.to_owned();
        for id in std::iter::once(&chat_id).chain(&siblings) {
            taking_over.insert(id.clone(), vec![done.clone()]);
        }
        Ok(TakeOver {
            host: self.clone(),
            chat_id,
            siblings,
            finished,
        })
    }

    pub(crate) fn prompt_fence(&self, run_id: &str, generation: u64) -> Arc<AsyncMutex<()>> {
        let mut fences = self
            .inner
            .prompt_fences
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        fences.retain(|_, fence| fence.strong_count() > 0);
        let key = (generation, run_id.to_owned());
        if let Some(fence) = fences.get(&key).and_then(Weak::upgrade) {
            return fence;
        }
        let fence = Arc::new(AsyncMutex::new(()));
        fences.insert(key, Arc::downgrade(&fence));
        fence
    }

    async fn wait_for_prompt_write(
        &self,
        run_id: &str,
        generation: u64,
    ) -> Result<OwnedMutexGuard<()>, HostError> {
        timeout(
            CLOSE_TIMEOUT,
            self.prompt_fence(run_id, generation).lock_owned(),
        )
        .await
        .map_err(|_| HostError::Working)
    }

    /// The person's Stop: pauses queue dispatch and asks the harness to interrupt the
    /// active turn. In the Chat of an Automation run that is going, it takes the run
    /// over, which stops the agent by closing its unattended harness. It means the
    /// person's Stop and nothing else: when ticketd closes an agent because its run
    /// ended, it uses `end_run_agents`.
    pub async fn stop(&self, chat_id: &str) -> Result<(), HostError> {
        loop {
            if let Some(stopped) = self.stop_attempt(chat_id).await.transpose() {
                return stopped;
            }
        }
    }

    /// One pass of Stop. `None` asks for another pass after a takeover holder
    /// settled without taking the run over.
    async fn stop_attempt(&self, chat_id: &str) -> Result<Option<()>, HostError> {
        // An ordinary running Chat already has a supervisor that owns its
        // generation. Its Stop must not require a Workspace checkout.
        let ordinary = {
            let chats = self.chats();
            self.serving()?;
            chats
                .get(chat_id)
                .filter(|commands| !commands.is_closed())
                .cloned()
        };
        if self.settings(chat_id).is_none()
            && self.live().get(chat_id).is_some_and(|live| live.running)
            && let Some(commands) = ordinary
        {
            let (reply, stopped) = oneshot::channel();
            commands
                .send(Command::StopOrdinary(reply))
                .await
                .map_err(|_| HostError::Quitting)?;
            if stopped.await.map_err(|_| HostError::Quitting)?? {
                return Ok(Some(()));
            }
        }
        if let Some(owner) = self.settings(chat_id) {
            return self.stop_live_automation(chat_id, chat_id, owner).await;
        }
        let mut sibling_cleanup_unconfirmed = false;
        let generation = self.workspace_generation();
        let run_id = self.workspace()?.automation_chat_run_id(chat_id)?;
        if let Some(run_id) = run_id {
            let sibling = self.unattended().iter().find_map(|(id, owner)| {
                (owner.workspace_generation == generation
                    && owner.settings.run_id == run_id
                    && !*owner.turned_off.borrow())
                .then(|| (id.clone(), owner.clone()))
            });
            if let Some((id, owner)) = sibling {
                return self.stop_live_automation(chat_id, &id, owner).await;
            }
            let mut gate = self.begin_take_over(chat_id, &run_id, generation)?;
            let run = {
                let _prompt = self.wait_for_prompt_write(&run_id, generation).await?;
                let run = self.commit_live_stop(chat_id, generation).await?;
                if let Some(run) = &run {
                    let _chats = self.chats();
                    self.check_route_workspace(generation)?;
                    gate.cover_steps(run);
                }
                run
            };
            if let Some(run) = run {
                let host = self.clone();
                let chat_id = chat_id.to_owned();
                // The committed takeover must close all run agents even if Stop's caller leaves.
                let (closed, unconfirmed) = tokio::spawn(async move {
                    let _gate = gate;
                    host.finish_take_over(&chat_id, run, generation).await
                })
                .await
                .map_err(|_| HostError::Quitting)?;
                if closed {
                    return if unconfirmed {
                        Err(HostError::PermissionRestartCleanupUnconfirmed)
                    } else {
                        Ok(Some(()))
                    };
                }
                sibling_cleanup_unconfirmed = unconfirmed;
            }
        }
        self.ask(chat_id, Command::Stop).await?;
        if sibling_cleanup_unconfirmed
            || (self.closing_agents().contains_key(chat_id)
                && self.inner.lifecycle.has_runtime_cleanup(chat_id))
        {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        Ok(Some(()))
    }

    /// Stop has a live owner, so its generation can be closed before storage is
    /// writable. The gate keeps the Chat fenced until both halves settle.
    async fn stop_live_automation(
        &self,
        chat_id: &str,
        agent_chat: &str,
        owner: Arc<UnattendedChat>,
    ) -> Result<Option<()>, HostError> {
        let generation = owner.workspace_generation;
        let gate = match self.begin_take_over(chat_id, &owner.settings.run_id, generation) {
            Err(HostError::Working) => {
                return self.stop_behind_takeover(chat_id, agent_chat, owner).await;
            }
            gate => gate?,
        };
        let prompt = self
            .wait_for_prompt_write(&owner.settings.run_id, generation)
            .await?;
        self.check_route_workspace(generation)?;
        let host = self.clone();
        let chat_id = chat_id.to_owned();
        let agent_chat = agent_chat.to_owned();
        tokio::spawn(async move {
            let mut gate = gate;
            let closing = host.end_owned_unattended(&agent_chat, &owner, StopReason::TakenOver);
            let committing = host.commit_live_stop(&chat_id, generation);
            // Poll the close first: it detaches exactly this owner before the
            // run's waiter can report another outcome.
            let (close, run) = tokio::join!(biased; closing, committing);
            drop(prompt);
            let run = run?;
            let sibling_unconfirmed = if let Some(run) = run {
                {
                    let _routes = host.chats();
                    host.check_route_workspace(generation)?;
                    gate.cover_steps(&run);
                }
                host.finish_take_over(&chat_id, run, generation).await.1
            } else {
                false
            };
            if let Some(save) = owner.shutdown_save.get() {
                host.wait_for_unattended_save(
                    *save
                        .as_ref()
                        .map_err(|detail| HostError::StorageFailed(detail.clone()))?,
                    generation,
                )
                .await?;
            }
            if agent_chat != chat_id
                && let Some(message_id) = owner.first_message.get()
            {
                host.set_aside_first_prompt(
                    &agent_chat,
                    message_id,
                    StopReason::TakenOver,
                    generation,
                )
                .await;
            }
            if sibling_unconfirmed
                || close
                    .closed
                    .is_some_and(|closed| closed.unconfirmed.is_some())
            {
                return Err(HostError::PermissionRestartCleanupUnconfirmed);
            }
            Ok(Some(()))
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    /// A reply or another Stop holds the takeover gate, perhaps while it waits
    /// for a locked Workspace. Stop still interrupts the live Harness now, then
    /// lets the holder settle the run and finishes whatever it left.
    async fn stop_behind_takeover(
        &self,
        chat_id: &str,
        agent_chat: &str,
        owner: Arc<UnattendedChat>,
    ) -> Result<Option<()>, HostError> {
        let generation = owner.workspace_generation;
        let host = self.clone();
        let chat_id = chat_id.to_owned();
        let agent_chat = agent_chat.to_owned();
        tokio::spawn(async move {
            let close = host
                .end_owned_unattended(&agent_chat, &owner, StopReason::TakenOver)
                .await;
            host.wait_for_takeover(&chat_id, generation).await;
            host.wait_for_takeover(&agent_chat, generation).await;
            host.check_route_workspace(generation)?;
            if host
                .workspace()?
                .automation_chat_run_id(&chat_id)?
                .is_some()
            {
                // The holder ended without taking the run over.
                return Ok(None);
            }
            if agent_chat != chat_id
                && let Some(message_id) = owner.first_message.get()
            {
                host.set_aside_first_prompt(
                    &agent_chat,
                    message_id,
                    StopReason::TakenOver,
                    generation,
                )
                .await;
            }
            if close
                .closed
                .is_some_and(|closed| closed.unconfirmed.is_some())
            {
                return Err(HostError::PermissionRestartCleanupUnconfirmed);
            }
            Ok(Some(()))
        })
        .await
        .map_err(|_| HostError::Quitting)?
    }

    async fn commit_live_stop(
        &self,
        chat_id: &str,
        generation: u64,
    ) -> Result<Option<AutomationRun>, HostError> {
        let chat_id = chat_id.to_owned();
        self.commit_automation_control(generation, move |workspace| {
            workspace.take_over_automation_run(&chat_id, false)
        })
        .await
    }

    async fn commit_automation_control<T: Send + 'static>(
        &self,
        generation: u64,
        apply: impl Fn(&mut ticketd_core::Workspace) -> Result<T, Error> + Send + Sync + 'static,
    ) -> Result<T, HostError> {
        let open = self.inner.persistence.workspace_opener(generation);
        let apply = Arc::new(apply);
        loop {
            self.check_route_workspace(generation)?;
            let (host, open, apply) = (self.clone(), open.clone(), apply.clone());
            let result = tokio::task::spawn_blocking(move || {
                let mut workspace = open().map_err(HostError::Core)?;
                host.check_route_workspace(generation)?;
                workspace
                    .try_chat_write(|workspace| apply(workspace))
                    .map_err(HostError::Core)
            })
            .await
            .map_err(|_| HostError::Quitting)?;
            match result {
                Err(HostError::Core(error)) if error.kind() == FailureKind::WorkspaceLocked => {
                    sleep(TAKEOVER_RETRY).await;
                }
                other => return other,
            }
        }
    }

    /// Stop a run with a registered agent before waiting on its Workspace save.
    /// The caller handles runs without a live owner through the usual workflow.
    pub async fn stop_live_automation_run(
        &self,
        run_id: &str,
    ) -> Result<Option<AutomationRun>, HostError> {
        let generation = self.workspace_generation();
        let live = self.unattended().iter().find_map(|(id, owner)| {
            (owner.workspace_generation == generation
                && owner.settings.run_id == run_id
                && !*owner.turned_off.borrow())
            .then(|| (id.clone(), owner.clone()))
        });
        let Some((chat_id, owner)) = live else {
            return Ok(None);
        };
        let gate = match self.begin_take_over(&chat_id, run_id, generation) {
            Err(HostError::Working) => {
                // A reply or Stop holds the run's gate, perhaps behind a locked
                // Workspace. Interrupt the Harness now and leave the run to the
                // caller's usual workflow once the holder settles.
                let close = self
                    .end_owned_unattended(&chat_id, &owner, StopReason::RunEnded)
                    .await;
                if close
                    .closed
                    .is_some_and(|closed| closed.unconfirmed.is_some())
                {
                    tracing::warn!(chat_id, "the agent in a Chat may still be running");
                }
                self.wait_for_takeover(&chat_id, generation).await;
                self.check_route_workspace(generation)?;
                return Ok(None);
            }
            gate => gate?,
        };
        let host = self.clone();
        let run_id = run_id.to_owned();
        tokio::spawn(async move {
            let mut gate = gate;
            let closing = host.end_owned_unattended(&chat_id, &owner, StopReason::RunEnded);
            let committing = async {
                // Once Stop starts closing the Harness, keep the commit pending behind
                // the prompt write for as long as this Workspace can still serve it.
                let prompt = owner.prompt_fence.clone().lock_owned();
                tokio::pin!(prompt);
                let _prompt = loop {
                    tokio::select! {
                        guard = &mut prompt => break guard,
                        () = sleep(TAKEOVER_RETRY) => host.check_route_workspace(generation)?,
                    }
                };
                host.commit_automation_control(generation, move |workspace| {
                    workspace.stop_automation_run(&run_id)
                })
                .await
            };
            let (close, stopped) = tokio::join!(biased; closing, committing);
            let (run, chats) = stopped?;
            {
                let _routes = host.chats();
                host.check_route_workspace(generation)?;
                gate.cover_steps(&run);
            }
            if close
                .closed
                .is_some_and(|closed| closed.unconfirmed.is_some())
            {
                tracing::warn!(chat_id, "the agent in a Chat may still be running");
            }
            for unconfirmed in host.end_run_agents_for(&chats, Some(generation)).await {
                tracing::warn!(
                    chat_id = unconfirmed.chat_id,
                    "the agent in a Chat may still be running"
                );
            }
            Ok(Some(run))
        })
        .await
        .map_err(|_| HostError::Quitting)?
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
        let mut unconfirmed = Vec::new();
        for chat_id in chat_ids {
            let (started, closed) = self
                .close_agent_for(chat_id, StopReason::RunEnded, None, generation)
                .await;
            if started
                && let Some(Closed {
                    unconfirmed: Some(reason),
                }) = closed
            {
                unconfirmed.push(UnconfirmedCleanup {
                    chat_id: chat_id.clone(),
                    reason,
                });
            }
        }
        unconfirmed
    }

    /// Wakes the ordinary queue without bypassing pause, queue order, or a running turn.
    pub async fn schedule_review_handoff(&self, chat_id: &str) -> Result<(), HostError> {
        self.check_agent_cleanup(chat_id)?;
        self.ask(chat_id, Command::ScheduleReviewHandoff).await
    }

    /// Lets queued input dispatch again after Stop or a problem.
    pub async fn resume_queue(&self, chat_id: &str) -> Result<(), HostError> {
        self.ask(chat_id, Command::ResumeQueue).await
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
        self.sender(chat_id)?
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

    /// What the harness offers before any session: models, efforts, permissions.
    pub async fn options(
        &self,
        harness: &str,
    ) -> Result<Result<HarnessOptions, String>, HostError> {
        let adapter = self
            .inner
            .adapters
            .get(harness)
            .ok_or_else(|| HostError::HarnessUnavailable(harness.to_owned()))?;
        Ok(adapter.options().await)
    }

    pub async fn skills(
        &self,
        harness: &str,
        folder: &std::path::Path,
    ) -> Result<Result<Vec<crate::HarnessSkill>, String>, HostError> {
        let adapter = self
            .inner
            .adapters
            .get(harness)
            .ok_or_else(|| HostError::HarnessUnavailable(harness.to_owned()))?;
        Ok(adapter.skills(folder).await)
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
        self.ask(chat_id, Command::Trash).await
    }

    /// Publishes Chat changes written directly through the core (title, links, folder,
    /// archive, restore) to attached views.
    pub async fn notify_changed(&self, chat_id: &str) -> Result<(), HostError> {
        self.sender(chat_id)?
            .send(Command::Changed)
            .await
            .map_err(|_| HostError::Quitting)
    }

    /// After the Chat's links were changed through the core: a live session is given the
    /// new context with its next new turn, and a resumed one when it differs from what it
    /// was given. Views are told as for `notify_changed`.
    pub async fn links_changed(&self, chat_id: &str) -> Result<(), HostError> {
        self.sender(chat_id)?
            .send(Command::LinksChanged)
            .await
            .map_err(|_| HostError::Quitting)
    }

    /// Chat was switched off: refuses every request that would reach or start a
    /// supervisor, on every clone of this host, then stops every running Chat.
    pub async fn turn_off(&self) -> Vec<UnconfirmedCleanup> {
        self.inner.lifecycle.off.store(true, Ordering::SeqCst);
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
            let taking_over = self.taking_over().clone();
            let active = if turning_off {
                // Keep actors with pending recovery through a concurrent turn_on.
                chats.clone()
            } else {
                std::mem::take(&mut *chats)
            };
            (active, closing, taking_over)
        };
        let mut waiting = Vec::new();
        for (chat_id, commands) in chats {
            let (reply, done) = oneshot::channel();
            if commands.send(Command::Shutdown(why, reply)).await.is_ok() {
                waiting.push((chat_id, done));
            }
        }
        let mut unconfirmed = Vec::new();
        for (chat_id, done) in waiting {
            if let Ok(Some(reason)) = done.await {
                unconfirmed.push(UnconfirmedCleanup { chat_id, reason });
            }
        }
        for (chat_id, mut done) in closing {
            let reported = match done.wait_for(Option::is_some).await {
                Ok(closed) => closed
                    .as_ref()
                    .and_then(|closed| closed.unconfirmed.clone()),
                Err(_) => {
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
        for mut done in taking_over.into_values().flatten() {
            let _ = done.wait_for(|finished| *finished).await;
        }
        if turning_off {
            self.chats().retain(|_, commands| !commands.is_closed());
        }
        unconfirmed
    }

    /// Refuses new work, then stops every running Chat. Close storage after this returns.
    pub async fn quit(&self) -> Vec<UnconfirmedCleanup> {
        self.inner.lifecycle.quitting.store(true, Ordering::SeqCst);
        let unconfirmed = self.stop_all(StopReason::Quit).await;
        let _ = timeout(CLOSE_TIMEOUT, self.inner.persistence.pause_drain()).await;
        unconfirmed
    }

    /// Accept new work again when an installer handoff fails to close the app.
    #[cfg(windows)]
    pub fn cancel_quit(&self) {
        self.inner.persistence.resume_drain();
        self.inner.lifecycle.quitting.store(false, Ordering::SeqCst);
    }

    /// Before the workspace is replaced by a backup: refuses every request that would
    /// reach or start a supervisor, on every clone of this host, then stops every
    /// running Chat. Nothing runs until `finish_restore`.
    pub async fn begin_restore(&self) -> Result<Vec<UnconfirmedCleanup>, UnconfirmedCleanup> {
        self.inner.lifecycle.restoring.store(true, Ordering::SeqCst);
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
        self.inner
            .lifecycle
            .restoring
            .store(false, Ordering::SeqCst);
    }

    /// Whether Chats are served: `Err` says why not (quitting, restoring, turned off).
    pub fn serving(&self) -> Result<(), HostError> {
        self.inner.lifecycle.serving()
    }

    async fn ask<T>(
        &self,
        chat_id: &str,
        command: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, HostError> {
        let (reply, answer) = oneshot::channel();
        self.sender(chat_id)?
            .send(command(reply))
            .await
            .map_err(|_| HostError::Quitting)?;
        answer.await.map_err(|_| HostError::Quitting)?
    }

    /// The Chat's supervisor, started on first use.
    // ponytail: supervisors and idle runtimes live until quit or trash; add an idle
    // timeout when the number of open harness processes becomes a cost.
    fn sender(&self, chat_id: &str) -> Result<mpsc::Sender<Command>, HostError> {
        self.sender_for(chat_id, None)
    }

    fn sender_after_take_over(
        &self,
        gate: &TakeOver,
        generation: u64,
    ) -> Result<mpsc::Sender<Command>, HostError> {
        self.sender_for(&gate.chat_id, Some(generation))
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

    /// External replacement can leave this host alive at the same path. Before routing
    /// to the replacement, detach supervisors and recover its own generation.
    pub(crate) fn refresh_journal_workspace(&self) -> Result<(), HostError> {
        if !self.inner.persistence.needs_rebind()? {
            return Ok(());
        }
        let mut chats = self.chats();
        self.serving()?;
        if self.inner.persistence.needs_rebind()? {
            let mut workspace = self.workspace()?;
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
            self.taking_over().clear();
            self.closing_agents().clear();
            self.inner.persistence.resume_on_workspace(&mut workspace)?;
        }
        Ok(())
    }

    fn sender_for(
        &self,
        chat_id: &str,
        takeover_generation: Option<u64>,
    ) -> Result<mpsc::Sender<Command>, HostError> {
        self.serving()?;
        self.refresh_journal_workspace()?;
        let workspace_generation =
            takeover_generation.unwrap_or_else(|| self.workspace_generation());
        {
            let chats = self.chats();
            self.check_route_workspace(workspace_generation)?;
            if takeover_generation.is_none() {
                self.check_agent_cleanup(chat_id)?;
            }
            if let Some(commands) = chats.get(chat_id).filter(|c| !c.is_closed()) {
                return Ok(commands.clone());
            }
        }
        let open = self
            .inner
            .persistence
            .workspace_opener(workspace_generation);
        let opened = open();
        self.check_route_workspace(workspace_generation)?;
        let chat = opened?.chat(chat_id)?;
        let adapter = self.inner.adapters.get(chat.harness.as_str()).cloned();
        let mut chats = self.chats();
        // Checked again under the lock `stop_all` uses, so a request racing shutdown
        // cannot add a supervisor after the running ones were stopped.
        self.check_route_workspace(workspace_generation)?;
        if takeover_generation.is_none() {
            self.check_agent_cleanup(chat_id)?;
        }
        let unattended = if takeover_generation.is_some() {
            None
        } else {
            self.settings(chat_id)
        };
        let commands = chats
            .entry(chat_id.to_owned())
            .and_modify(|commands| {
                if commands.is_closed() {
                    *commands = self.spawn(&chat, adapter.clone(), unattended.clone());
                }
            })
            .or_insert_with(|| self.spawn(&chat, adapter, unattended));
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
    ) -> Result<Option<mpsc::Sender<Command>>, HostError> {
        self.serving()?;
        self.refresh_journal_workspace()?;
        let generation = unattended.workspace_generation;
        self.check_route_workspace(generation)?;
        let opened = self.inner.persistence.workspace_opener(generation)();
        self.check_route_workspace(generation)?;
        let workspace = opened?;
        if !workspace.automation_chat_owned_by_run(chat_id, &unattended.settings.run_id)? {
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
    ) -> mpsc::Sender<Command> {
        Supervisor::spawn(
            chat,
            self.inner.persistence.clone(),
            adapter,
            self.inner.context.clone(),
            self.inner.board.clone(),
            unattended,
            self.inner.lifecycle.clone(),
        )
    }

    /// The registration for a run that can still work in this Chat.
    fn settings(&self, chat_id: &str) -> Option<Arc<UnattendedChat>> {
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
        // A cleanup beginning after this check sees the registration. A run
        // already ended cannot register later and remove an ordinary supervisor.
        let _chats = self.chats();
        let generation = unattended.workspace_generation;
        if self.inner.lifecycle.stopping_for_workspace() {
            self.serving()?;
        }
        if self.workspace_generation() != generation {
            return Err(HostError::Restoring);
        }
        let opened = self.inner.persistence.workspace_opener(generation)();
        if self.workspace_generation() != generation {
            return Err(HostError::Restoring);
        }
        if !opened?.automation_chat_owned_by_run(chat_id, &unattended.settings.run_id)? {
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

    pub(crate) async fn wait_for_takeover(&self, chat_id: &str, generation: u64) {
        loop {
            let gate = {
                let taking_over = self.taking_over();
                if self.workspace_generation() != generation {
                    return;
                }
                taking_over
                    .get(chat_id)
                    .and_then(|gates| gates.first().cloned())
            };
            let Some(mut gate) = gate else {
                return;
            };
            let _ = gate.wait_for(|&finished| finished).await;
        }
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
        let (started, mut done) = {
            let mut chats = self.chats();
            if generation.is_some_and(|generation| self.workspace_generation() != generation) {
                return (false, None);
            }
            let mut closing = self.closing_agents();
            if let Some(done) = closing.get(chat_id) {
                (false, done.clone())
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
                if *unattended.turned_off.borrow() || self.inner.lifecycle.stopping_for_workspace()
                {
                    return (true, Some(Closed { unconfirmed: None }));
                }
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
                    if !prompt_settled_by_takeover
                        && let Some(message_id) = unattended.first_message.get()
                    {
                        let saved = match unattended.shutdown_save.get() {
                            Some(Ok(position)) => host
                                .wait_for_unattended_save(*position, generation)
                                .await
                                .is_ok(),
                            Some(Err(_)) => false,
                            None => true,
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
                    let cleanup = shutdown.flatten();
                    let confirmed = cleanup.is_none();
                    finished.send_replace(Some(Closed {
                        unconfirmed: cleanup,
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
                (true, done)
            }
        };
        let result = done.wait_for(Option::is_some).await;
        (started, result.ok().and_then(|closed| closed.clone()))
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
                set_aside_first_message(&mut workspace, &chat_id, &message_id, why);
            }
        })
        .await;
    }

    fn taking_over(&self) -> MutexGuard<'_, HashMap<String, Vec<watch::Receiver<bool>>>> {
        self.inner
            .taking_over
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn closing_agents(&self) -> MutexGuard<'_, HashMap<String, watch::Receiver<Option<Closed>>>> {
        self.inner
            .closing_agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn check_agent_cleanup(&self, chat_id: &str) -> Result<(), HostError> {
        if self.taking_over().contains_key(chat_id)
            || self
                .closing_agents()
                .get(chat_id)
                .is_some_and(|closed| closed.borrow().is_none())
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

    fn chats(&self) -> MutexGuard<'_, HashMap<String, mpsc::Sender<Command>>> {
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
            signals: Mutex::new(HashMap::new()),
        }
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
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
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
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            adapters,
        )
        .unwrap();
        (dir, host, run.id, start.chat_id)
    }

    fn agent(host: &ChatHost, run_id: &str) -> Arc<UnattendedChat> {
        let generation = host.workspace_generation();
        UnattendedChat::new(
            Unattended {
                run_id: run_id.to_owned(),
                model: None,
                tools: AutomationAgentSettings::default().tools,
                turn_limit: 2,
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
        park_waiter(old.as_mut()).await;
        timeout(Duration::from_secs(10), fake.wait_for_submissions(1))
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
        let (first_route, mut first_mailbox) = mpsc::channel(1);
        let (second_route, mut second_mailbox) = mpsc::channel(1);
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
        tokio::time::timeout(Duration::from_secs(1), gate.wait_for(|done| *done))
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
        let mut second_gate = host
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
        let (sender, mut mailbox) = mpsc::channel(1);
        assert!(sender.try_send(Command::Changed).is_ok());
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
        let (route, mut mailbox) = mpsc::channel(1);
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
}
