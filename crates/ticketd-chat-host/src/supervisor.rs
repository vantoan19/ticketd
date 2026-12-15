//! One Chat's supervisor: a task that handles one message at a time and owns the
//! Chat's dispatch, queue policy, active turn, live requests and runtime lifetime.
//!
//! Adapter calls that can wait on the harness (open, submit, interrupt, respond) run in
//! their own tasks and report back as messages, so runtime events and commands keep
//! being handled while they are pending. Every durable write goes through the core.

mod background_tasks;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::{Future, pending};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use ticketd_core::{
    Chat, ChatAttachmentContent, ChatBackgroundTaskRuns, ChatContextRecord, ChatInputChange,
    ChatInputReceipt, ChatInteractionKind, ChatInteractionState, ChatItem, ChatMessage,
    ChatMessageNote, ChatMessageNoteKind, ChatObservation, ChatObservationBatch, ChatOwner,
    ChatRole, ChatRuntimeLoss, ChatSessionOrigin, ChatSubAgent, ChatSubAgentInputOutcome,
    ChatSubAgentState, ChatSubAgentStopper, ChatSubmissionIntent, ChatToolState, ChatTurnOrigin,
    ChatTurnReceipt, ChatTurnStarter, ChatTurnState, Error, FailureKind, Workspace,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};
use tracing::Instrument;
use uuid::Uuid;

use crate::host::{
    Activity, Board, CLOSE_TIMEOUT, CONTEXT_RECORD_NAME, ChatLive, ChatProblem, ChatView,
    ContextReport, ContextSource, DELIVERY_CONFIRMATION_TIMEOUT, HostError, HostLifecycle,
    INTERRUPT_TIMEOUT, LiveInteraction, LiveSettingChange, LiveSettings, ResumeMode,
    SNAPSHOT_ITEMS, SendMode, SettingChangeState, StopState, TEXT_CHECKPOINT_INTERVAL,
    TEXT_UPDATE_INTERVAL, WorkspaceOpener, is_refusal,
};
use crate::persistence::{
    Admission, Confirmation, DeferredObservationBudget, MAX_PENDING_BYTES, Persistence,
};
use crate::preview::{AttachedHistory, Preview, assistant_message};
use crate::records::{
    FILES_RECORD_NAME, FilesRecord, PLAN_RECORD_NAME, PlanRecord, REASONING_RECORD_NAME,
    ReasoningRecord,
};
use crate::{
    HarnessCommand, HarnessSettings, SettingChange, SettingKey, SettingOutcome, StartSettings,
    StopReason, TurnEnding,
};

/// Now, in milliseconds since the Unix epoch.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}
use crate::outcome::{settle, tool_state};
use crate::subscription::{self, ChatUpdate, Publisher};
use crate::unattended::{ObservedEnd, UnattendedChat, set_aside_first_message};
use crate::{
    ApprovalDecision, AutomationPromptAdmission, Capabilities, CloseOutcome, DeliveryEvidence,
    DispatchOutcome, EventKind, HarnessAdapter, HarnessRuntime, InteractionAnswer, InteractionKind,
    InteractionRequest, InteractionResolution, InteractionResponse, InterruptOutcome,
    InterruptRequest, NativeItemId, NativeRequestId, NativeSessionId, NativeSubAgentId,
    NativeTurnId, NoticeKind, OpenRequest, OpenedRuntime, Problem, ProviderDetail, Refusal,
    RespondOutcome, RuntimeEvent, RuntimeGeneration, SendSubAgentRequest, SessionStart,
    StopSubAgentOutcome, StopSubAgentRequest, SubAgentOutcome, SubAgentStopper, Submission,
    SubmissionId, SubmissionKind, Subscription, ToolStatus, TurnEvidence, TurnOrigin, TurnOutcome,
    TurnStarter,
};

/// How long a Chat whose last sub-agent just finished with no turn running stays working,
/// for the harness to resume the main agent by itself (Claude Code does, a second or
/// several after the task ends). It keeps the Chat from going quiet and notifying Done
/// before the turn that follows, which would notify a second time.
const WAKE_GRACE: Duration = Duration::from_secs(10);

/// How long ticketd waits after a direct sub-agent finishes at rest before it wakes the
/// main agent (Codex never resumes by itself), so sub-agents that finish together are
/// covered by one message.
const WAKE_SETTLE: Duration = Duration::from_millis(500);

/// The most of a sub-agent's last message that the person's next message carries.
const FINISHED_REPORT_LIMIT: usize = 1_500;

// Includes the adapter's write and reply windows.
const HARNESS_CALL_TIMEOUT: Duration = Duration::from_secs(45);
const QUEUE_READ_RETRY: Duration = Duration::from_millis(250);
const ADMISSION_RETRY: Duration = Duration::from_millis(125);
/// Bounded busy wait for saving a person's Chat input so brief same-process writes
/// (such as another Chat's `synchronous = FULL` journal commit on Windows) settle
/// cleanly while prolonged external Workspace locks still fail promptly.
const SEND_INPUT_BUSY_TIMEOUT: Duration = Duration::from_millis(150);
const LINK_CONTEXT_RETRY: Duration = Duration::from_secs(1);
const MAX_PENDING_CONTEXTS: usize = 64;
const TEXT_CHECKPOINT_BYTES: usize = 64 * 1024;
const TEXT_BUFFER_BYTES: usize = 4 * 1024 * 1024;

pub(crate) type Reply<T> = oneshot::Sender<Result<T, HostError>>;

pub(crate) enum Command {
    Attach {
        start: Option<i64>,
        load_earlier: bool,
        reply: Reply<(ChatView, Subscription)>,
    },
    Send {
        command_id: Option<String>,
        text: String,
        mode: SendMode,
        attachments: Vec<ChatAttachmentContent>,
        change: Option<ChatInputChange>,
        reply: Reply<ChatInputReceipt>,
    },
    ScheduleSaved {
        message_id: String,
        reply: Reply<()>,
    },
    SendUnattended {
        text: String,
        reply: Reply<ChatMessage>,
    },
    Stop(Reply<()>),
    StopOrdinary(Reply<bool>),
    /// The person's Stop for one sub-agent.
    StopSubAgent {
        native_id: String,
        reply: Reply<()>,
    },
    /// The person's Stop for one background task.
    StopBackgroundTask {
        native_id: String,
        reply: Reply<()>,
    },
    SendSubAgent {
        native_id: String,
        text: String,
        reply: Reply<()>,
    },
    RecoverStorage(Reply<()>),
    ResumeQueue(Reply<()>),
    ScheduleReviewHandoff(Reply<()>),
    /// The person asked for one queued input to go out now, ahead of the queue.
    SendQueuedNow {
        message_id: String,
        reply: Reply<()>,
    },
    ReorderQueued {
        expected_order: Vec<String>,
        order: Vec<String>,
        reply: Reply<()>,
    },
    PrepareQueueEdit {
        message_id: String,
        reply: Reply<(String, Vec<ChatAttachmentContent>)>,
    },
    ConfirmQueueEdit {
        message_id: String,
        transfer_id: String,
        reply: Reply<bool>,
    },
    Respond {
        interaction_id: String,
        answer: InteractionAnswer,
        reply: Reply<()>,
    },
    Resume {
        mode: ResumeMode,
        reply: Reply<()>,
    },
    /// The person asked for input whose delivery is uncertain to be sent again.
    Resend {
        message_id: String,
        reply: Reply<()>,
    },
    Trash(Reply<Option<String>>),
    ChangeSetting {
        setting: SettingKey,
        value: String,
        reply: Reply<SettingChangeState>,
    },
    /// The person's New Chat picks, for the next new session this Chat opens.
    StartWith(StartSettings),
    PrepareFirstSend {
        settings: StartSettings,
        reply: Reply<()>,
    },
    Changed,
    /// The Chat's links were changed; the session is given the new context.
    LinksChanged,
    /// Stop the runtime and report unconfirmed cleanup. An unresolved permission
    /// restart keeps its supervisor when Chat is switched off.
    Shutdown(StopReason, oneshot::Sender<Option<String>>),
}

/// The result of an adapter call that ran in its own task.
enum Done {
    OpenCleanupComplete,
    HistoryRead {
        cursor: i64,
        committed: u64,
        result: Result<ticketd_core::ChatCatchUp, Error>,
    },
    Dispatched {
        attempt_id: String,
        outcome: Option<DispatchOutcome>,
    },
    SubAgentDispatched {
        sub_agent: NativeSubAgentId,
        submission: SubmissionId,
        outcome: DispatchOutcome,
        reply: Reply<()>,
    },
    /// The ticketd context read again for the live session after its links changed.
    Context {
        generation: RuntimeGeneration,
        request: Uuid,
        silent_link_seq: Option<i64>,
        context: Result<Option<String>, String>,
    },
    Interrupted {
        generation: RuntimeGeneration,
        outcome: InterruptOutcome,
    },
    /// Tasks the harness refused to stop (or could not be asked): they take back their mark,
    /// so a later Stop asks again.
    TaskStopsRefused {
        generation: RuntimeGeneration,
        tasks: Vec<String>,
    },
    Responded {
        interaction_id: String,
        response: String,
        outcome: RespondOutcome,
        reply: Reply<()>,
    },
    SettingChanged {
        generation: RuntimeGeneration,
        setting: SettingKey,
        value: String,
        outcome: SettingOutcome,
    },
}

/// A late open needs an answer even while other completions wait for Chat On.
struct FinishedOpen {
    generation: RuntimeGeneration,
    result: Result<OpenedRuntime, Problem>,
    accepted: oneshot::Sender<()>,
    context: Result<Option<String>, String>,
    previous_context: Option<ChatContextRecord>,
    task_runs: HashMap<String, ChatBackgroundTaskRuns>,
}

struct Runtime {
    generation: RuntimeGeneration,
    execution_folder: String,
    worktree_use: Option<ticketd_core::ManagedWorktreeUse>,
    /// Unique per process, so record IDs derived from native IDs never collide with
    /// those of an earlier runtime or an earlier run of ticketd.
    run: String,
    handle: Arc<dyn HarnessRuntime>,
    events: mpsc::Receiver<RuntimeEvent>,
    capabilities: Capabilities,
    origin: ChatSessionOrigin,
    native_session: Option<NativeSessionId>,
    turns: HashSet<String>,
    sub_agent_direct_input: HashSet<String>,
    // Starts reserved before dispatch can reach the harness even before a child turn is known.
    sub_agent_starts: HashMap<String, SubmissionId>,
    tools: HashSet<String>,
    /// The shell Steps whose write window is open, by tool id.
    shell_windows: HashSet<String>,
    /// Harness notices already kept for this session.
    said: HashSet<String>,
    context: Option<ContextReport>,
    /// Last ticketd link context delivered to the live session.
    link_context: Option<Arc<str>>,
    /// Latest `chats.silent_link_change_seq` accounted for by this runtime's link context.
    seen_silent_link_seq: Option<i64>,
    /// Snapshot of `chats.silent_link_change_seq` captured when the in-flight `refresh_context` began.
    /// The session has processed context carrying the Chat's frozen guide or its absence.
    workflow_guide_given: bool,
    /// When the session compacted, kept for a context report that comes later.
    compacted_at: Option<i64>,
    settings: Option<HarnessSettings>,
    setting_changes: Vec<LiveSettingChange>,
    commands: Vec<HarnessCommand>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueStart {
    Person,
    ReviewHandoff,
}

struct Opening {
    deadline: Instant,
    generation: RuntimeGeneration,
    execution_folder: String,
    worktree_use: Option<ticketd_core::ManagedWorktreeUse>,
    origin: ChatSessionOrigin,
    native_session: Option<NativeSessionId>,
    preamble: Option<String>,
    reply: Option<Reply<()>>,
    context_changed: Option<ContextRefreshScope>,
    silent_link_seq: Option<i64>,
    start_claimed: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

struct Dispatch {
    attempt: String,
    generation: RuntimeGeneration,
    starts_turn: bool,
    early_rejection: Option<String>,
    preamble: Option<String>,
    /// The sub-agents that finished since the person's last message, which this input
    /// tells the main agent about: back in `finished` if it is not accepted.
    finished: Vec<Finished>,
}

/// A direct sub-agent that finished while the main agent was idle, and has not been told
/// to it yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Finished {
    native: String,
    failed: bool,
}

/// What the Chat keeps of a sub-agent of this session, for the words ticketd says about it.
struct SubAgentNote {
    /// The sub-agent that started it; `None` when the main agent did.
    parent: Option<String>,
    title: String,
    /// What it said last.
    report: Option<String>,
    /// The Chat's turn that was running when it started, if one was. Codex files a
    /// sub-agent's completion under the turn that started it, so only that turn sees it
    /// finish.
    spawned_in: Option<String>,
}

/// Submissions ticketd itself makes to wake the main agent are named `wake-N`; the
/// person's messages are named by a UUID.
fn is_wake(attempt: &str) -> bool {
    attempt.starts_with("wake-")
}

struct ContextTransfer {
    attempt_id: String,
    link_context: Option<Arc<str>>,
    /// `chats.silent_link_change_seq` captured when `link_context` was read.
    silent_link_seq: Option<i64>,
    workflow_guide_title: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectSend {
    Auto,
    SendNow,
    /// Send now was accepted before the current turn was known to be incompatible.
    AfterTurn,
}

#[derive(Clone)]
struct PendingInput {
    id: String,
    requires_link_context: bool,
    /// A command starts a turn of its own, so it is never steered into the one running.
    slash_command: bool,
}

/// A steer the harness has not confirmed: the words it carried and the turn it joined.
/// An answer, a turn's list of submissions or a refusal settles it, and so does the end
/// of that turn: only the turn it joined can say what became of it.
struct SteerInFlight {
    text: String,
    turn: NativeTurnId,
    /// The write went through and nothing has answered it.
    written: bool,
}

/// The start of the person's words, short enough to quote in a notice.
fn notice_excerpt(text: &str) -> String {
    text.trim().chars().take(60).collect()
}

/// Whether the person's words are a harness command (`/compact`), which starts a turn of
/// its own and is never steered into the one running.
fn is_slash_command(text: &str) -> bool {
    text.trim_start().starts_with('/')
}

enum DispatchProgress {
    Finished,
    Skipped,
    WorkspaceBusy,
    ImageNeedsNewTurn,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ContextRefreshScope {
    LinkedInput,
    NextTurn,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ContextRefresh {
    Reading {
        request: Uuid,
        retrying: bool,
        scope: ContextRefreshScope,
    },
    RetryAt {
        at: Instant,
        armed: bool,
        scope: ContextRefreshScope,
    },
}

struct ActiveTurn {
    turn_id: String,
    native: NativeTurnId,
    /// Started by the harness or by ticketd, not by the person's message.
    by_itself: bool,
    /// Open for as long as the Turn is, so every line about it is correlated and its close
    /// records how long it took.
    span: tracing::Span,
}

struct PendingRuntimeLoss {
    ending: TurnEnding,
    turn: Option<ChatTurnReceipt>,
    pause_queue: bool,
}

struct PendingStopPause {
    batch: ChatObservationBatch,
    /// The serialized size while this still covers the prefix for a later ending.
    checkpoint_bytes: Option<usize>,
}

struct PendingObservedEnding {
    turn_id: String,
    batch: ChatObservationBatch,
    after_stop_pause: bool,
}

struct LiveRequest {
    generation: RuntimeGeneration,
    request: NativeRequestId,
    /// The turn it arrived in; `None` for a sub-agent's, which no turn ends.
    turn_id: Option<String>,
    /// The sub-agent that asked, as the Chat stores it.
    owner: ChatOwner,
    kind: InteractionKind,
    /// The response being written, kept so a harness that confirms the answer before
    /// the write returns does not lose what the person chose.
    answering: Option<String>,
}

struct TextBuffer {
    message_id: String,
    turn_id: String,
    text: String,
    /// Accepted history that precedes the first fragment of this response.
    follows: u64,
    /// Bytes already sent to views.
    shown: usize,
    /// Bytes already checkpointed.
    saved: usize,
}

struct AttachedView {
    publisher: Publisher,
    /// Locally accepted observations already represented by the attached snapshot.
    preview_through: u64,
    /// Committed changes already represented by the attached snapshot.
    changes_through: i64,
}

/// What ticketd tells the harness along with the person's next message when sub-agents lost
/// contact (a restart): which ones, and for a harness that can, that they can be resumed.
pub(crate) fn lost_sub_agents_text(titles: &[String], can_resume: bool) -> String {
    let (these, were, are, them) = if titles.len() == 1 {
        ("this sub-agent", "was", "is", "it")
    } else {
        ("these sub-agents", "were", "are", "them")
    };
    let resume = if can_resume {
        format!(" You can resume {them}.")
    } else {
        String::new()
    };
    format!(
        "From ticketd: {these} {were} running when ticketd quit and {are} not running now: {}.{resume}",
        titles.join(", ")
    )
}

/// Numbers supervisors in the order they start; see `Board::report`.
static NEXT_SUPERVISOR: AtomicU64 = AtomicU64::new(1);

// Replacement supervisors must reject events and commands left by earlier runtimes.
static NEXT_RUNTIME_GENERATION: AtomicU64 = AtomicU64::new(1);

struct DeferredObservation {
    batch: ChatObservationBatch,
    ending: Option<String>,
    _budget: DeferredObservationBudget,
}

pub(crate) struct Supervisor {
    chat_id: String,
    /// This supervisor's number on the board.
    number: u64,
    /// The Chat's span, for work spawned on its behalf (opening the Harness), so the Harness's
    /// stderr lines are correlated with the Chat and do not hold a Turn's span open.
    span: tracing::Span,
    open_workspace: WorkspaceOpener,
    persistence: Arc<Persistence>,
    confirmations: watch::Receiver<Confirmation>,
    accepted: u64,
    turn_start: Option<ChatTurnReceipt>,
    preview: Preview,
    attached_history: Option<AttachedHistory>,
    workspace_generation: u64,
    adapter: Option<Arc<dyn HarnessAdapter>>,
    context: Option<ContextSource>,
    /// Set for the Chat of an Automation run: every session opens with these settings.
    unattended: Option<Arc<UnattendedChat>>,
    board: Arc<Board>,
    commands: mpsc::Receiver<Command>,
    done: mpsc::UnboundedSender<Done>,
    finished: mpsc::UnboundedReceiver<Done>,
    open_done: mpsc::UnboundedSender<FinishedOpen>,
    finished_open: mpsc::UnboundedReceiver<FinishedOpen>,
    runtime: Option<Runtime>,
    retired_cleanup: Option<watch::Receiver<()>>,
    opening: Option<Opening>,
    dispatching: Option<Dispatch>,
    /// A new turn that was written with no acknowledgment or turn seen yet.
    unconfirmed_start: Option<String>,
    /// Steers handed to the adapter and not settled yet, by attempt.
    steers: HashMap<String, SteerInFlight>,
    /// What the adapter reported about how the turn it names is ending, until its
    /// `TurnEnded` arrives.
    turn_evidence: Option<(NativeTurnId, TurnEvidence)>,
    /// When an unconfirmed start stops counting as work in progress.
    unconfirmed_deadline: Option<Instant>,
    active: Option<ActiveTurn>,
    /// The sub-agents running in this runtime, by native ID, and whether each runs in the
    /// background. One in the foreground ends with its turn.
    sub_agents: HashMap<String, bool>,
    /// The run each of them is in, by native ID, for the harness that names runs: a frame of
    /// an earlier run that arrives after a resume is late.
    sub_agent_runs: HashMap<String, String>,
    /// While a sub-agent has just finished with no turn running: until when the main agent
    /// is still expected to resume by itself, and the Chat stays working.
    wake_until: Option<Instant>,
    /// What the Chat remembers of this session's sub-agents, by native ID.
    sub_agent_notes: HashMap<String, SubAgentNote>,
    /// The background tasks running in this runtime, by native ID.
    background_tasks: HashMap<String, background_tasks::LiveTask>,
    /// Task output not written yet: (task, run, text, bytes dropped before it), in order.
    task_output: Vec<(String, Option<String>, String, u64)>,
    /// Retained run IDs for rejecting stale frames without reading the Workspace.
    task_runs: HashMap<String, ChatBackgroundTaskRuns>,
    task_ends_before_start: HashMap<String, Option<String>>,
    /// Direct sub-agents that finished with no turn running and have not been told to the
    /// main agent, for a harness that never resumes it by itself.
    unreported: Vec<Finished>,
    /// From when ticketd may wake the main agent for them: a moment after the first
    /// finished, so those finishing together are covered by one message.
    wake_after: Option<Instant>,
    /// When `pump` last looked at whether to wake the main agent. A deadline that fell
    /// due after that look still gets its timer, so the wake is never lost to the gap
    /// between the look and the next wait; one that fell due before it is not polled
    /// again, so a wake that is blocked does not spin.
    wake_polled: Instant,
    /// Whether the Chat's queue was paused when `pump` last read it. A paused queue keeps
    /// the wake from being sent, so the results waiting for it are not work in progress.
    queue_paused: bool,
    /// The person asked to close the harness. At rest the Chat reports how many
    /// sub-agents were running, once the harness is confirmed closed.
    stopping_for_person: Option<usize>,
    /// The message that wakes the main agent is on its way; the turn it starts is the
    /// first turn seen next. Names the sub-agent whose finish it follows.
    wake_sent: Option<Option<NativeSubAgentId>>,
    /// How many wake messages this Chat has sent, which names the next.
    wakes: u32,
    /// Input the person sent for immediate dispatch, ahead of the queue.
    direct: VecDeque<(PendingInput, DirectSend)>,
    /// Prepared edits keep their saved rows. The automatic queue waits for the
    /// composer, while an explicit Send now or Resume may still release them.
    prepared_queue_edits: HashSet<String>,
    /// Input the person asked to send again although its delivery is uncertain.
    resend: Option<PendingInput>,
    /// Selected history for a fresh session, sent with the next new turn.
    preamble: Option<String>,
    /// Link context installed for the next eligible new turn.
    session_context: Option<Arc<str>>,
    /// `chats.silent_link_change_seq` captured when `session_context` was read.
    session_context_silent_link_seq: Option<i64>,
    /// Unconfirmed link context and workflow guide transfers, in dispatch order.
    pending_contexts: VecDeque<ContextTransfer>,
    text: Vec<TextBuffer>,
    pending_tools: Vec<(String, ChatObservation)>,
    interactions: BTreeMap<String, LiveRequest>,
    stop: Option<StopState>,
    stop_when_turn_known: bool,
    problem: Option<ChatProblem>,
    storage_failed: Option<String>,
    pending_runtime_loss: Option<PendingRuntimeLoss>,
    /// Batches waiting for the journal itself. Only the oldest can be admitted next.
    deferred: VecDeque<DeferredObservation>,
    admission_retry_at: Option<Instant>,
    /// At most one rejected Stop checkpoint survives runtime cleanup for Retry storage.
    pending_stop_pause: Option<PendingStopPause>,
    /// One rejected ending can be retried while this supervisor remains alive.
    pending_ending: Option<PendingObservedEnding>,
    subscribers: Vec<AttachedView>,
    history_reader: Option<JoinHandle<()>>,
    retry_history_at: Option<Instant>,
    cursor: i64,
    last_live: Option<ChatLive>,
    show_text_at: Option<Instant>,
    checkpoint_at: Option<Instant>,
    stop_deadline: Option<Instant>,
    shutting_down: bool,
    /// Why ticketd is shutting the Chat down, kept on a turn the harness reports
    /// interrupted meanwhile, so it does not read as the person's stop.
    shut_down_for: Option<StopReason>,
    /// What allowed the queue to open a session. Review handoffs only resume native
    /// history. Without a start request, queued input waits for a live runtime.
    queue_start: Option<QueueStart>,
    /// A saved takeover reply which still needs its place in the queue decided.
    saved_reply: Option<String>,
    /// Wake to retry reading the queue without saving an input or recording an attempt again.
    queue_read_retry_at: Option<Instant>,
    /// The runtime is being closed on purpose; its connection ending is not a loss.
    closing: bool,
    /// Something may have been written since views were last brought up to date.
    unpublished: bool,
    /// A context read or its paced retry. Unrelated steering can continue.
    refreshing: Option<ContextRefresh>,
    /// The person's picks for the next session, new or resumed: New Chat's, or a change
    /// made while no session ran. Kept until one opens.
    start_settings: StartSettings,
    reopen_for_permission: Option<String>,
    /// A permission restart may only resume native history, unless the person
    /// explicitly chooses a fresh session. The restriction survives failed opens.
    permission_restart_pending: bool,
    lifecycle: Arc<HostLifecycle>,
    /// The latest observed settings for this Chat, including permission choices.
    /// Shared with the next session after local admission.
    recorded_settings: Option<String>,
}

async fn next_event(runtime: &mut Option<Runtime>) -> Option<RuntimeEvent> {
    match runtime {
        Some(runtime) => runtime.events.recv().await,
        None => pending().await,
    }
}

async fn sleep_until_some(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}

async fn wait_for_retired_cleanup(cleanup: &mut Option<watch::Receiver<()>>) {
    match cleanup {
        Some(closed) => {
            let _ = closed.changed().await;
        }
        None => pending().await,
    }
}

pub(crate) async fn bounded_close(handle: &dyn HarnessRuntime) -> Option<String> {
    match timeout(CLOSE_TIMEOUT, handle.close()).await {
        Ok(CloseOutcome::Confirmed { .. }) => None,
        Ok(CloseOutcome::Unconfirmed { reason }) => Some(reason),
        Err(_) => Some("the harness did not confirm that it exited in time".to_owned()),
    }
}

fn prompt_admission_refused(refusal: &Refusal) -> bool {
    matches!(
        refusal,
        Refusal::AutomationPromptNotAllowed | Refusal::AutomationPromptOwnershipUnavailable
    )
}

impl Supervisor {
    pub(crate) fn spawn(
        chat: &Chat,
        persistence: Arc<Persistence>,
        adapter: Option<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        board: Arc<Board>,
        unattended: Option<Arc<UnattendedChat>>,
        lifecycle: Arc<HostLifecycle>,
    ) -> mpsc::Sender<Command> {
        let (supervisor, sender) = Self::new(
            chat,
            persistence,
            adapter,
            context,
            board,
            unattended,
            lifecycle,
        );
        let span = supervisor.span.clone();
        tokio::spawn(supervisor.run().instrument(span));
        sender
    }

    fn new(
        chat: &Chat,
        persistence: Arc<Persistence>,
        adapter: Option<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        board: Arc<Board>,
        unattended: Option<Arc<UnattendedChat>>,
        lifecycle: Arc<HostLifecycle>,
    ) -> (Self, mpsc::Sender<Command>) {
        let (sender, commands) = mpsc::channel(64);
        let (done, finished) = mpsc::unbounded_channel();
        let (open_done, finished_open) = mpsc::unbounded_channel();
        // A root span, so a Chat opened from inside a command or a pass is not held open by it.
        let span = tracing::info_span!(
            parent: None,
            "chat",
            chat_id = chat.id.as_str(),
            automation_run_id = unattended
                .as_ref()
                .map(|unattended| unattended.settings.run_id.as_str()),
        );
        let supervisor = Self {
            span,
            chat_id: chat.id.clone(),
            number: NEXT_SUPERVISOR.fetch_add(1, Ordering::Relaxed),
            open_workspace: persistence.workspace_opener(lifecycle.workspace_generation()),
            confirmations: persistence.confirmations(),
            persistence,
            accepted: 0,
            deferred: VecDeque::new(),
            admission_retry_at: None,
            turn_start: None,
            preview: Preview::default(),
            attached_history: None,
            workspace_generation: lifecycle.workspace_generation(),
            adapter,
            context,
            unattended,
            board,
            commands,
            done,
            finished,
            open_done,
            finished_open,
            runtime: None,
            retired_cleanup: None,
            opening: None,
            dispatching: None,
            unconfirmed_start: None,
            steers: HashMap::new(),
            turn_evidence: None,
            unconfirmed_deadline: None,
            active: None,
            direct: VecDeque::new(),
            prepared_queue_edits: HashSet::new(),
            resend: None,
            preamble: None,
            session_context: None,
            session_context_silent_link_seq: None,
            pending_contexts: VecDeque::new(),
            text: Vec::new(),
            pending_tools: Vec::new(),
            interactions: BTreeMap::new(),
            stop: None,
            stop_when_turn_known: false,
            problem: None,
            storage_failed: None,
            pending_runtime_loss: None,
            pending_stop_pause: None,
            pending_ending: None,
            subscribers: Vec::new(),
            history_reader: None,
            retry_history_at: None,
            cursor: 0,
            last_live: None,
            show_text_at: None,
            checkpoint_at: None,
            stop_deadline: None,
            sub_agents: HashMap::new(),
            sub_agent_runs: HashMap::new(),
            wake_until: None,
            sub_agent_notes: HashMap::new(),
            background_tasks: HashMap::new(),
            task_output: Vec::new(),
            task_runs: HashMap::new(),
            task_ends_before_start: HashMap::new(),
            unreported: Vec::new(),
            wake_after: None,
            wake_polled: Instant::now(),
            queue_paused: false,
            stopping_for_person: None,
            wake_sent: None,
            wakes: 0,
            shutting_down: false,
            shut_down_for: None,
            queue_start: None,
            saved_reply: None,
            queue_read_retry_at: None,
            closing: false,
            unpublished: true,
            refreshing: None,
            start_settings: StartSettings::default(),
            reopen_for_permission: None,
            permission_restart_pending: false,
            lifecycle,
            recorded_settings: chat.effective_settings.clone(),
        };
        (supervisor, sender)
    }

    async fn run(mut self) {
        loop {
            let timer = self.next_timer();
            tokio::select! {
                Ok(()) = self.confirmations.changed() => {
                    let report = self.confirmations.borrow_and_update().clone();
                    self.on_confirmation(report);
                }
                () = sleep_until_some(self.admission_retry_at), if self.storage_failed.is_none() => {
                    let _ = self.retry_deferred();
                }
                command = self.commands.recv() => match command {
                    Some(Command::Shutdown(why, reply)) => {
                        self.shutting_down = true;
                        let keep_permission_recovery = self.permission_restart_pending
                            && self.runtime.is_none()
                            && self.opening.is_none();
                        let mut unconfirmed = self.stop_runtime(why).await;
                        if self.saving() {
                            let _ = self.wait_for_save_bounded().await;
                        }
                        if let Some(unattended) = &self.unattended {
                            let save = self.storage_failed.clone().or_else(|| {
                                (!self.deferred.is_empty()).then(|| {
                                    "Chat history is still waiting for the local journal.".into()
                                })
                            });
                            let _ = unattended
                                .shutdown_save
                                .set(save.map_or(Ok(self.accepted), Err));
                        }
                        if why == StopReason::TurnedOff && self.unattended.is_some() {
                            self.finish_unattended_shutdown(why);
                        }
                        let keep_automation_recovery = why == StopReason::RunEnded
                            && self.unattended.is_some()
                            && (self.pending_runtime_loss.is_some()
                                || self.pending_ending.is_some()
                                || !self.deferred.is_empty());
                        if keep_automation_recovery {
                            // The run has stopped. Keep its retained observations
                            // available to Retry storage after releasing unattended settings.
                            self.unattended = None;
                        }
                        self.publish();
                        let keep_off_recovery = why == StopReason::TurnedOff
                            && (keep_permission_recovery
                                || self.pending_runtime_loss.is_some()
                                || self.pending_stop_pause.is_some()
                                || self.pending_ending.is_some()
                                || self.saving());
                        if keep_off_recovery {
                            self.subscribers.clear();
                        }
                        if keep_automation_recovery || keep_off_recovery {
                            self.queue_start = None;
                            let _ = reply.send(unconfirmed);
                            continue;
                        }
                        if !self.finish_history_read().await {
                            let reason = unconfirmed.get_or_insert_with(String::new);
                            if !reason.is_empty() {
                                reason.push_str(". ");
                            }
                            reason.push_str("the Chat history read was still running at shutdown");
                        }
                        self.board.report(&self.chat_id, self.number, None);
                        self.commands.close();
                        drop(self);
                        let _ = reply.send(unconfirmed);
                        return;
                    }
                    Some(command) => {
                        if self.shutting_down {
                            if self.lifecycle.is_off() {
                                // A command may have taken a sender before Chat was switched off.
                                continue;
                            }
                            self.shutting_down = false;
                            self.shut_down_for = None;
                        }
                        let turn = self.turn_span();
                        self.on_command(command).instrument(turn).await;
                    }
                    None => {
                        self.shutting_down = true;
                        self.stop_runtime(StopReason::Quit).await;
                        let _ = self.finish_history_read().await;
                        self.board.report(&self.chat_id, self.number, None);
                        return;
                    }
                },
                Some(opened) = self.finished_open.recv() => {
                    // Dropping the handoff while Off lets the opening worker close
                    // the late runtime. Other completions wait for storage recovery.
                    if !self.shutting_down {
                        self.turn_span().in_scope(|| self.on_opened(opened));
                    }
                }
                Some(done) = self.finished.recv(), if !self.shutting_down => {
                    self.turn_span().in_scope(|| self.on_done(done));
                }
                event = next_event(&mut self.runtime), if !self.shutting_down => {
                    self.turn_span().in_scope(|| self.on_event(event));
                }
                () = wait_for_retired_cleanup(&mut self.retired_cleanup) => {}
                () = sleep_until_some(timer), if !self.shutting_down => {
                    self.turn_span().in_scope(|| self.on_timer());
                }
            }
            self.stop_if_storage_failed().await;
            if self.deferred.is_empty()
                && let Some(value) = self.reopen_for_permission.take()
            {
                self.reopen_for_permission(value).await;
            }
            // Before the queue can start another turn, so held changes apply to it.
            if !self.saving() {
                self.send_held_settings();
            }
            self.pump().await;
            // Dispatch preparation can fail without sending anything that would wake us.
            self.stop_if_storage_failed().await;
            self.publish();
        }
    }

    async fn stop_if_storage_failed(&mut self) {
        if self.storage_failed.is_some() && (self.runtime.is_some() || self.opening.is_some()) {
            // Publish the storage failure while the Harness is still being closed.
            self.publish();
            if let Some(reason) = self.stop_runtime(StopReason::StorageFailed).await {
                self.problem = Some(ChatProblem::CleanupUnconfirmed { reason });
            }
        }
    }

    /// The earliest moment a timer needs the supervisor.
    fn next_timer(&self) -> Option<Instant> {
        [
            self.opening.as_ref().map(|opening| opening.deadline),
            self.show_text_at,
            self.checkpoint_at,
            self.stop_deadline,
            self.unconfirmed_deadline,
            self.queue_read_retry_at,
            self.retry_history_at,
            self.wake_until,
            self.wake_after.filter(|at| *at > self.wake_polled),
            self.stale_tasks_due(),
            self.context_retry_at(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    // ------------------------------------------------------------------
    // Core access
    // ------------------------------------------------------------------

    fn core<T>(&self, call: impl FnOnce(&mut Workspace) -> Result<T, Error>) -> Result<T, Error> {
        let mut workspace = (self.open_workspace)()?;
        call(&mut workspace)
    }

    /// A core write. A failure that is not a refusal of this one request means history
    /// can no longer be kept, so the Chat stops admitting and dispatching work.
    fn write<T>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.unpublished = true;
        let result = self.core(call);
        if let Err(error) = &result
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result
    }

    fn write_input<T>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.write_input_within(Duration::ZERO, call)
    }

    fn write_user_input<T>(
        &mut self,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.write_input_within(SEND_INPUT_BUSY_TIMEOUT, call)
    }

    fn write_input_within<T>(
        &mut self,
        timeout: Duration,
        call: impl FnOnce(&mut Workspace) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.unpublished = true;
        let result = self.core(|workspace| workspace.try_chat_write_within(timeout, call));
        if let Err(error) = &result
            && error.kind() != FailureKind::WorkspaceLocked
            && !is_refusal(error)
        {
            self.mark_storage_failed(error);
        }
        result
    }

    fn mark_storage_failed(&mut self, error: &Error) {
        if self.storage_failed.is_none() {
            tracing::error!(
                chat_id = %self.chat_id,
                error_kind = error.diagnostic_name(),
                failure_code = error.kind().code(),
                error = storage_error_detail(error),
                "chat storage failed"
            );
        }
        self.storage_failed = Some(error.to_string());
    }

    /// Records observations after any streamed text that precedes them.
    fn record(&mut self, observations: Vec<ChatObservation>) {
        let _ = self.stage_observations(observations);
    }

    fn stage_observations(&mut self, observations: Vec<ChatObservation>) -> Result<(), String> {
        let observations = self.observation_batch(observations);
        if observations.is_empty() {
            return Ok(());
        }
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), observations);
        batch.turn_start = self.turn_start.take();
        self.stage(batch)
    }

    fn observation_batch(
        &mut self,
        mut observations: Vec<ChatObservation>,
    ) -> Vec<ChatObservation> {
        self.show_text();
        let mut batch = Vec::new();
        for buffer in &mut self.text {
            if buffer.saved < buffer.text.len() {
                batch.push(ChatObservation::AssistantTextAppend {
                    message_id: buffer.message_id.clone(),
                    turn_id: buffer.turn_id.clone(),
                    offset: buffer.saved,
                    text: buffer.text[buffer.saved..].to_owned(),
                });
                buffer.saved = buffer.text.len();
            }
        }
        batch.extend(self.pending_tools.drain(..).map(|(_, tool)| tool));
        batch.extend(self.drain_task_output());
        batch.append(&mut observations);
        self.checkpoint_at = None;
        batch
    }

    fn stage(&mut self, batch: ChatObservationBatch) -> Result<(), String> {
        self.stage_batch(batch, None)
    }

    fn stage_batch(
        &mut self,
        batch: ChatObservationBatch,
        ending: Option<&str>,
    ) -> Result<(), String> {
        if let Some(error) = self.storage_failed.clone() {
            if !batch.observations.is_empty() || batch.turn_start.is_some() {
                self.lose_stop_checkpoint_prefix();
            }
            return Err(error);
        }
        self.admit_or_defer(batch, ending)
            .inspect_err(|error| self.storage_failed = Some(error.clone()))
    }

    fn admit_or_defer(
        &mut self,
        batch: ChatObservationBatch,
        ending: Option<&str>,
    ) -> Result<(), String> {
        if self.deferred.is_empty()
            && let Admission::Accepted(position) = self
                .persistence
                .try_accept(self.workspace_generation, &batch)?
        {
            self.record_admission(&batch, ending, position);
            return Ok(());
        }
        let budget = self
            .persistence
            .reserve_deferred(self.workspace_generation, &batch)?;
        self.deferred.push_back(DeferredObservation {
            batch,
            ending: ending.map(str::to_owned),
            _budget: budget,
        });
        self.admission_retry_at
            .get_or_insert_with(|| Instant::now() + ADMISSION_RETRY);
        Ok(())
    }

    fn retry_deferred(&mut self) -> Result<(), String> {
        self.admission_retry_at = None;
        let Some(deferred) = self.deferred.pop_front() else {
            return Ok(());
        };
        match self
            .persistence
            .try_accept(self.workspace_generation, &deferred.batch)
        {
            Ok(Admission::Accepted(position)) => {
                self.record_admission(&deferred.batch, deferred.ending.as_deref(), position);
                // Yield to incoming events and controls between successful admissions.
                self.admission_retry_at = (!self.deferred.is_empty()).then(Instant::now);
                Ok(())
            }
            Ok(Admission::Busy) => {
                self.deferred.push_front(deferred);
                self.admission_retry_at = Some(Instant::now() + ADMISSION_RETRY);
                Ok(())
            }
            Err(error) => {
                self.deferred.push_front(deferred);
                self.storage_failed = Some(error.clone());
                Err(error)
            }
        }
    }

    fn record_admission(
        &mut self,
        batch: &ChatObservationBatch,
        ending: Option<&str>,
        position: u64,
    ) {
        let preview = self.preview.observe(batch, self.cursor);
        self.preview.accepted(position, preview);
        self.accepted = position;
        if let Some(unattended) = &self.unattended
            && let Some(observed) = unattended.ending.get()
            && ending == Some(observed.turn_id.as_str())
        {
            let _ = observed.position.set(position);
        }
    }

    fn observe_ending(&self, turn_id: &str, ending: &TurnEnding, at: Instant) {
        if let Some(unattended) = &self.unattended
            && unattended.turn_id.get().is_some_and(|id| id == turn_id)
        {
            let _ = unattended.ending.set(ObservedEnd {
                turn_id: turn_id.to_owned(),
                at,
                ending: ending.clone(),
                position: std::sync::OnceLock::new(),
            });
        }
    }

    fn stage_ending(&mut self, batch: ChatObservationBatch, turn_id: &str) -> Result<(), String> {
        self.stage_batch(batch, Some(turn_id))
    }

    fn record_observed_ending(&mut self, batch: ChatObservationBatch, turn_id: String) {
        let after_stop_pause = self.storage_failed.is_some();
        let remaining_bytes = if !after_stop_pause {
            if self.stage_ending(batch.clone(), &turn_id).is_ok() {
                return;
            }
            MAX_PENDING_BYTES
        } else if let Some(checkpoint_bytes) = self
            .pending_stop_pause
            .as_mut()
            .and_then(|pause| pause.checkpoint_bytes.take())
        {
            // Retry can save this ending after the full Stop checkpoint if no
            // intervening observation was lost. Both use the one recovery budget.
            MAX_PENDING_BYTES - checkpoint_bytes
        } else {
            return;
        };
        if recovery_batch_bytes(&batch).is_some_and(|bytes| bytes <= remaining_bytes) {
            self.pending_ending = Some(PendingObservedEnding {
                turn_id,
                batch,
                after_stop_pause,
            });
        }
    }

    fn settle_observed_ending(&mut self) -> Result<(), HostError> {
        if self
            .pending_ending
            .as_ref()
            .is_some_and(|ending| ending.after_stop_pause)
        {
            self.settle_stop_pause()?;
        }
        if let Some(ending) = self.pending_ending.take()
            && let Err(error) = self.stage_ending(ending.batch.clone(), &ending.turn_id)
        {
            self.pending_ending = Some(ending);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }

    fn saving(&self) -> bool {
        !self.deferred.is_empty() || self.awaiting_confirmation()
    }

    fn awaiting_confirmation(&self) -> bool {
        self.accepted > self.confirmations.borrow().committed
    }

    fn on_confirmation(&mut self, report: Confirmation) {
        self.unpublished = true;
        if self.accepted > report.committed
            && let Some(error) = report.failure
        {
            self.storage_failed = Some(error);
        }
    }

    async fn wait_for_admission(&mut self) -> Result<(), HostError> {
        while !self.deferred.is_empty() {
            sleep_until(self.admission_retry_at.unwrap_or_else(Instant::now)).await;
            self.retry_deferred().map_err(HostError::StorageFailed)?;
        }
        Ok(())
    }

    async fn wait_for_save(&mut self) -> Result<(), HostError> {
        if !self.deferred.is_empty() {
            if let Some(detail) = &self.storage_failed {
                return Err(HostError::StorageFailed(detail.clone()));
            }
            self.wait_for_admission().await?;
        }
        self.wait_for_confirmation().await
    }

    async fn wait_for_confirmation(&mut self) -> Result<(), HostError> {
        let accepted = self.accepted;
        let confirmation = self
            .confirmations
            .wait_for(|report| report.committed >= accepted || report.failure.is_some())
            .await
            .map_err(|_| HostError::Quitting)?
            .clone();
        let result = match &confirmation.failure {
            Some(error) if confirmation.committed < accepted => {
                Err(HostError::StorageFailed(error.clone()))
            }
            _ => Ok(()),
        };
        self.on_confirmation(confirmation);
        result
    }

    async fn wait_for_save_bounded(&mut self) -> Result<(), HostError> {
        timeout(CLOSE_TIMEOUT, self.wait_for_save())
            .await
            .map_err(|_| HostError::Working)?
    }

    fn stage_pause(&mut self) -> Result<(), String> {
        let batch = self.pause_batch();
        self.stage(batch)
    }

    fn pause_batch(&mut self) -> ChatObservationBatch {
        self.queue_paused = true;
        let observations = self.observation_batch(Vec::new());
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), observations);
        batch.turn_start = self.turn_start.take();
        batch.pause_queue = true;
        batch
    }

    fn stage_stop_pause(&mut self) -> Result<(), String> {
        let preserve_checkpoint = self.storage_failed.is_none();
        let batch = self.pause_batch();
        self.stage(batch.clone()).inspect_err(|_| {
            self.pending_stop_pause.get_or_insert_with(|| {
                let checkpoint_bytes = if preserve_checkpoint {
                    recovery_batch_bytes(&batch)
                } else {
                    None
                };
                let batch = if checkpoint_bytes.is_some() {
                    batch
                } else {
                    // A gap or oversized checkpoint still leaves the person's Stop in effect.
                    ChatObservationBatch {
                        pause_queue: true,
                        ..ChatObservationBatch::new(batch.chat_id, Vec::new())
                    }
                };
                PendingStopPause {
                    batch,
                    checkpoint_bytes,
                }
            });
        })
    }

    fn lose_stop_checkpoint_prefix(&mut self) {
        if let Some(pause) = &mut self.pending_stop_pause {
            pause.checkpoint_bytes = None;
        }
    }

    fn settle_stop_pause(&mut self) -> Result<(), HostError> {
        if let Some(pause) = self.pending_stop_pause.take()
            && let Err(error) = self.stage(pause.batch.clone())
        {
            self.pending_stop_pause = Some(pause);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }

    fn pause(&mut self, problem: ChatProblem) {
        self.hold_queue();
        self.problem = Some(problem);
    }

    /// Pauses the queue and drops what was to go ahead of it: input stays queued
    /// until the person resumes or sends it.
    fn hold_queue(&mut self) {
        let _ = self.stage_pause();
        self.clear_direct();
        self.resend = None;
    }

    fn clear_direct(&mut self) {
        self.saved_reply = None;
        self.queue_read_retry_at = None;
        self.direct.clear();
    }

    /// Keeps the person's latest permission change the runtime has not answered (held
    /// for the turn's end, or on its way) for the next session, saved with the Chat: the
    /// runtime it was meant for is going away, and the next one must not open with the
    /// mode they left.
    fn keep_unanswered_permission(&mut self) {
        let unanswered = self
            .pending_setting(SettingKey::Permission)
            .map(|change| change.value.clone());
        if let Some(value) = unanswered {
            // Kept for the next session whether or not it could be saved.
            let _ = self.record_permission(&value);
            self.start_settings.permission = Some(value);
        }
    }

    /// A setting change is on its way to the harness. Nothing is dispatched until it
    /// is answered, so the next turn runs on the settings the person last chose.
    fn setting_on_its_way(&self) -> bool {
        self.runtime.as_ref().is_some_and(|runtime| {
            runtime
                .setting_changes
                .iter()
                .any(|change| change.state == SettingChangeState::Sent)
        })
    }

    /// The latest change for this setting that the harness has yet to answer.
    fn pending_setting(&self, setting: SettingKey) -> Option<&LiveSettingChange> {
        self.runtime
            .as_ref()?
            .setting_changes
            .iter()
            .rfind(|change| {
                change.setting == setting
                    && matches!(
                        change.state,
                        SettingChangeState::Held | SettingChangeState::Sent
                    )
            })
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    async fn on_command(&mut self, command: Command) {
        // A command may follow a write made outside this task (links, folder, retention).
        self.unpublished = true;
        match command {
            Command::Attach {
                start,
                load_earlier,
                reply,
            } => {
                let _ = reply.send(self.attach(start, load_earlier));
            }
            Command::SendUnattended { text, reply } => {
                let Some(unattended) = self.unattended.clone() else {
                    let _ = reply.send(Err(HostError::Quitting));
                    return;
                };
                let result = self.recover_pending_storage().await.and_then(|()| {
                    let chat_id = self.chat_id.clone();
                    self.write(|core| {
                        core.save_automation_chat_prompt(
                            &chat_id,
                            &unattended.settings.run_id,
                            &text,
                        )
                    })
                    .map_err(HostError::from)
                });
                if let Ok(message) = &result {
                    let _ = unattended.first_message.set(message.id.clone());
                    // The run cannot drain the ordinary queue, even when older input waits.
                    if self.active.is_none() && self.can_schedule_saved(message) {
                        let input = self.pending_input(message);
                        self.direct.push_back((input, DirectSend::Auto));
                    }
                }
                let _ = reply.send(result);
            }
            Command::Send {
                command_id,
                text,
                mode,
                attachments,
                change,
                reply,
            } => {
                // Check an already saved queue edit before storage recovery so a
                // transient storage failure cannot hide the original receipt.
                let saved_edit = match (change.as_ref(), command_id.as_deref()) {
                    (Some(change), Some(command_id)) => {
                        let chat = self.chat_id.clone();
                        self.core(|core| {
                            core.replay_chat_input_with_change(
                                command_id,
                                &chat,
                                &text,
                                &attachments,
                                Some(change),
                            )
                        })
                    }
                    _ => Ok(None),
                };
                let result = match saved_edit {
                    Ok(Some(saved)) => Ok(saved),
                    Ok(None) => self.recover_pending_storage().await.and_then(|()| {
                        self.send(
                            command_id.as_deref(),
                            &text,
                            mode,
                            &attachments,
                            change.as_ref(),
                        )
                    }),
                    Err(error) => Err(error.into()),
                };
                let _ = reply.send(result);
            }
            Command::ScheduleSaved { message_id, reply } => {
                self.saved_reply = Some(message_id);
                let _ = reply.send(Ok(()));
            }
            Command::Stop(reply) => {
                let _ = reply.send(self.stop_requested().await);
            }
            Command::StopOrdinary(reply) => {
                let stopped = if self.unattended.is_some() {
                    Ok(false)
                } else {
                    self.stop_requested().await.map(|()| true)
                };
                let _ = reply.send(stopped);
            }
            Command::StopSubAgent { native_id, reply } => {
                let _ = reply.send(self.stop_sub_agent(&native_id).await);
            }
            Command::StopBackgroundTask { native_id, reply } => {
                let _ = reply.send(self.stop_background_task(&native_id).await);
            }
            Command::SendSubAgent {
                native_id,
                text,
                reply,
            } => match self.prepare_sub_agent_input(native_id, text) {
                Ok((handle, request)) => {
                    let done = self.done.clone();
                    tokio::spawn(async move {
                        let sub_agent = request.sub_agent.clone();
                        let submission = request.submission.clone();
                        let outcome = timeout(HARNESS_CALL_TIMEOUT, handle.send_sub_agent(request))
                            .await
                            .unwrap_or(DispatchOutcome::Written);
                        let _ = done.send(Done::SubAgentDispatched {
                            sub_agent,
                            submission,
                            outcome,
                            reply,
                        });
                    });
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            Command::RecoverStorage(reply) => {
                if self.storage_failed.is_some() {
                    // A check must not restart a queue that was running before the failure.
                    self.queue_start = None;
                }
                let _ = reply.send(self.recover_pending_storage().await);
            }
            Command::ResumeQueue(reply) => {
                let _ = reply.send(self.resume_queue().await);
            }
            Command::ScheduleReviewHandoff(reply) => {
                // Unlike a person's immediate send, a review handoff joins the
                // normal queue, including when it has to open a dormant session.
                self.queue_start.get_or_insert(QueueStart::ReviewHandoff);
                self.last_live = None;
                let _ = reply.send(Ok(()));
            }
            Command::SendQueuedNow { message_id, reply } => {
                let _ = reply.send(self.send_queued_now(message_id).await);
            }
            Command::ReorderQueued {
                expected_order,
                order,
                reply,
            } => {
                let chat_id = self.chat_id.clone();
                let sending: Vec<_> = self
                    .direct
                    .iter()
                    .map(|(input, _)| input.id.clone())
                    .collect();
                let result = self.write(|core| {
                    core.reorder_queued_message(&chat_id, &expected_order, &order, &sending)
                });
                let _ = reply.send(result.map_err(Into::into));
            }
            Command::PrepareQueueEdit { message_id, reply } => {
                let draft = self.prepare_queue_edit(&message_id);
                let prepared = draft.is_ok();
                if reply.send(draft).is_ok() && prepared {
                    self.prepared_queue_edits.insert(message_id);
                }
            }
            Command::ConfirmQueueEdit {
                message_id,
                transfer_id,
                reply,
            } => {
                let _ = reply.send(self.confirm_queue_edit(&message_id, &transfer_id));
            }
            Command::Respond {
                interaction_id,
                answer,
                reply,
            } => self.respond(interaction_id, answer, reply),
            Command::Resume { mode, reply } => self.resume(mode, reply).await,
            Command::Resend { message_id, reply } => {
                let _ = reply.send(self.request_resend(message_id).await);
            }
            Command::Trash(reply) => {
                let chat = self.chat_id.clone();
                let result = async {
                    self.write(|core| core.set_chat_trashed(&chat, true))?;
                    let unconfirmed = self.stop_runtime(StopReason::Trashed).await;
                    // Retention already committed. A pending history save has its
                    // own status and must not change the result of moving to Trash.
                    if self.saving() {
                        let _ = self.wait_for_save_bounded().await;
                    }
                    Ok(unconfirmed)
                }
                .await;
                let _ = reply.send(result);
            }
            Command::ChangeSetting {
                setting,
                value,
                reply,
            } => {
                let before = (
                    self.recorded_settings.clone(),
                    self.start_settings.permission.clone(),
                );
                let state = self.change_setting(setting, value);
                let result = async {
                    if self.runtime.is_none()
                        && state == SettingChangeState::Held
                        && !self.deferred.is_empty()
                    {
                        // An idle permission pick should survive a restart before
                        // the person sends the next message. A busy journal keeps
                        // it held: the admission retry saves it without another pick.
                        if let Ok(Err(error)) =
                            timeout(CLOSE_TIMEOUT, self.wait_for_admission()).await
                        {
                            // The journal refused the pick after staging it: it was
                            // never saved, so the Chat keeps showing the mode it had.
                            (self.recorded_settings, self.start_settings.permission) = before;
                            return Err(error);
                        }
                    }
                    Ok(state)
                }
                .await;
                let _ = reply.send(result);
            }
            Command::StartWith(settings) => self.start_settings = settings,
            Command::PrepareFirstSend { settings, reply } => {
                self.prepare_first_send(settings, reply).await;
            }
            Command::LinksChanged => self.refresh_context(ContextRefreshScope::NextTurn),
            // Views read the Chat again even when no record changed: what they show
            // can depend on the folder too, such as its branch.
            Command::Changed => self.last_live = None,
            Command::Shutdown(..) => {}
        }
    }

    /// Refuses a value the harness did not offer, holds a change while a turn runs and
    /// otherwise sends it now.
    fn change_setting(&mut self, setting: SettingKey, value: String) -> SettingChangeState {
        let busy = self.active.is_some()
            || self.dispatching.is_some()
            || self.unconfirmed_start.is_some()
            || self.setting_on_its_way();
        let Some(runtime) = &mut self.runtime else {
            return self.pick_for_next_session(setting, value);
        };
        let state = match runtime.settings.as_ref().and_then(|s| s.get(setting)) {
            None => SettingChangeState::Done(SettingOutcome::Unsupported),
            Some(reported) => match reported.refusal(&value) {
                Some(reason) => SettingChangeState::Done(SettingOutcome::Refused { reason }),
                None if busy => SettingChangeState::Held,
                None => SettingChangeState::Sent,
            },
        };
        // A change still on its way stays tracked until the harness answers it, whatever
        // is asked meanwhile: nothing is dispatched before then (`setting_on_its_way`).
        runtime
            .setting_changes
            .retain(|change| change.setting != setting || change.state == SettingChangeState::Sent);
        runtime.setting_changes.push(LiveSettingChange {
            setting,
            value: value.clone(),
            state: state.clone(),
        });
        if state == SettingChangeState::Sent {
            self.send_setting(setting, value);
        }
        state
    }

    /// With no session running, the permission can still be chosen: the next session,
    /// new or resumed, opens with it. Held until then, so the trigger shows it as the
    /// mode the next message runs in.
    fn pick_for_next_session(&mut self, setting: SettingKey, value: String) -> SettingChangeState {
        let refused = |reason: &str| {
            SettingChangeState::Done(SettingOutcome::Refused {
                reason: reason.to_owned(),
            })
        };
        let shown = self.settings_before_session();
        let Some(offered) = shown.as_ref().and_then(|shown| shown.get(setting)) else {
            return refused(if self.opening.is_some() {
                "the session is starting"
            } else {
                "no session is running"
            });
        };
        if let Some(reason) = offered.refusal(&value) {
            return SettingChangeState::Done(SettingOutcome::Refused { reason });
        }
        match setting {
            // The shown mode must be the one the Chat reopens in.
            SettingKey::Permission if self.record_permission(&value).is_err() => {
                return refused("the change could not be saved");
            }
            SettingKey::Permission => self.start_settings.permission = Some(value),
            // Only the permission is shown before a session.
            SettingKey::Model | SettingKey::Effort => return refused("no session is running"),
        }
        SettingChangeState::Held
    }

    /// Saves `value` with the Chat as the permission its next session opens with, as
    /// soon as the change is accepted, ordered with the Harness's settings reports.
    fn record_permission(&mut self, value: &str) -> Result<(), HostError> {
        let Some(updated) = self.adapter.as_ref().and_then(|adapter| {
            adapter.record_permission(self.recorded_settings.as_deref(), value)
        }) else {
            return Ok(());
        };
        // A permission restart can retry after its choice was already accepted.
        if self.recorded_settings.as_deref() == Some(updated.as_str()) {
            return Ok(());
        }
        self.record_effective_settings(updated)
            .map_err(HostError::StorageFailed)
    }

    fn record_effective_settings(&mut self, settings: String) -> Result<(), String> {
        self.stage_observations(vec![ChatObservation::EffectiveSettings {
            settings: settings.clone(),
        }])?;
        self.recorded_settings = Some(settings);
        Ok(())
    }

    /// The settings shown while no session runs or opens: the permission its next
    /// session starts with, as the adapter reads the pick and the Chat's record. An
    /// Automation's agent shows none: its settings are the agent's.
    fn settings_before_session(&self) -> Option<HarnessSettings> {
        if self.unattended.is_some() || self.opening.is_some() || self.runtime.is_some() {
            return None;
        }
        let permission = self.adapter.as_ref()?.permission_before_session(
            self.recorded_settings.as_deref(),
            self.start_settings.permission.as_deref(),
        )?;
        Some(HarnessSettings {
            model: None,
            effort: None,
            permission: Some(permission),
        })
    }

    fn send_setting(&self, setting: SettingKey, value: String) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let (handle, done, generation) = (
            runtime.handle.clone(),
            self.done.clone(),
            runtime.generation,
        );
        tokio::spawn(async move {
            let change = SettingChange {
                generation,
                setting,
                value: value.clone(),
            };
            let outcome = timeout(HARNESS_CALL_TIMEOUT, handle.change_setting(change))
                .await
                .unwrap_or(SettingOutcome::Unconfirmed);
            let _ = done.send(Done::SettingChanged {
                generation,
                setting,
                value,
                outcome,
            });
        });
    }

    /// Sends the changes held during a turn once no turn runs or is starting.
    fn send_held_settings(&mut self) {
        if self.active.is_some()
            || self.dispatching.is_some()
            || self.unconfirmed_start.is_some()
            || self.setting_on_its_way()
        {
            return;
        }
        let change = self.runtime.as_mut().and_then(|runtime| {
            runtime
                .setting_changes
                .iter_mut()
                .find(|change| change.state == SettingChangeState::Held)
        });
        if let Some(change) = change {
            change.state = SettingChangeState::Sent;
            let (setting, value) = (change.setting, change.value.clone());
            self.send_setting(setting, value);
        }
    }

    /// Reads the ticketd context again for the live session. Without one there is nothing
    /// to tell: the next session reads the context when it opens.
    fn refresh_context(&mut self, mut scope: ContextRefreshScope) {
        let Some(source) = self.context.clone() else {
            return;
        };
        if let Some(opening) = &mut self.opening {
            if opening.context_changed != Some(ContextRefreshScope::NextTurn) {
                opening.context_changed = Some(scope);
            }
            return;
        }
        let Some(runtime) = &self.runtime else {
            return;
        };
        let generation = runtime.generation;
        let retrying = match self.refreshing {
            Some(ContextRefresh::RetryAt {
                at,
                armed,
                scope: previous,
            }) => {
                if previous == ContextRefreshScope::NextTurn {
                    scope = previous;
                }
                if at > Instant::now() {
                    self.refreshing = Some(ContextRefresh::RetryAt { at, armed, scope });
                    return;
                }
                true
            }
            Some(ContextRefresh::Reading {
                retrying,
                scope: previous,
                ..
            }) => {
                if previous == ContextRefreshScope::NextTurn {
                    scope = previous;
                }
                retrying
            }
            None => false,
        };
        let request = Uuid::new_v4();
        self.refreshing = Some(ContextRefresh::Reading {
            request,
            retrying,
            scope,
        });
        let (done, chat_id, open) = (
            self.done.clone(),
            self.chat_id.clone(),
            self.open_workspace.clone(),
        );
        tokio::spawn(async move {
            let (silent_link_seq, context) = tokio::task::spawn_blocking(move || {
                // Capture the causal sequence before asking the CLI for the context.
                let silent_link_seq = open()
                    .and_then(|core| core.chat_silent_link_change_seq(&chat_id))
                    .ok();
                drop(open);
                (silent_link_seq, source(&chat_id))
            })
            .await
            .unwrap_or_else(|error| (None, Err(error.to_string())));
            let _ = done.send(Done::Context {
                generation,
                request,
                silent_link_seq,
                context,
            });
        });
    }

    fn context_retry_at(&self) -> Option<Instant> {
        match self.refreshing {
            Some(ContextRefresh::RetryAt { at, armed, scope })
                if armed || scope == ContextRefreshScope::NextTurn =>
            {
                Some(at)
            }
            _ => None,
        }
    }

    fn context_read_failed(&mut self, error: String, retrying: bool, scope: ContextRefreshScope) {
        if !retrying {
            self.notice(format!(
                "ticketd could not read this Chat's changed links, so the session was not told about them: {error}"
            ));
        }
        self.schedule_context_retry(scope);
    }

    fn schedule_context_retry(&mut self, scope: ContextRefreshScope) {
        self.refreshing = Some(ContextRefresh::RetryAt {
            at: Instant::now() + LINK_CONTEXT_RETRY,
            armed: false,
            scope,
        });
    }

    fn arm_context_retry(&mut self) {
        if let Some(ContextRefresh::RetryAt { armed, .. }) = &mut self.refreshing {
            *armed = true;
        }
    }

    fn retry_link_context(&mut self) {
        if self
            .direct
            .iter()
            .any(|(input, _)| input.requires_link_context)
            && let Ok(queue) = self.core(|core| core.chat_queue(&self.chat_id))
        {
            // A pending input may have been withdrawn while the context was unavailable.
            self.direct.retain(|(input, _)| {
                !input.requires_link_context || queue.iter().any(|message| message.id == input.id)
            });
        }
        self.refresh_context(ContextRefreshScope::LinkedInput);
    }

    fn pending_link_context(&self) -> Option<&Arc<str>> {
        self.pending_link_context_transfer()
            .and_then(|transfer| transfer.link_context.as_ref())
    }

    fn pending_link_context_transfer(&self) -> Option<&ContextTransfer> {
        self.pending_contexts
            .iter()
            .rev()
            .find(|transfer| transfer.link_context.is_some())
    }

    /// The link context the session was last given or is about to be given.
    fn link_context_given(&self) -> Option<&str> {
        self.session_context
            .as_deref()
            .or_else(|| self.pending_link_context().map(Arc::as_ref))
            .or_else(|| self.runtime.as_ref()?.link_context.as_deref())
    }

    fn set_session_context(&mut self, context: String, silent_link_seq: Option<i64>) {
        let retained = self
            .pending_contexts
            .iter()
            .filter_map(|transfer| transfer.link_context.as_ref())
            .find(|text| text.as_ref() == context)
            .cloned();
        self.session_context = Some(retained.unwrap_or_else(|| Arc::from(context)));
        self.session_context_silent_link_seq = silent_link_seq;
    }

    fn attach(
        &mut self,
        start: Option<i64>,
        load_earlier: bool,
    ) -> Result<(ChatView, Subscription), HostError> {
        // Flush streamed text into the new view's snapshot and let the existing
        // views catch up before reading it.
        self.record(Vec::new());
        self.publish();
        let chat = self.chat_id.clone();
        let (committed, workspace_waiting) = {
            let report = self.confirmations.borrow();
            (report.committed, report.waiting_for_workspace)
        };
        let cached = if workspace_waiting && !load_earlier {
            self.cached_snapshot(start)?
        } else {
            None
        };
        let mut snapshot = if let Some(snapshot) = cached {
            snapshot
        } else {
            match self
                .core(|core| core.chat_history_window(&chat, SNAPSHOT_ITEMS, start, load_earlier))
            {
                Ok(snapshot) => {
                    // A commit may have landed after publish. Existing views still
                    // need its change records, even if this snapshot includes them.
                    if self.subscribers.is_empty() {
                        self.preview.retire_committed(
                            committed,
                            |id| self.interactions.contains_key(id),
                            None,
                        );
                        self.cursor = snapshot.sequence;
                    }
                    self.attached_history = Some(AttachedHistory::new(snapshot.clone()));
                    snapshot
                }
                Err(error)
                    if error.kind() == FailureKind::WorkspaceLocked
                        && !load_earlier
                        && (self.runtime.is_some() || self.saving()) =>
                {
                    self.cached_snapshot(start)?.ok_or(error)?
                }
                Err(error) => return Err(error.into()),
            }
        };
        self.preview.overlay(
            &mut snapshot,
            self.deferred.iter().map(|deferred| &deferred.batch),
        );
        if !load_earlier {
            self.restore_streaming_responses(&mut snapshot);
        }
        let (publisher, subscription) = subscription::channel();
        let live = self.live();
        self.publish_live(live.clone());
        self.subscribers.push(AttachedView {
            publisher,
            preview_through: self.accepted,
            changes_through: snapshot.sequence,
        });
        Ok((ChatView { snapshot, live }, subscription))
    }

    fn cached_snapshot(
        &self,
        start: Option<i64>,
    ) -> Result<Option<ticketd_core::ChatSnapshot>, HostError> {
        if let Some(snapshot) = self
            .attached_history
            .as_ref()
            .and_then(|history| history.window(start))
            && self
                .lifecycle
                .serves_workspace_generation(self.workspace_generation)
            && !self.persistence.needs_rebind()?
        {
            return Ok(Some(snapshot));
        }
        Ok(None)
    }

    fn restore_streaming_responses(&self, snapshot: &mut ticketd_core::ChatSnapshot) {
        if !snapshot.earlier || self.storage_failed.is_some() {
            return;
        }
        // The latest page can leave an active response behind. Keep its full live
        // prefix without changing the first visible position used to page backward.
        let position = snapshot
            .items
            .first()
            .map_or(snapshot.sequence, ChatItem::position);
        let missing = self
            .text
            .iter()
            .filter(|buffer| {
                buffer.saved > 0 && !snapshot.items.iter().any(|item| {
                matches!(item, ChatItem::Message(message) if message.id == buffer.message_id)
            })
            })
            .map(|buffer| {
                ChatItem::Message(assistant_message(
                    position,
                    &buffer.message_id,
                    Some(buffer.turn_id.clone()),
                    ChatOwner::Main,
                    &buffer.text[..buffer.saved],
                    false,
                ))
            })
            .collect::<Vec<_>>();
        snapshot.items.splice(..0, missing);
    }

    fn send(
        &mut self,
        command_id: Option<&str>,
        text: &str,
        mode: SendMode,
        attachments: &[ChatAttachmentContent],
        change: Option<&ChatInputChange>,
    ) -> Result<ChatInputReceipt, HostError> {
        let chat = self.chat_id.clone();
        // A lost reply can arrive after queue eligibility changed. Repeating an
        // already saved edit returns its receipt without dispatching it again.
        if change.is_some()
            && let Some(command_id) = command_id
            && let Some(saved) = self.core(|core| {
                core.replay_chat_input_with_change(command_id, &chat, text, attachments, change)
            })?
        {
            return Ok(saved);
        }
        self.recover_storage()?;
        let has_images = attachments.iter().any(ChatAttachmentContent::is_image);
        let can_steer = self.active.is_some()
            && self.steering().is_some()
            && !(has_images && self.images_refused(true));
        if !attachments.is_empty() {
            let model_changing = self.pending_setting(SettingKey::Model).is_some();
            let mut refusal = self.attachment_refusal(attachments);
            if refusal.is_none()
                && has_images
                && self.images_refused(false)
                && !model_changing
                && (mode != SendMode::Auto
                    || !can_steer
                    || self.linked_input_waits_for_new_turn(change)?)
            {
                refusal = Some(Refusal::ImageInputUnsupported);
            }
            if let Some(refusal) = refusal {
                if change.is_none()
                    && let Some(command_id) = command_id
                    && let Some(saved) = self.core(|core| {
                        core.replay_chat_input_replacing(command_id, &chat, text, attachments, &[])
                    })?
                {
                    return Ok(saved);
                }
                return Err(refusal.attachment_error().into());
            }
        }
        let (receipt, linked) = self.write_user_input(|core| {
            core.save_chat_input_with_change(command_id, &chat, text, attachments, change)
        })?;
        if linked {
            self.refresh_context(ContextRefreshScope::LinkedInput);
        }
        if mode == SendMode::Auto
            && let Some(message) = &receipt.message
        {
            // A command starts a turn of its own: during a turn it waits in the queue.
            let steers = can_steer && !is_slash_command(&message.text);
            self.schedule_saved(message, self.active.is_none() || steers);
        }
        Ok(receipt)
    }

    fn can_schedule_saved(&self, message: &ChatMessage) -> bool {
        !self.lifecycle.has_retired_permission_runtime(&self.chat_id)
            && message.queued
            && !message.editing
            && !self.prepared_queue_edits.contains(&message.id)
            && !self.is_sending(&message.id)
    }

    fn pending_input(&self, message: &ChatMessage) -> PendingInput {
        PendingInput {
            id: message.id.clone(),
            requires_link_context: message.requires_link_context && self.context.is_some(),
            slash_command: is_slash_command(&message.text),
        }
    }

    fn is_sending(&self, message_id: &str) -> bool {
        self.direct.iter().any(|(input, _)| input.id == message_id)
    }

    fn waits_for_new_turn(&self, input: &PendingInput, intent: DirectSend) -> bool {
        intent == DirectSend::AfterTurn
            || (intent == DirectSend::Auto && input.slash_command)
            || (input.requires_link_context && self.context_pending())
    }

    fn context_pending(&self) -> bool {
        self.refreshing.is_some()
            || self.session_context.is_some()
            || self.pending_link_context().is_some()
    }

    /// A new link schedules a refresh. An existing link or the held input's
    /// context requirement only prevents a steer while that context is pending.
    fn linked_input_waits_for_new_turn(
        &self,
        change: Option<&ChatInputChange>,
    ) -> Result<bool, Error> {
        let Some(change) = change.filter(|_| self.context.is_some()) else {
            return Ok(false);
        };
        let (links, replaces) = match change {
            ChatInputChange::Link(links) => (links.as_slice(), &[][..]),
            ChatInputChange::Edit(edit) => (edit.links.as_slice(), edit.replaces.as_slice()),
        };
        let pending = self.context_pending();
        self.core(|core| {
            if !links.is_empty() {
                let chat = core.chat(&self.chat_id)?;
                if pending || links.iter().any(|link| !chat.links.contains(link)) {
                    return Ok(true);
                }
            }
            if pending {
                for original in replaces {
                    if core.chat_input_requires_link_context(&self.chat_id, original)? {
                        return Ok(true);
                    }
                }
            }
            Ok(false)
        })
    }

    fn schedule_saved(&mut self, message: &ChatMessage, immediate: bool) {
        if immediate && self.can_schedule_saved(message) {
            if self.active.is_none() && self.older_input_waits(&message.id) {
                // Older input waits in a queue that is not paused: this goes after
                // it, and the queue runs.
                self.queue_start = Some(QueueStart::Person);
            } else {
                let input = self.pending_input(message);
                self.direct.push_back((input, DirectSend::Auto));
            }
        }
    }

    /// Returns false while a saved takeover reply still needs its queue order read.
    fn schedule_takeover_reply(&mut self) -> bool {
        let Some(saved) = &self.saved_reply else {
            return true;
        };
        let chat_id = &self.chat_id;
        match self.core(|core| {
            let chat = core.chat(chat_id)?;
            Ok((chat.trashed, chat.queue_paused, core.chat_queue(chat_id)?))
        }) {
            Ok((trashed, paused, queue)) => {
                if !trashed
                    && self.active.is_none()
                    && let Some(message) = queue.iter().find(|message| message.id == *saved)
                    && self.can_schedule_saved(message)
                {
                    let input = self.pending_input(message);
                    if input.requires_link_context {
                        self.refresh_context(ContextRefreshScope::LinkedInput);
                    }
                    if !paused
                        && queue
                            .iter()
                            .find(|row| !row.editing)
                            .is_some_and(|first| first.id != message.id)
                    {
                        self.queue_start = Some(QueueStart::Person);
                    } else {
                        self.direct.push_front((input, DirectSend::Auto));
                    }
                }
                self.saved_reply = None;
                true
            }
            Err(error) if is_refusal(&error) => {
                self.saved_reply = None;
                true
            }
            Err(_) => {
                self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                false
            }
        }
    }

    fn attachment_refusal(&self, attachments: &[ChatAttachmentContent]) -> Option<Refusal> {
        if attachments.is_empty() {
            return None;
        }
        self.adapter
            .as_ref()
            .map_or(Some(Refusal::Unsupported), |adapter| {
                adapter.attachment_refusal(attachments)
            })
    }

    fn images_refused(&self, steering: bool) -> bool {
        self.runtime.as_ref().and_then(|runtime| {
            if steering {
                runtime.handle.supports_steer_image_input()
            } else {
                runtime.handle.supports_image_input()
            }
        }) == Some(false)
    }

    /// Clears a storage error once the supervisor can read ownership or reconcile a lost runtime.
    fn recover_storage(&mut self) -> Result<(), HostError> {
        if self.storage_failed.is_none() {
            if matches!(self.problem, Some(ChatProblem::StorageFailed { .. })) {
                // The ownership read failed before submission and left the runtime intact.
                self.core(|core| match &self.unattended {
                    Some(unattended) => core
                        .automation_chat_owned_by_run(&self.chat_id, &unattended.settings.run_id)
                        .map(|_| ()),
                    None => core.chat(&self.chat_id).map(|_| ()),
                })
                .map_err(|error| HostError::StorageFailed(error.to_string()))?;
                self.problem = None;
            }
            return Ok(());
        }
        if self.saving() {
            return Err(HostError::StorageFailed(
                self.storage_failed.clone().unwrap_or_default(),
            ));
        }
        self.storage_failed = None;
        let has_observed_ending = self.pending_ending.is_some();
        self.settle_observed_ending()?;
        self.settle_stop_pause()?;
        if self.pending_runtime_loss.is_some() {
            self.settle_runtime_loss()?;
        } else if !has_observed_ending {
            let ending = TurnEnding::StoppedByTicketd(StopReason::StorageFailed);
            self.core(|core| {
                core.mark_chat_contact_lost(
                    Some(&self.chat_id),
                    &ending.detail().unwrap_or_default(),
                    &ending.key(),
                )?;
                Ok(())
            })
            .inspect_err(|error| self.mark_storage_failed(error))
            .map_err(|error| HostError::StorageFailed(error.to_string()))?;
        }
        if !matches!(self.problem, Some(ChatProblem::CleanupUnconfirmed { .. })) {
            self.problem = None;
        }
        Ok(())
    }

    async fn recover_pending_storage(&mut self) -> Result<(), HostError> {
        if self.storage_failed.is_none() {
            if self.confirmations.borrow().failure.is_some() {
                // Another Chat's entry stopped the shared drain. Restart it from
                // that entry so this Chat's next save is not queued behind it.
                self.persistence.retry();
            }
            self.persistence
                .retry_admission()
                .map_err(HostError::StorageFailed)?;
            return self.recover_storage();
        }
        if self.awaiting_confirmation() {
            if self.confirmations.borrow().failure.is_some() {
                self.persistence.retry();
            }
            let saved = timeout(CLOSE_TIMEOUT, self.wait_for_confirmation()).await;
            if matches!(saved, Ok(Err(_))) && self.awaiting_confirmation() {
                // The drain may have reported failure just as storage returned.
                self.persistence.retry();
                timeout(CLOSE_TIMEOUT, self.wait_for_confirmation())
                    .await
                    .map_err(|_| HostError::Working)??;
            }
        }
        self.persistence
            .retry_admission()
            .map_err(HostError::StorageFailed)?;
        if !self.deferred.is_empty() {
            // Settle the retained prefix before the recovery records that follow it.
            timeout(CLOSE_TIMEOUT, async {
                self.wait_for_admission().await?;
                self.wait_for_confirmation().await
            })
            .await
            .map_err(|_| HostError::Working)??;
        }
        self.recover_storage()?;
        if self.saving() {
            self.wait_for_save_bounded().await?;
        }
        Ok(())
    }

    async fn resume_queue(&mut self) -> Result<(), HostError> {
        self.recover_pending_storage().await?;
        self.confirm_permission_restart_cleanup().await?;
        if !self.deferred.is_empty() {
            return Err(HostError::Working);
        }
        if self.saving() && self.queue_paused {
            if !matches!(
                self.problem,
                Some(ChatProblem::OpenFailed {
                    native_resume: true,
                    ..
                })
            ) || self.runtime.is_some()
            {
                return Err(HostError::Working);
            }
            // Resume is already available after a failed native reopen. Save its
            // pause before applying the person's newer request to run the queue.
            self.wait_for_save_bounded().await?;
        }
        let chat = self.chat_id.clone();
        self.write(|core| core.set_chat_queue_paused(&chat, false))?;
        self.prepared_queue_edits.clear();
        // The person asked for the queue to run: it opens a session when none is live.
        self.queue_start = Some(QueueStart::Person);
        if matches!(self.problem, Some(ChatProblem::DispatchRefused { .. })) {
            self.problem = None;
        }
        Ok(())
    }

    /// Sends one queued input now: it steers the turn in progress or starts one. Only
    /// that input goes; a paused queue stays paused. Refused while a turn runs that
    /// cannot be steered, since the input could only wait in the queue where it is.
    async fn send_queued_now(&mut self, message_id: String) -> Result<(), HostError> {
        if let Some(detail) = &self.storage_failed {
            return Err(HostError::StorageFailed(detail.clone()));
        }
        if self.active.is_some() && self.steering().is_none() {
            return Err(HostError::Working);
        }
        let chat = self.chat_id.clone();
        let queued = self
            .core(|core| core.chat_queue(&chat))?
            .into_iter()
            .find(|message| message.id == message_id && !message.editing)
            .ok_or_else(|| Error::Chat("this input is not in the queue".to_owned()))?;
        if self.active.is_some()
            && self.images_refused(true)
            && queued
                .attachments
                .iter()
                .any(|file| file.media_type.starts_with("image/"))
        {
            return Err(Refusal::ImageInputUnsupported.attachment_error().into());
        }
        if self.active.is_some() {
            let reason = if is_slash_command(&queued.text) {
                Some("a command starts a turn of its own")
            } else if queued.requires_link_context
                && self.context.is_some()
                && self.context_pending()
            {
                Some("it links records the agent has not been given yet")
            } else {
                None
            };
            if let Some(reason) = reason {
                // Nothing is written mid-turn. The input stays on its queue card, and the
                // person's "send now" is kept for the next turn, which it starts alone.
                let words = notice_excerpt(&queued.text);
                self.notice(format!(
                    "refused_steer: \"{words}\" was not sent into the running turn because \
                     {reason}. It stays queued and goes as a new turn after this one."
                ));
                let input = self.pending_input(&queued);
                match self
                    .direct
                    .iter_mut()
                    .find(|(pending, _)| pending.id == message_id)
                {
                    Some((_, intent)) => *intent = DirectSend::AfterTurn,
                    None => self.direct.push_back((input, DirectSend::AfterTurn)),
                }
                return Ok(());
            }
        }
        self.confirm_permission_restart_cleanup().await?;
        self.prepared_queue_edits.remove(&message_id);
        let input = self.pending_input(&queued);
        match self
            .direct
            .iter_mut()
            .find(|(pending, _)| pending.id == message_id)
        {
            Some((_, intent @ DirectSend::Auto)) => *intent = DirectSend::SendNow,
            Some(_) => {}
            None => self.direct.push_back((input, DirectSend::SendNow)),
        }
        Ok(())
    }

    fn prepare_queue_edit(
        &self,
        message_id: &str,
    ) -> Result<(String, Vec<ChatAttachmentContent>), HostError> {
        if self.is_sending(message_id) {
            return Err(HostError::Working);
        }
        let chat = self.chat_id.clone();
        self.core(|core| {
            core.read(|core| {
                let message = core
                    .chat_queue(&chat)?
                    .into_iter()
                    .find(|message| message.id == message_id)
                    .ok_or_else(|| Error::Chat("this input is not in the queue".to_owned()))?;
                let attachments = core.chat_message_attachment_contents(&chat, message_id)?;
                Ok((message.text, attachments))
            })
        })
        .map_err(Into::into)
    }

    fn confirm_queue_edit(
        &mut self,
        message_id: &str,
        transfer_id: &str,
    ) -> Result<bool, HostError> {
        if self.is_sending(message_id) {
            return Ok(false);
        }
        let chat = self.chat_id.clone();
        let held =
            self.write(|core| core.confirm_chat_queue_edit(&chat, message_id, transfer_id))?;
        self.prepared_queue_edits.remove(message_id);
        Ok(held)
    }

    /// Whether the queue, not paused, holds input saved before `message_id`.
    fn older_input_waits(&self, message_id: &str) -> bool {
        let chat = self.chat_id.clone();
        self.core(|core| {
            Ok(!core.chat(&chat)?.queue_paused
                && core
                    .chat_queue(&chat)?
                    .iter()
                    .find(|message| !message.editing)
                    .is_some_and(|first| first.id != message_id))
        })
        // Unreadable now: sent directly, as before; the dispatch reads storage again.
        .unwrap_or(false)
    }

    /// Whether Stop finds the Chat working at rest: no turn, no input on its way, no
    /// session opening and nothing unsent in its queue. The remaining work is with
    /// sub-agents, a wake, or a previous Stop's cleanup.
    fn stop_finds_it_working_at_rest(&self) -> bool {
        let chat = self.chat_id.clone();
        (!self.sub_agents.is_empty()
            || !self.background_tasks.is_empty()
            || self.has_pending_sub_agent_start()
            || self.lifecycle.has_retired_permission_runtime(&self.chat_id)
            || self.wake_after.is_some()
            || self.wake_until.is_some())
            && self.active.is_none()
            && self.unconfirmed_start.is_none()
            && self.dispatching.is_none()
            && self.opening.is_none()
            && self.direct.is_empty()
            && self.resend.is_none()
            && self
                .core(|core| Ok(core.chat_queue(&chat)?.is_empty()))
                // Unreadable: not known to be at rest, so Stop pauses as it always did.
                .unwrap_or(false)
    }

    async fn stop_requested(&mut self) -> Result<(), HostError> {
        let paused = self.request_stop();
        let stopped = self.stop_sub_agents_or_pending_start().await;
        paused.and(stopped)
    }

    /// Stop pauses the queue first, so nothing unsent is dispatched whatever the
    /// harness then does, and keeps all unsent input. Where only sub-agents work there is
    /// nothing to hold back, and the pause would outlive the Stop: with no turn to end, no
    /// later wake or message would be dispatched, and the Chat would read as working.
    fn request_stop(&mut self) -> Result<(), HostError> {
        let paused = if self.stop_finds_it_working_at_rest() {
            Ok(())
        } else {
            self.stage_stop_pause()
        };
        self.clear_direct();
        self.resend = None;
        // Nothing is to be told to the main agent after a Stop.
        self.unreported.clear();
        // Nor what an input on its way carries: it is not told if that input is rejected.
        if let Some(dispatch) = self.dispatching.as_mut() {
            dispatch.finished.clear();
        }
        self.wake_after = None;
        if self.has_pending_sub_agent_start() {
            // The child turn may still be unknown when we ask the harness to interrupt.
            // The Stop handler will confirm process exit.
            self.stop = Some(StopState::Requested);
        } else if self.active.is_some() {
            self.interrupt();
        } else if self.unconfirmed_start.is_some()
            || self.dispatching.as_ref().is_some_and(|d| d.starts_turn)
        {
            // The input may already be with the harness: interrupt its turn once known.
            self.stop_when_turn_known = true;
            self.stop = Some(StopState::Requested);
            self.stop_deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
        }
        // With no turn running, `stop_sub_agents_or_pending_start` stops what runs on its own.
        paused.map_err(HostError::StorageFailed)
    }

    /// Whether a frame of a sub-agent names a run that sorts before the one it is in: the
    /// harness orders a task's run IDs by when they opened, and the Chat's history already
    /// drops such a frame.
    /// Adds the name the harness gives the model a sub-agent reported (`model_name`), from
    /// the models this session lists: once ticketd restarted nothing lists them, and the
    /// screens still name the model by it.
    fn name_the_model(&self, native: &mut serde_json::Value) {
        let Some(model) = native.get("model").and_then(serde_json::Value::as_str) else {
            return;
        };
        let Some(model_setting) = self
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.settings.as_ref())
            .and_then(|settings| settings.model.as_ref())
        else {
            return;
        };
        if let Some(name) = crate::model_display_name(model, &model_setting.options) {
            native["model_name"] = serde_json::Value::String(name);
        }
    }

    fn late_sub_agent_run(&self, native: &str, run: &Option<String>) -> bool {
        matches!(
            (self.sub_agent_runs.get(native), run),
            (Some(current), Some(run)) if run < current
        )
    }

    /// A sub-agent run ended. When it was the last, and no turn runs, the main agent is
    /// expected to resume by itself, and the Chat stays working until it does.
    fn sub_agent_ended(&mut self, native: &str, outcome: &SubAgentOutcome) {
        self.sub_agents.remove(native);
        if self.wakes_main_agent_for_sub_agents() {
            // This harness never resumes the main agent by itself, and it files a child's
            // completion under the turn that started it: only that turn sees the finish.
            // A direct sub-agent that finished in any other turn, or with none running, is
            // told to the main agent in one message once no turn runs, a moment from now
            // (the same message covers those that finish meanwhile). A nested one is its
            // parent's business.
            let note = self.sub_agent_notes.get(native);
            let direct = note.is_none_or(|note| note.parent.is_none());
            let seen_by_its_turn = self.active.as_ref().is_some_and(|active| {
                note.and_then(|note| note.spawned_in.as_deref()) == Some(active.turn_id.as_str())
            });
            if direct
                && self.unattended.is_none()
                && !seen_by_its_turn
                && matches!(
                    outcome,
                    SubAgentOutcome::Completed | SubAgentOutcome::Failed
                )
            {
                let finished = Finished {
                    native: native.to_owned(),
                    failed: *outcome == SubAgentOutcome::Failed,
                };
                self.unreported.retain(|one| one.native != native);
                self.unreported.push(finished);
                self.wake_after
                    .get_or_insert_with(|| Instant::now() + WAKE_SETTLE);
            }
            return;
        }
        if self.active.is_none()
            && self.sub_agents.is_empty()
            && matches!(
                outcome,
                SubAgentOutcome::Completed | SubAgentOutcome::Failed
            )
        {
            self.wake_until = Some(Instant::now() + WAKE_GRACE);
        }
    }

    /// The requests a sub-agent asked that nobody answered end with it: the harness says
    /// so when it can, and this covers the one that does not. `None` is every sub-agent's.
    /// Returns what to record.
    fn withdraw_asked_by(&mut self, native: Option<&str>) -> Vec<ChatObservation> {
        let gone: Vec<String> = self
            .interactions
            .iter()
            .filter(|(_, live)| match (&live.owner, native) {
                (ChatOwner::Main, _) => false,
                (ChatOwner::SubAgent { .. }, None) => true,
                (ChatOwner::SubAgent { native_id }, Some(native)) => native_id == native,
            })
            // An answer on its way settles the request as answered, whichever ends first.
            .filter(|(_, live)| live.answering.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        gone.into_iter()
            .map(|interaction_id| {
                self.interactions.remove(&interaction_id);
                ChatObservation::InteractionResolved {
                    interaction_id,
                    state: ChatInteractionState::Expired,
                    response: None,
                }
            })
            .collect()
    }

    /// The harness never resumes the main agent when a sub-agent finishes (Codex), so
    /// ticketd does.
    fn wakes_main_agent_for_sub_agents(&self) -> bool {
        self.adapter
            .as_ref()
            .is_some_and(|adapter| adapter.harness().sub_agents.wake)
    }

    /// What a sub-agent is called in what ticketd says to the main agent.
    fn title_of(&self, native: &str) -> String {
        self.sub_agent_notes
            .get(native)
            .map_or("Sub-agent", |note| note.title.as_str())
            .to_owned()
    }

    /// Sends the main agent the one message that tells it which sub-agents finished, when
    /// there are some, a moment has passed and nothing else is going on. The person's
    /// own input is always sent first (it carries the same news), so this runs only when
    /// the pump found none.
    fn wake_if_due(&mut self, chat: &Chat) {
        let due = self.wake_after.is_some_and(|at| at <= Instant::now());
        if !due
            || self.unreported.is_empty()
            || chat.queue_paused
            || self.unattended.is_some()
            || self.shutting_down
            || self.active.is_some()
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some()
            || self.wake_sent.is_some()
            || self.problem.is_some()
            || self.stop.is_some()
            || !self.direct.is_empty()
            || self.resend.is_some()
            || !self.wakes_main_agent_for_sub_agents()
        {
            return;
        }
        let Some(runtime) = &self.runtime else {
            return;
        };
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        let finished = std::mem::take(&mut self.unreported);
        self.wake_after = None;
        self.wakes += 1;
        let attempt = format!("wake-{}", self.wakes);
        let text = self.wake_text(&finished);
        self.wake_sent = Some(
            finished
                .first()
                .map(|finished| NativeSubAgentId::new(&finished.native)),
        );
        self.dispatching = Some(Dispatch {
            attempt: attempt.clone(),
            generation,
            starts_turn: true,
            early_rejection: None,
            preamble: None,
            finished: Vec::new(),
        });
        let submission = Submission {
            submission: SubmissionId(attempt),
            generation,
            kind: SubmissionKind::StartTurn,
            text,
            attachments: Vec::new(),
        };
        let done = self.done.clone();
        tokio::spawn(async move {
            let attempt_id = submission.submission.0.clone();
            let outcome = timeout(
                HARNESS_CALL_TIMEOUT,
                handle.submit_with_admission(submission, None),
            )
            .await
            .ok();
            let _ = done.send(Done::Dispatched {
                attempt_id,
                outcome,
            });
        });
    }

    /// What ticketd says to wake the main agent: which sub-agents finished, and to go on.
    fn wake_text(&self, finished: &[Finished]) -> String {
        let name = |finished: &Finished| format!("\"{}\"", self.title_of(&finished.native));
        match finished {
            [one] if one.failed => format!("Sub-agent {} failed. Please continue.", name(one)),
            [one] => format!("Sub-agent {} finished. Please continue.", name(one)),
            many => {
                let named: Vec<String> = many
                    .iter()
                    .map(|finished| {
                        if finished.failed {
                            format!("{} (failed)", name(finished))
                        } else {
                            name(finished)
                        }
                    })
                    .collect();
                format!(
                    "Sub-agents finished: {}. Please continue.",
                    named.join(", ")
                )
            }
        }
    }

    /// What goes ahead of the person's message when sub-agents finished since their last:
    /// the news and what each said last, so the message does not need ticketd's own to
    /// follow it.
    fn finished_note(&self, finished: &[Finished]) -> Option<String> {
        if finished.is_empty() {
            return None;
        }
        let mut lines = vec!["Sub-agents finished since your last message:".to_owned()];
        for finished in finished {
            let verb = if finished.failed {
                "failed"
            } else {
                "finished"
            };
            let mut line = format!("- \"{}\" {verb}.", self.title_of(&finished.native));
            let report = self
                .sub_agent_notes
                .get(&finished.native)
                .and_then(|note| note.report.as_deref())
                .map(str::trim)
                .filter(|report| !report.is_empty());
            if let Some(report) = report {
                let cut = report.chars().count() > FINISHED_REPORT_LIMIT;
                let said: String = report.chars().take(FINISHED_REPORT_LIMIT).collect();
                line.push_str(&format!(
                    " Its last message: {said}{}",
                    if cut { "…" } else { "" }
                ));
            }
            lines.push(line);
        }
        Some(lines.join("\n"))
    }

    /// The message that wakes the main agent was not delivered. It is not the person's
    /// message: the queue is left alone, nothing is retried, and the Chat says so.
    fn wake_failed(&mut self, detail: &str) {
        self.wake_sent = None;
        self.notice(format!(
            "ticketd could not wake the main agent after a sub-agent finished: {detail}"
        ));
    }

    /// The wake message's own answers from the adapter. Its turn, when it starts, is the
    /// one turn that is labelled as ticketd's.
    fn on_wake_dispatched(&mut self, attempt: String, current: bool, outcome: DispatchOutcome) {
        match outcome {
            DispatchOutcome::NotSent(refusal) => self.wake_failed(refusal.reason()),
            DispatchOutcome::Rejected { reason } => self.wake_failed(&reason),
            DispatchOutcome::Written => {
                if current && self.active.is_none() && self.wake_sent.is_some() {
                    self.unconfirmed_start = Some(attempt);
                    self.unconfirmed_deadline =
                        Some(Instant::now() + DELIVERY_CONFIRMATION_TIMEOUT);
                }
            }
            DispatchOutcome::Acknowledged { turn } => {
                if current {
                    let mut observations = Vec::new();
                    self.turn(&turn, &mut observations);
                    self.record_if_any(observations);
                }
            }
            // The loss itself is handled as one; nothing of the person's was in flight.
            DispatchOutcome::UnknownAfterLoss => self.wake_sent = None,
        }
    }

    /// Every sub-agent still running was stopped by the person. With `note`, the Chat says
    /// how many were stopped (when no turn is there to say it was stopped).
    fn end_sub_agents_stopped(
        &mut self,
        observations: &mut Vec<ChatObservation>,
        note: Option<usize>,
    ) {
        self.end_sub_agents(observations, note, ChatSubAgentStopper::Person, None);
    }

    /// ticketd is stopping the harness for `why`: every sub-agent still running ends as
    /// stopped by ticketd, with the reason. Quitting is not that: it leaves the sub-agents
    /// as contact lost, which is all anyone knows when ticketd goes away. Nor is a storage
    /// failure, after which nothing more can be written.
    fn end_sub_agents_by_ticketd(&mut self, why: StopReason) {
        if let Some(running) = self.stopping_for_person.take() {
            // The person stopped the Chat, and the harness is now confirmed gone.
            self.end_sub_agents_stopped(&mut Vec::new(), Some(running));
            return;
        }
        if matches!(why, StopReason::Quit | StopReason::StorageFailed) {
            return;
        }
        self.end_sub_agents(
            &mut Vec::new(),
            None,
            ChatSubAgentStopper::Ticketd,
            Some(why.marker().to_owned()),
        );
    }

    fn end_sub_agents(
        &mut self,
        observations: &mut Vec<ChatObservation>,
        note: Option<usize>,
        stopped_by: ChatSubAgentStopper,
        stop_reason: Option<String>,
    ) {
        let mut running: Vec<String> = self.sub_agents.keys().cloned().collect();
        running.sort();
        self.sub_agents.clear();
        observations.extend(self.withdraw_asked_by(None));
        observations.extend(
            running
                .into_iter()
                .map(|native_id| ChatObservation::SubAgentEnded {
                    native_id,
                    native_run_id: None,
                    state: ChatSubAgentState::Stopped,
                    stopped_by: Some(stopped_by),
                    stop_reason: stop_reason.clone(),
                    detail: None,
                }),
        );
        if let Some(count) = note.filter(|count| *count > 0) {
            observations.push(ChatObservation::SubAgentsStopped {
                notice_id: Uuid::new_v4().to_string(),
                count: count as i64,
            });
        }
        let batch = std::mem::take(observations);
        self.record(batch);
    }

    fn refresh_sub_agent_direct_input(&self, sub_agent: NativeSubAgentId) {
        if self.unattended.is_none()
            && self
                .adapter
                .as_ref()
                .is_some_and(|adapter| adapter.harness().sub_agents.direct_message)
            && let Some(runtime) = &self.runtime
        {
            let handle = runtime.handle.clone();
            tokio::spawn(async move {
                let _ = timeout(
                    HARNESS_CALL_TIMEOUT,
                    handle.refresh_sub_agent_direct_input(sub_agent),
                )
                .await;
            });
        }
    }

    /// Saves the input once the current runtime confirms this sub-agent can receive it.
    fn prepare_sub_agent_input(
        &mut self,
        native_id: String,
        text: String,
    ) -> Result<(Arc<dyn HarnessRuntime>, SendSubAgentRequest), HostError> {
        let shared_failure = {
            let report = self.confirmations.borrow();
            report
                .failure
                .clone()
                .or_else(|| report.admission_failure.clone())
        };
        if let Some(detail) = shared_failure {
            return Err(HostError::StorageFailed(detail));
        }
        self.recover_storage()?;
        let unsupported = HostError::SubAgentInputRefused(Refusal::Unsupported);
        if self.unattended.is_some()
            || self.closing
            || self.stop.is_some()
            || !self
                .adapter
                .as_ref()
                .is_some_and(|adapter| adapter.harness().sub_agents.direct_message)
        {
            return Err(unsupported);
        }
        let Some(runtime) = self
            .runtime
            .as_ref()
            .filter(|runtime| runtime.sub_agent_direct_input.contains(&native_id))
        else {
            return Err(unsupported);
        };
        let handle = runtime.handle.clone();
        let generation = runtime.generation;
        let kind = if self.sub_agents.contains_key(&native_id) {
            let run = self
                .sub_agent_runs
                .get(&native_id)
                .ok_or(HostError::SubAgentInputRefused(Refusal::StartUnconfirmed))?;
            SubmissionKind::Steer {
                expected_turn: NativeTurnId::new(run),
            }
        } else if runtime.sub_agent_starts.contains_key(&native_id) {
            return Err(HostError::SubAgentInputRefused(Refusal::StartUnconfirmed));
        } else {
            SubmissionKind::StartTurn
        };
        let intent = match kind {
            SubmissionKind::StartTurn => ChatSubmissionIntent::NewTurn,
            SubmissionKind::Steer { .. } => ChatSubmissionIntent::Steer,
        };
        let submission = SubmissionId(Uuid::new_v4().to_string());
        let chat = self.chat_id.clone();
        self.write(|core| {
            core.begin_chat_sub_agent_input(&chat, &native_id, &submission.0, &text, intent)
        })?;
        if matches!(kind, SubmissionKind::StartTurn)
            && let Some(runtime) = &mut self.runtime
        {
            runtime
                .sub_agent_starts
                .insert(native_id.clone(), submission.clone());
        }
        Ok((
            handle,
            SendSubAgentRequest {
                generation,
                sub_agent: NativeSubAgentId(native_id),
                submission,
                kind,
                text,
            },
        ))
    }

    fn has_pending_sub_agent_start(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|runtime| !runtime.sub_agent_starts.is_empty())
    }

    fn clear_sub_agent_start(&mut self, sub_agent: &NativeSubAgentId, submission: &SubmissionId) {
        if let Some(runtime) = &mut self.runtime
            && runtime.sub_agent_starts.get(&sub_agent.0) == Some(submission)
        {
            runtime.sub_agent_starts.remove(&sub_agent.0);
        }
    }

    fn settle_sub_agent_input(
        &mut self,
        sub_agent: &NativeSubAgentId,
        submission: &SubmissionId,
        outcome: ChatSubAgentInputOutcome,
    ) -> Result<bool, HostError> {
        let chat = self.chat_id.clone();
        Ok(self.write(|core| {
            core.settle_chat_sub_agent_input(&chat, &sub_agent.0, &submission.0, outcome)
        })?)
    }

    /// The person stops one sub-agent. Only a background one that runs now can be stopped
    /// alone: a foreground one ends with its turn. The harness is asked, and its report of
    /// the sub-agent's end (the person's, as ticketd asked) is what changes the record, so
    /// the record never says stopped while the harness still runs it.
    async fn stop_sub_agent(&mut self, native_id: &str) -> Result<(), HostError> {
        if self.sub_agents.get(native_id) != Some(&true) {
            return Err(HostError::SubAgentGone);
        }
        let Some(runtime) = &self.runtime else {
            return Err(HostError::SubAgentGone);
        };
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        let request = StopSubAgentRequest {
            generation,
            sub_agent: NativeSubAgentId::new(native_id),
        };
        match self
            .drive(timeout(
                HARNESS_CALL_TIMEOUT,
                handle.stop_sub_agent(request),
            ))
            .await
            .unwrap_or(StopSubAgentOutcome::Unconfirmed)
        {
            StopSubAgentOutcome::Asked => {
                // What it started stops with it.
                let tasks = self.stop_tasks_of_sub_agent(native_id);
                self.send_task_stops(tasks).await;
                Ok(())
            }
            StopSubAgentOutcome::NotRunning => Err(HostError::SubAgentGone),
            StopSubAgentOutcome::Unsupported => Err(HostError::SubAgentNotStopped(
                "this harness cannot stop one sub-agent alone".to_owned(),
            )),
            StopSubAgentOutcome::Refused { reason } => Err(HostError::SubAgentNotStopped(reason)),
            StopSubAgentOutcome::Unconfirmed => Err(HostError::SubAgentNotStopped(
                "it did not answer in time".to_owned(),
            )),
        }
    }

    /// Close the harness when only sub-agents are running or a direct start has no
    /// confirmed turn to interrupt yet.
    async fn stop_sub_agents_or_pending_start(&mut self) -> Result<(), HostError> {
        let main_at_rest = self.active.is_none()
            && self.unconfirmed_start.is_none()
            && self.dispatching.is_none()
            && self.opening.is_none();
        let pending_child = self.has_pending_sub_agent_start();
        if !main_at_rest && !pending_child {
            return Ok(());
        }
        self.wake_until = None;
        self.unreported.clear();
        self.wake_after = None;
        if self.lifecycle.has_retired_permission_runtime(&self.chat_id) {
            return self.confirm_permission_restart_cleanup().await;
        }
        if self.sub_agents.is_empty() && !pending_child {
            if self.background_tasks.is_empty() {
                return Ok(());
            }
            // Only tasks run. Each is asked to stop when the harness can, and the harness
            // runs on; one it cannot stop alone ends with the harness, closed below.
            if self.tasks_all_stoppable() {
                let tasks = self.stop_requests_for(None, background_tasks::TaskStop::Person);
                if let Some(error) = self.send_task_stops(tasks).await {
                    return Err(error);
                }
                return Ok(());
            }
        }
        let running = if main_at_rest {
            self.sub_agents.len()
        } else {
            0
        };
        if self.runtime.is_none() {
            self.end_sub_agents_stopped(&mut Vec::new(), Some(running));
            return Ok(());
        }
        // Confirm process exit even when there is no native turn to interrupt.
        // The next message opens the session again.
        self.stopping_for_person = Some(running);
        let unconfirmed = self.stop_runtime(StopReason::Quit).await;
        self.stopping_for_person = None;
        match unconfirmed {
            Some(reason) => {
                self.notice(format!("Stopping the harness was not confirmed: {reason}"));
                Err(HostError::SubAgentNotStopped(reason))
            }
            None => Ok(()),
        }
    }

    /// The person decided to send input again although its first delivery is uncertain.
    /// Only that input is dispatched, as a new submission: the queue is paused first, so
    /// nothing else follows it until the person resumes the queue.
    async fn request_resend(&mut self, message_id: String) -> Result<(), HostError> {
        if let Some(detail) = &self.storage_failed {
            return Err(HostError::StorageFailed(detail.clone()));
        }
        if self.active.is_some()
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some()
            || self.resend.is_some()
        {
            return Err(HostError::Working);
        }
        let chat = self.chat_id.clone();
        if self.core(|core| core.chat(&chat))?.trashed {
            return Err(Error::ChatTrashed(chat).into());
        }
        let requires_link_context = self.context.is_some()
            && self.core(|core| core.chat_input_requires_link_context(&chat, &message_id))?;
        self.confirm_permission_restart_cleanup().await?;
        self.write(|core| core.set_chat_queue_paused(&chat, true))?;
        self.clear_direct();
        self.problem = None;
        self.resend = Some(PendingInput {
            id: message_id,
            requires_link_context,
            // A resend goes alone, as a new turn.
            slash_command: false,
        });
        if requires_link_context && !self.context_pending() {
            self.refresh_context(ContextRefreshScope::LinkedInput);
        }
        Ok(())
    }

    /// A new turn was written and nothing confirmed it within the bound. Whether the
    /// harness has it stays unknown, so it is recorded as uncertain for the person to
    /// decide about; later evidence from this runtime can still settle it.
    fn delivery_unconfirmed(&mut self, attempt_id: String) {
        if is_wake(&attempt_id) {
            self.wake_failed("the harness did not confirm receiving it in time");
            return;
        }
        self.record(vec![ChatObservation::SubmissionUncertain {
            attempt_id,
            detail: Some("the harness did not confirm receiving it in time".to_owned()),
        }]);
        let _ = self.stage_pause();
        self.clear_direct();
        self.stop = None;
        self.stop_deadline = None;
    }

    fn interrupt(&mut self) {
        let (Some(runtime), Some(active)) = (&self.runtime, &self.active) else {
            return;
        };
        let (handle, done, generation) = (
            runtime.handle.clone(),
            self.done.clone(),
            runtime.generation,
        );
        let request = InterruptRequest {
            generation,
            expected_turn: active.native.clone(),
        };
        self.stop = Some(StopState::Requested);
        self.stop_deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
        // Stop reaches the tasks the harness can stop one by one too: they run on past
        // their turn otherwise.
        let tasks = self.stop_requests_for(None, background_tasks::TaskStop::Person);
        tokio::spawn(async move {
            let outcome = timeout(INTERRUPT_TIMEOUT, handle.interrupt(request))
                .await
                .unwrap_or(InterruptOutcome::Unconfirmed);
            let _ = done.send(Done::Interrupted {
                generation,
                outcome,
            });
            // The sub-agents run on when their parent's turn is interrupted (Codex): ask
            // each to stop too, after the turn, in one order.
            let _ = timeout(CLOSE_TIMEOUT, handle.interrupt_sub_agents(generation)).await;
            background_tasks::ask_task_stops(&handle, generation, &done, tasks).await;
        });
    }

    /// Only a request in the live registry, issued by the current runtime and not yet
    /// answered, can receive an answer.
    fn respond(&mut self, interaction_id: String, answer: InteractionAnswer, reply: Reply<()>) {
        let current = self.runtime.as_ref().map(|runtime| runtime.generation);
        let live = self
            .interactions
            .get_mut(&interaction_id)
            .filter(|live| Some(live.generation) == current && live.answering.is_none());
        let (Some(live), Some(runtime)) = (live, &self.runtime) else {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        };
        // The harness still holds the native request if it refuses a mismatched answer.
        if matches!(live.kind, InteractionKind::NativeApproval { .. })
            && !matches!(answer, InteractionAnswer::NativeApproval(_))
        {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        }
        let response = match &answer {
            InteractionAnswer::Approval(ApprovalDecision::Allow) => "allow".to_owned(),
            InteractionAnswer::Approval(ApprovalDecision::AllowForSession) => {
                "allow for session".to_owned()
            }
            InteractionAnswer::Approval(ApprovalDecision::Deny) => "deny".to_owned(),
            InteractionAnswer::NativeApproval(id) => {
                let InteractionKind::NativeApproval { options, .. } = &live.kind else {
                    let _ = reply.send(Err(HostError::InteractionExpired));
                    return;
                };
                let Some(option) = options.iter().find(|option| option.id == *id) else {
                    let _ = reply.send(Err(HostError::InteractionExpired));
                    return;
                };
                format!("choice:{}", option.label)
            }
            InteractionAnswer::Answers(answers) => answers
                .iter()
                .map(|answer| answer.values.join(", "))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        live.answering = Some(response.clone());
        let request = InteractionResponse {
            generation: live.generation,
            request: live.request.clone(),
            answer,
        };
        let (handle, done) = (runtime.handle.clone(), self.done.clone());
        tokio::spawn(async move {
            let outcome = timeout(HARNESS_CALL_TIMEOUT, handle.respond(request))
                .await
                .unwrap_or(RespondOutcome::UnknownAfterLoss);
            let _ = done.send(Done::Responded {
                interaction_id,
                response,
                outcome,
                reply,
            });
        });
    }

    async fn prepare_first_send(&mut self, settings: StartSettings, reply: Reply<()>) {
        if self.runtime.is_some() {
            let _ = reply.send(Ok(()));
            return;
        }
        if self.opening.is_some() {
            let _ = reply.send(Err(HostError::Busy));
            return;
        }
        let ready = async {
            self.recover_storage()?;
            self.confirm_permission_restart_cleanup().await?;
            self.chat_for_resume().map_err(HostError::from)
        }
        .await;
        let chat = match ready {
            Ok(chat) => chat,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        self.start_settings = settings;
        // Codex can identify a thread before saving any native history. A
        // first-send retry can start over if no input or turn was recorded.
        let (session, origin, preamble) = if chat.native_session_id.is_some()
            && !self.permission_restart_pending
            && self
                .core(|core| {
                    Ok(core.chat_first_input_text(&chat.id)?.is_none()
                        && core.chat_latest_turn(&chat.id)?.is_none())
                })
                .unwrap_or(false)
        {
            (SessionStart::New, ChatSessionOrigin::New, None)
        } else {
            native_session(&chat)
        };
        self.open(&chat, session, origin, preamble, Some(reply));
    }

    async fn resume(&mut self, mode: ResumeMode, reply: Reply<()>) {
        if self.opening.is_some() {
            let _ = reply.send(Err(HostError::Busy));
            return;
        }
        if let Err(error) = self.chat_for_resume() {
            let _ = reply.send(Err(error.into()));
            return;
        }
        if self.native_history_only()
            && matches!(&mode, ResumeMode::FreshSession { history } if !history.trim().is_empty())
        {
            let _ = reply.send(Err(HostError::Core(Error::Chat(
                "This harness can only resume its own history".to_owned(),
            ))));
            return;
        }
        if let Err(error) = self.recover_storage() {
            let _ = reply.send(Err(error));
            return;
        }
        if let Err(error) = self.confirm_permission_restart_cleanup().await {
            let _ = reply.send(Err(error));
            return;
        }
        if self.runtime.is_some() {
            self.stop_runtime(StopReason::ExplicitResume).await;
        }
        if self.saving()
            && let Err(error) = self.wait_for_save_bounded().await
        {
            let _ = reply.send(Err(error));
            return;
        }
        // Cleanup can observe an ending that journal admission rejects. It has no
        // accepted position to wait on, and Retry storage still owns that ending.
        if let Some(error) = &self.storage_failed {
            let _ = reply.send(Err(HostError::StorageFailed(error.clone())));
            return;
        }
        // Another Workspace connection can change or trash the Chat during cleanup.
        let chat = match self.chat_for_resume() {
            Ok(chat) => chat,
            Err(error) => {
                let _ = reply.send(Err(error.into()));
                return;
            }
        };
        let (session, origin, preamble) = match mode {
            ResumeMode::FreshSession { history } => (
                SessionStart::New,
                ChatSessionOrigin::FreshSession,
                Some(history).filter(|history| !history.trim().is_empty()),
            ),
            ResumeMode::Native => native_session(&chat),
        };
        self.open(&chat, session, origin, preamble, Some(reply));
    }

    fn chat_for_resume(&self) -> Result<Chat, Error> {
        let chat = self.core(|core| core.chat(&self.chat_id))?;
        if chat.trashed {
            return Err(Error::ChatTrashed(chat.id));
        }
        Ok(chat)
    }

    fn native_history_only(&self) -> bool {
        self.adapter.as_ref().is_some_and(|adapter| {
            adapter.harness().resume == ticketd_core::harnesses::ResumePolicy::NativeOnly
        })
    }

    fn preserve_model_and_effort_for_reopen(&mut self) {
        let Some(settings) = self
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.settings.as_ref())
        else {
            return;
        };
        self.start_settings.model = settings
            .model
            .as_ref()
            .and_then(|model| model.current.clone());
        self.start_settings.effort = settings
            .effort
            .as_ref()
            .and_then(|effort| effort.current.clone());
    }

    async fn reopen_for_permission(&mut self, value: String) {
        // The replacement opens with the last confirmed settings and any later picks.
        self.preserve_model_and_effort_for_reopen();
        if let Some(runtime) = &self.runtime {
            let mut model_changed = false;
            let mut effort_picked = false;
            for change in &runtime.setting_changes {
                if change.state == SettingChangeState::Held {
                    let target = match change.setting {
                        SettingKey::Model => {
                            model_changed =
                                self.start_settings.model.as_ref() != Some(&change.value);
                            &mut self.start_settings.model
                        }
                        SettingKey::Effort => {
                            effort_picked = true;
                            &mut self.start_settings.effort
                        }
                        SettingKey::Permission => &mut self.start_settings.permission,
                    };
                    *target = Some(change.value.clone());
                }
            }
            self.start_settings.retain_effort_if_supported = model_changed && !effort_picked;
        }
        self.start_settings.permission.get_or_insert(value);
        self.permission_restart_pending = true;
        let direct = std::mem::take(&mut self.direct);
        let resend = self.resend.take();
        // End ownership before checking storage. A paused queue can still be
        // sent to directly.
        let unconfirmed = self.stop_runtime(StopReason::ExplicitResume).await;
        // Chat Off or Restore may be waiting on the old process too.
        if unconfirmed.is_some() || self.lifecycle.serving().is_err() {
            self.hold_queue();
            if let Some(value) = self.start_settings.permission.clone() {
                let _ = self.record_permission(&value);
            }
            if unconfirmed.is_none() {
                self.direct = direct;
                self.resend = resend;
            }
            return;
        }
        let chat = match self.core(|core| core.chat(&self.chat_id)) {
            Ok(chat) if !chat.trashed => chat,
            result => {
                self.hold_queue();
                if let Err(error) = result
                    && !is_refusal(&error)
                {
                    self.storage_failed = Some(error.to_string());
                }
                return;
            }
        };
        self.direct = direct;
        self.resend = resend;
        let (session, origin, preamble) = native_session(&chat);
        self.open(&chat, session, origin, preamble, None);
    }

    fn prepare_permission_restart(&mut self, origin: ChatSessionOrigin) -> Result<(), HostError> {
        if self.lifecycle.has_retired_permission_runtime(&self.chat_id) {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        if let Some(detail) = &self.storage_failed {
            return Err(HostError::StorageFailed(detail.clone()));
        }
        // Save the requested mode before the open, including when only a later
        // recovery can open the session.
        if let Some(value) = self.start_settings.permission.clone() {
            self.record_permission(&value)?;
        }
        if origin == ChatSessionOrigin::New {
            return Err(HostError::Harness(Problem {
                kind: crate::ProblemKind::NativeHistoryUnavailable,
                message: "The native session is unavailable for the permission restart".to_owned(),
                detail: None,
                resets_at: None,
            }));
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Runtime lifetime
    // ------------------------------------------------------------------

    fn open(
        &mut self,
        chat: &Chat,
        session: SessionStart,
        origin: ChatSessionOrigin,
        preamble: Option<String>,
        reply: Option<Reply<()>>,
    ) {
        let readiness = self.lifecycle.serving().and_then(|()| {
            if self.lifecycle.has_runtime_cleanup(&self.chat_id) {
                return Err(HostError::PermissionRestartCleanupUnconfirmed);
            }
            Ok(())
        });
        if let Err(error) = readiness {
            if let Some(reply) = reply {
                let _ = reply.send(Err(error));
            }
            return;
        }
        if self.permission_restart_pending
            && let Err(error) = self.prepare_permission_restart(origin)
        {
            if let HostError::Harness(problem) = &error {
                self.pause(ChatProblem::OpenFailed {
                    problem: problem.clone(),
                    native_resume: origin != ChatSessionOrigin::FreshSession,
                });
            } else {
                self.hold_queue();
            }
            if let Some(reply) = reply {
                let _ = reply.send(Err(error));
            }
            return;
        }
        if !self.deferred.is_empty() {
            if let Some(reply) = reply {
                let _ = reply.send(Err(HostError::Working));
            } else if self.permission_restart_pending {
                self.reopen_for_permission = self.start_settings.permission.clone();
            }
            return;
        }
        let Some(adapter) = self.adapter.clone() else {
            self.pause(ChatProblem::OpenFailed {
                problem: Problem {
                    kind: crate::ProblemKind::NotInstalled,
                    message: format!("no adapter is available for harness '{}'", chat.harness),
                    detail: None,
                    resets_at: None,
                },
                native_resume: false,
            });
            if let Some(reply) = reply {
                let _ = reply.send(Err(HostError::HarnessUnavailable(chat.harness.clone())));
            }
            return;
        };
        let folder = PathBuf::from(&chat.execution_folder);
        let admission = self.core(|core| {
            if core.chat_worktree_id(&chat.id)?.is_some()
                && !core.chat_execution_folder_available(chat)?
            {
                return Err(Error::Worktree(
                    "the Chat's folder is unavailable. Restore it, or pick another folder"
                        .to_owned(),
                ));
            }
            core.admit_managed_worktree_runtime(&folder)
        });
        let (folder, worktree_use) = match admission {
            Ok(admission) => admission,
            Err(error) => {
                let problem = Problem {
                    kind: crate::ProblemKind::Other,
                    message: error.to_string(),
                    detail: None,
                    resets_at: None,
                };
                self.pause(ChatProblem::OpenFailed {
                    problem: problem.clone(),
                    native_resume: origin == ChatSessionOrigin::NativeResume,
                });
                if let Some(reply) = reply {
                    let _ = reply.send(Err(HostError::Harness(problem)));
                }
                return;
            }
        };
        // Read for every session. A resumed native session is given it only when it
        // differs from what the Chat's sessions were last given (see `on_opened`).
        let source = self.context.clone();
        let silent_link_seq = self
            .core(|core| core.chat_silent_link_change_seq(&chat.id))
            .ok();
        let generation = RuntimeGeneration(NEXT_RUNTIME_GENERATION.fetch_add(1, Ordering::Relaxed));
        // A Chat the person took over from a run is ordinary from here on, whether it
        // resumes the agent's session or, because the run never got one, opens a fresh
        // one: neither keeps the agent's settings. Unreadable is taken as taken over:
        // the person's own settings are the safe ones to send.
        let taken_over = self.unattended.is_none()
            && self
                .core(|core| core.chat_ran_an_automation_agent(&chat.id))
                .unwrap_or(true);
        let native_session = match &session {
            SessionStart::Resume(id) => Some(id.clone()),
            SessionStart::New => None,
        };
        let mut request = OpenRequest {
            generation,
            chat_id: chat.id.clone(),
            working_directory: folder,
            // The person's picks for this session, new or resumed; what the Chat ran
            // with before is in `recorded_settings`.
            settings: self.start_settings.clone(),
            session,
            recorded_settings: self.recorded_settings.clone(),
            unattended: self.unattended.as_ref().map(|run| run.settings.clone()),
            ticketd_cli: None,
            taken_over,
        };
        let start_claimed = Arc::new(AtomicBool::new(false));
        let worker_start = start_claimed.clone();
        let (done, chat_id) = (self.done.clone(), chat.id.clone());
        let open_done = self.open_done.clone();
        let chat_span = self.span.clone();
        let lifecycle = self.lifecycle.clone();
        let worker_use = worktree_use.clone();
        let open_workspace = self.open_workspace.clone();
        let worker = tokio::spawn(
            async move {
                // Reading the context runs the CLI and can take seconds: off the async threads.
                let context = match source {
                    Some(source) => tokio::task::spawn_blocking(move || source(&chat_id))
                        .await
                        .unwrap_or_else(|error| Err(error.to_string())),
                    None => Ok(None),
                };
                request.ticketd_cli = tokio::task::spawn_blocking(crate::cli::executable)
                    .await
                    .ok()
                    .flatten();
                let read_chat = request.chat_id.clone();
                let (previous_context, task_runs) = tokio::task::spawn_blocking(move || {
                    let Ok(workspace) = open_workspace() else {
                        return Default::default();
                    };
                    let previous = (origin == ChatSessionOrigin::NativeResume)
                        .then(|| {
                            workspace
                                .chat_latest_context_record(&read_chat, CONTEXT_RECORD_NAME)
                                .ok()
                                .flatten()
                        })
                        .flatten();
                    let tasks = workspace
                        .chat_background_task_runs(&read_chat)
                        .unwrap_or_default();
                    (previous, tasks)
                })
                .await
                .unwrap_or_default();
                if worker_start.swap(true, Ordering::SeqCst) {
                    return;
                }
                let chat_id = request.chat_id.clone();
                let result = crate::stdio::OPENING_WORKTREE
                    .scope(worker_use.clone(), adapter.open(request))
                    .await;
                let (accepted, received) = oneshot::channel();
                let runtime = result.as_ref().ok().map(|opened| opened.runtime.clone());
                let _ = open_done.send(FinishedOpen {
                    generation,
                    result,
                    accepted,
                    context,
                    previous_context,
                    task_runs,
                });
                // The old worker may have timed out waiting for this open. Close a
                // late process before allowing a replacement worker to start.
                if received.await.is_err() {
                    if let Some(runtime) = runtime
                        && bounded_close(runtime.as_ref()).await.is_some()
                    {
                        lifecycle.retire_runtime(&chat_id, runtime, true, worker_use);
                    }
                    lifecycle.release_pending_open_cleanup(&chat_id);
                    let _ = done.send(Done::OpenCleanupComplete);
                }
            }
            .instrument(chat_span),
        );
        self.opening = Some(Opening {
            deadline: Instant::now() + HARNESS_CALL_TIMEOUT,
            generation,
            execution_folder: chat.execution_folder.clone(),
            worktree_use,
            origin,
            native_session,
            preamble,
            reply,
            context_changed: None,
            silent_link_seq,
            start_claimed,
            worker,
        });
    }

    fn finish_unattended_shutdown(&mut self, why: StopReason) {
        let Some(unattended) = self.unattended.take() else {
            return;
        };
        // On can open a replacement as soon as Off returns. Set the run's input
        // aside before handing the Chat back, and tell the waiter why it stopped.
        if let Some(message_id) = unattended.first_message.get() {
            let chat_id = self.chat_id.clone();
            let _ = self.write(|workspace| {
                set_aside_first_message(workspace, &chat_id, message_id, why);
                Ok(())
            });
        }
        unattended.turned_off.send_replace(true);
    }

    /// Stops the owned runtime with bounded cleanup and records that contact ended.
    /// Returns why cleanup could not be confirmed, if it could not.
    async fn stop_runtime(&mut self, why: StopReason) -> Option<String> {
        self.stop_runtime_inner(why, false).await
    }

    async fn stop_runtime_inner(
        &mut self,
        why: StopReason,
        retain_on_unconfirmed: bool,
    ) -> Option<String> {
        if self.lifecycle.has_retired_permission_runtime(&self.chat_id) {
            return self
                .lifecycle
                .close_retired_permission_runtime(&self.chat_id)
                .await;
        }
        // Kept while the runtime closes, so a turn the harness reports interrupted
        // meanwhile is recorded as ticketd's stop and not as the person's.
        let before = self.shut_down_for.replace(why);
        self.closing = true;
        let unconfirmed = self.close_runtime(why, retain_on_unconfirmed).await;
        self.closing = false;
        if !self.shutting_down {
            self.shut_down_for = before;
        }
        unconfirmed
    }

    /// Checks the previous generation on an explicit retry before opening a replacement.
    async fn confirm_permission_restart_cleanup(&self) -> Result<(), HostError> {
        if self
            .lifecycle
            .close_retired_permission_runtime(&self.chat_id)
            .await
            .is_some()
        {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        self.lifecycle.serving()
    }

    async fn close_runtime(
        &mut self,
        why: StopReason,
        retain_on_unconfirmed: bool,
    ) -> Option<String> {
        self.record(Vec::new());
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        while self.opening.is_some() {
            // Claim the start before the worker does, or let an already-started
            // adapter use the bounded handoff and late cleanup below.
            if let Some(opening) = self
                .opening
                .take_if(|opening| !opening.start_claimed.swap(true, Ordering::SeqCst))
            {
                opening.worker.abort();
                let _ = opening.worker.await;
                if let Some(reply) = opening.reply {
                    let _ = reply.send(Err(HostError::Quitting));
                }
                self.runtime_gone(TurnEnding::StoppedByTicketd(why), false);
                return None;
            }
            tokio::select! {
                Some(opened) = self.finished_open.recv() => self.on_opened(opened),
                Some(done) = self.finished.recv() => self.on_done(done),
                () = sleep_until(deadline) => break,
            }
        }
        if let Some(opening) = self.opening.take() {
            self.lifecycle.hold_pending_open_cleanup(&self.chat_id);
            if let Some(reply) = opening.reply {
                let _ = reply.send(Err(HostError::Quitting));
            }
            self.runtime_gone(TurnEnding::StoppedByTicketd(why), false);
            return Some("the harness was still starting".to_owned());
        }
        let Some(runtime) = &self.runtime else {
            let _ = self.settle_runtime_loss();
            return None;
        };
        let (handle, generation, worktree_use) = (
            runtime.handle.clone(),
            runtime.generation,
            runtime.worktree_use.clone(),
        );
        if self.stopping_for_person.is_some() {
            // Keep the handle even if the event stream closes during the interrupts.
            let _ = self
                .drive(timeout(
                    CLOSE_TIMEOUT,
                    handle.interrupt_sub_agents(generation),
                ))
                .await;
        }
        // Tasks the harness can stop are asked to before it closes, so what they ran
        // winds down cleanly; its end is theirs to report meanwhile.
        if why != StopReason::StorageFailed {
            let by = if self.stopping_for_person.is_some() {
                background_tasks::TaskStop::Person
            } else {
                background_tasks::TaskStop::Ticketd(why.marker())
            };
            let tasks = self.stop_requests_for(None, by);
            self.send_task_stops(tasks).await;
        }
        if let Some(active) = &self.active {
            let request = InterruptRequest {
                generation,
                expected_turn: active.native.clone(),
            };
            if why == StopReason::TakenOver {
                self.publish_takeover_stop(StopState::Requested);
            }
            let interrupting = handle.clone();
            let outcome = self
                .drive(timeout(CLOSE_TIMEOUT, async move {
                    interrupting.interrupt(request).await
                }))
                .await;
            if outcome == Ok(InterruptOutcome::Acknowledged) {
                if why == StopReason::TakenOver && self.active.is_some() {
                    self.publish_takeover_stop(StopState::Acknowledged);
                }
                // Give the harness a moment to report the interrupted turn.
                let deadline = Instant::now() + CLOSE_TIMEOUT;
                while self.active.is_some() && self.runtime.is_some() {
                    tokio::select! {
                        event = next_event(&mut self.runtime) => {
                            self.on_event(event);
                            self.flush_if_due();
                        }
                        () = sleep_until(deadline) => break,
                    }
                }
            }
        }
        // The turn's end can promote what it left running to tasks: ask those to stop too,
        // before the harness closes.
        if why != StopReason::StorageFailed && self.runtime.is_some() {
            let by = if self.stopping_for_person.is_some() {
                background_tasks::TaskStop::Person
            } else {
                background_tasks::TaskStop::Ticketd(why.marker())
            };
            let tasks = self.stop_requests_for(None, by);
            self.send_task_stops(tasks).await;
        }
        let permission_restart =
            why == StopReason::ExplicitResume && self.permission_restart_pending;
        // Losing the event stream, even while this waited for the interrupt, does not
        // prove that the process exited: the retained handle is always closed.
        let unconfirmed = self.drive(bounded_close(handle.as_ref())).await;
        self.keep_unanswered_permission();
        self.runtime = None;
        // Recorded as stopped only when the harness is known to have exited. Otherwise
        // what still ran is left for the loss below to record as lost contact: nothing
        // says whether it runs.
        let ending = match (self.stopping_for_person, &unconfirmed) {
            (Some(_), None) => TurnEnding::StoppedByPerson,
            (Some(_), Some(reason)) => TurnEnding::ContactLost(Some(reason.clone())),
            (None, _) => TurnEnding::StoppedByTicketd(why),
        };
        if unconfirmed.is_none() {
            self.end_tasks_by_ticketd(why, self.stopping_for_person.is_some());
            self.end_sub_agents_by_ticketd(why);
        }
        self.runtime_gone(ending, false);
        if let Some(reason) = &unconfirmed {
            let retired = retain_on_unconfirmed
                || permission_restart
                || self.stopping_for_person.is_some()
                || self.unattended.is_some()
                || worktree_use.is_some();
            if retired {
                self.lifecycle.retire_runtime(
                    &self.chat_id,
                    handle,
                    self.unattended.is_some() || worktree_use.is_some(),
                    worktree_use,
                );
            }
            if permission_restart {
                self.notice(
                    "ticketd could not confirm that the previous harness exited during the permission restart. Tools it started may still be running."
                        .to_owned(),
                );
            } else if !retired || self.unattended.is_some() {
                // A retained runtime is reported from the lifecycle until it exits.
                // The Automation also needs its own failure to finish its step.
                self.problem = Some(ChatProblem::CleanupUnconfirmed {
                    reason: reason.clone(),
                });
            }
        }
        unconfirmed
    }

    /// Awaits an adapter call while still handling the runtime's events.
    async fn drive<T>(&mut self, call: impl Future<Output = T>) -> T {
        tokio::pin!(call);
        loop {
            tokio::select! {
                biased;
                output = &mut call => return output,
                event = next_event(&mut self.runtime) => {
                    self.on_event(event);
                    self.flush_if_due();
                }
            }
        }
    }

    /// Writes what is held when the checkpoint is due. The loop's timer does it, but not
    /// while a call is awaited, so task output cannot pile up past the journal's limit there.
    fn flush_if_due(&mut self) {
        if self.checkpoint_at.is_some_and(|at| at <= Instant::now()) {
            self.record(Vec::new());
        }
    }

    /// Nothing more will be observed from the runtime: settle what it left open.
    fn runtime_gone(&mut self, ending: TurnEnding, pause_queue: bool) {
        // Output still held is written before the loss marks what ran as lost contact.
        self.forget_tasks();
        let active = self.active.take();
        if let Some(turn) = &active {
            self.observe_ending(&turn.turn_id, &ending, Instant::now());
        }
        self.pending_runtime_loss
            .get_or_insert_with(|| PendingRuntimeLoss {
                ending,
                turn: active.map(|turn| self.persistence.receipt_reader.capture(turn.turn_id)),
                pause_queue,
            });
        let _ = self.settle_runtime_loss();
        self.unconfirmed_start = None;
        self.settle_unconfirmed_steers("contact with the harness was lost", None);
        self.turn_evidence = None;
        self.unconfirmed_deadline = None;
        self.refreshing = None;
        self.pending_contexts.clear();
        self.interactions.clear();
        self.sub_agents.clear();
        self.sub_agent_runs.clear();
        self.sub_agent_notes.clear();
        self.unreported.clear();
        self.wake_after = None;
        self.wake_sent = None;
        self.wake_until = None;
        self.text.clear();
        self.pending_tools.clear();
        self.clear_direct();
        self.resend = None;
        self.stop = None;
        self.stop_deadline = None;
        self.stop_when_turn_known = false;
    }

    fn settle_runtime_loss(&mut self) -> Result<(), HostError> {
        // Journal recovery must admit any earlier checkpoint or ending before cleanup.
        if self.pending_ending.is_some() || self.pending_stop_pause.is_some() {
            return Ok(());
        }
        let Some(loss) = self.pending_runtime_loss.take() else {
            return Ok(());
        };
        let mut batch = ChatObservationBatch::new(self.chat_id.clone(), Vec::new());
        batch.turn_end.clone_from(&loss.turn);
        batch.pause_queue = loss.pause_queue;
        batch.runtime_loss = Some(ChatRuntimeLoss {
            detail: loss.ending.detail().unwrap_or_default(),
            ending: loss.ending.key(),
        });
        let saved = if let Some(turn) = &loss.turn {
            self.stage_ending(batch, turn.turn_id())
        } else {
            self.stage(batch)
        };
        if let Err(error) = saved {
            self.pending_runtime_loss = Some(loss);
            return Err(HostError::StorageFailed(error));
        }
        Ok(())
    }

    fn on_loss(&mut self, detail: String) {
        // With nothing in flight, or while ticketd itself closes the runtime, the
        // session simply ended: no turn failed, and the next message opens it again.
        // A setting change on its way is in flight too.
        let quiet = self.closing
            || (self.active.is_none()
                && self.dispatching.is_none()
                && self.unconfirmed_start.is_none()
                && self.interactions.is_empty()
                && !self.setting_on_its_way());
        self.keep_unanswered_permission();
        self.record(Vec::new());
        if let Some(runtime) = self.runtime.take()
            && !self.closing
            && (self.unattended.is_some() || runtime.worktree_use.is_some())
        {
            // Losing the protocol does not prove the process has exited.
            self.lifecycle.retire_runtime(
                &self.chat_id,
                runtime.handle,
                true,
                runtime.worktree_use,
            );
        }
        if self.closing {
            // `stop_runtime` settles what was open, with its own reason.
            return;
        }
        self.runtime_gone(TurnEnding::ContactLost(Some(detail.clone())), !quiet);
        if !quiet {
            self.problem = Some(ChatProblem::RuntimeLost { detail });
        }
    }

    // ------------------------------------------------------------------
    // Dispatch
    // ------------------------------------------------------------------

    fn steering(&self) -> Option<crate::SteeringBehavior> {
        // Steering retains the running turn's permissions. A pending change needs a new turn.
        if self.pending_setting(SettingKey::Permission).is_some() {
            return None;
        }
        self.runtime
            .as_ref()
            .and_then(|runtime| runtime.capabilities.steering.behavior().copied())
    }

    /// Dispatches the next input when nothing else is in flight. Input the person just
    /// sent goes first; queued input follows only while a runtime is live and the queue
    /// is not paused, so viewing or restoring a Chat never starts work.
    async fn pump(&mut self) {
        self.wake_polled = Instant::now();
        if let Some(ContextRefresh::RetryAt { armed, .. }) = &mut self.refreshing {
            *armed = false;
        }
        if self
            .queue_read_retry_at
            .is_some_and(|at| at > Instant::now())
        {
            return;
        }
        self.queue_read_retry_at = None;
        if self.shutting_down
            || self.lifecycle.serving().is_err()
            || self.lifecycle.has_runtime_cleanup(&self.chat_id)
            || self.storage_failed.is_some()
            || self.saving()
            || {
                let report = self.confirmations.borrow();
                report.waiting_for_workspace
                    || report.failure.is_some()
                    || report.admission_failure.is_some()
            }
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some()
            || self.setting_on_its_way()
            || !self.schedule_takeover_reply()
        {
            return;
        }
        let idle = self.active.is_none();
        if idle
            && matches!(
                self.refreshing,
                Some(
                    ContextRefresh::Reading {
                        scope: ContextRefreshScope::NextTurn,
                        ..
                    } | ContextRefresh::RetryAt {
                        scope: ContextRefreshScope::NextTurn,
                        ..
                    }
                )
            )
        {
            return;
        }
        if !idle
            && (self.pending_setting(SettingKey::Permission).is_some()
                || self
                    .direct
                    .iter()
                    .all(|(input, intent)| self.waits_for_new_turn(input, *intent)))
        {
            // During a turn only steering input can go out, so the workspace is not
            // read for every event of a streaming turn.
            return;
        }
        let chat_id = self.chat_id.clone();
        let chat = match self.core(|core| core.chat(&chat_id)) {
            Ok(chat) => chat,
            Err(error) => {
                if !is_refusal(&error)
                    && (!self.direct.is_empty()
                        || self.queue_start.is_some()
                        || self.resend.is_some()
                        || (idle && self.runtime.is_some() && self.unattended.is_none()))
                {
                    self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                }
                return;
            }
        };
        self.queue_paused = chat.queue_paused;
        if idle && chat.active_turn.is_some() {
            // A failed restore may leave the previous generation's ending in
            // the same Workspace journal while this supervisor attaches.
            self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
            return;
        }
        if chat.trashed {
            self.direct.clear();
            self.prepared_queue_edits.clear();
            self.resend = None;
            return;
        }
        let folder_changed = self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.execution_folder != chat.execution_folder);
        if folder_changed && !idle {
            // An accepted Turn keeps its directory. Input waits for the replacement.
            return;
        }
        if !idle && self.steering().is_none() {
            self.direct.retain_mut(|(input, intent)| match intent {
                DirectSend::Auto => input.requires_link_context,
                DirectSend::SendNow | DirectSend::AfterTurn => {
                    *intent = DirectSend::AfterTurn;
                    true
                }
            });
            return;
        }
        // What the person asked to send again goes alone, as a new turn.
        loop {
            let resend = self.resend.clone().filter(|_| idle);
            if idle
                && self
                    .direct
                    .iter()
                    .any(|(input, _)| input.requires_link_context)
            {
                self.arm_context_retry();
            }
            let direct_index = self.direct.iter().position(|(input, intent)| {
                if idle {
                    self.refreshing.is_none() || !input.requires_link_context
                } else {
                    !self.waits_for_new_turn(input, *intent)
                }
            });
            let input = if let Some(input) = &resend {
                input.clone()
            } else if let Some(index) = direct_index {
                self.direct[index].0.clone()
            } else if idle
                && self.unattended.is_none()
                && !chat.queue_paused
                && (self.runtime.is_some() || self.queue_start.is_some())
            {
                match self.core(|core| core.chat_queue(&chat_id)) {
                    Ok(queue) => {
                        self.prepared_queue_edits
                            .retain(|id| queue.iter().any(|message| &message.id == id));
                        let Some(message) = queue.into_iter().find(|message| !message.editing)
                        else {
                            self.queue_start = None;
                            // Nothing of the person's to send: tell the main agent what finished.
                            self.wake_if_due(&chat);
                            return;
                        };
                        if self.prepared_queue_edits.contains(&message.id) {
                            return;
                        }
                        if !self.sub_agents.is_empty() || !self.interactions.is_empty() {
                            match self.core(|core| core.is_review_handoff(&message.id)) {
                                Ok(true) => return,
                                Ok(false) => {}
                                Err(_) => {
                                    self.queue_read_retry_at =
                                        Some(Instant::now() + QUEUE_READ_RETRY);
                                    return;
                                }
                            }
                        }
                        self.pending_input(&message)
                    }
                    Err(error) => {
                        if !is_refusal(&error) {
                            self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                        }
                        return;
                    }
                }
            } else {
                if chat.queue_paused {
                    self.queue_start = None;
                }
                self.wake_if_due(&chat);
                return;
            };
            // A run's supervisor may only send its own Prompt. This also holds
            // if a person's saved reply became visible while this pump was running.
            if self
                .unattended
                .as_ref()
                .is_some_and(|agent| agent.first_message.get() != Some(&input.id))
            {
                if resend.is_some() {
                    self.resend = None;
                } else if let Some(index) = direct_index {
                    self.direct.remove(index);
                }
                continue;
            }
            if self.runtime.is_none() {
                if self.unattended.is_some() {
                    match self.core(|core| core.automation_chat_harness(&chat_id)) {
                        Ok(Some(_)) => {}
                        Ok(None) => return,
                        Err(error) => {
                            if !is_refusal(&error) {
                                self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                            }
                            return;
                        }
                    }
                }
                let review_started_queue = self.queue_start == Some(QueueStart::ReviewHandoff)
                    && direct_index.is_none()
                    && resend.is_none();
                let require_native_history = review_started_queue
                    || match self.core(|core| core.is_review_handoff(&input.id)) {
                        Ok(value) => value,
                        Err(_) => {
                            self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                            return;
                        }
                    };
                let (session, origin, preamble) = native_session(&chat);
                if require_native_history && origin != ChatSessionOrigin::NativeResume {
                    self.pause(ChatProblem::OpenFailed {
                        problem: Problem {
                            kind: crate::ProblemKind::NativeHistoryUnavailable,
                            message:
                                "The original session for this review feedback is unavailable."
                                    .to_owned(),
                            detail: None,
                            resets_at: None,
                        },
                        native_resume: true,
                    });
                    return;
                }
                self.open(&chat, session, origin, preamble, None);
                return;
            }
            if self.refreshing.is_some() && input.requires_link_context {
                self.arm_context_retry();
                return;
            }
            if folder_changed {
                // Closing also ends background work. Wait until an eligible input
                // needs the recovered folder, then close before resuming there.
                self.preserve_model_and_effort_for_reopen();
                let direct = std::mem::take(&mut self.direct);
                let resend = self.resend.take();
                let saved_reply = self.saved_reply.take();
                self.stop_runtime_inner(StopReason::ExplicitResume, true)
                    .await;
                self.direct = direct;
                self.resend = resend;
                self.saved_reply = saved_reply;
                self.queue_start.get_or_insert(QueueStart::Person);
                self.queue_read_retry_at = Some(Instant::now());
                return;
            }
            let direct = if resend.is_some() {
                self.resend = None;
                None
            } else {
                direct_index.and_then(|index| self.direct.remove(index).map(|input| (index, input)))
            };
            let from_queue = resend.is_none()
                && direct
                    .as_ref()
                    .is_none_or(|(_, (_, intent))| *intent != DirectSend::Auto);
            match self.defer_image_steer_or_dispatch(&input.id, resend.is_some(), from_queue) {
                DispatchProgress::Finished => return,
                DispatchProgress::Skipped => {}
                DispatchProgress::WorkspaceBusy => {
                    self.resend = resend;
                    if let Some((index, input)) = direct {
                        self.direct.insert(index, input);
                    }
                    self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                    return;
                }
                DispatchProgress::ImageNeedsNewTurn => {
                    if let Some((index, (input, DirectSend::SendNow))) = direct {
                        self.direct.insert(index, (input, DirectSend::AfterTurn));
                    }
                }
            }
        }
    }

    /// Records the possible submission, then hands the input to the adapter. Nothing
    /// awaits between the checks, the record and the hand-off; the adapter rechecks
    /// generation and expected turn at its write.
    ///
    /// `resend` is set only for input the person asked to send again; it alone may
    /// follow an uncertain attempt. `from_queue` input had no row on screen until now.
    fn defer_image_steer_or_dispatch(
        &mut self,
        message_id: &str,
        resend: bool,
        from_queue: bool,
    ) -> DispatchProgress {
        let Some(runtime) = &self.runtime else {
            return DispatchProgress::Finished;
        };
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        let (kind, intent) = match &self.active {
            Some(active) => (
                SubmissionKind::Steer {
                    expected_turn: active.native.clone(),
                },
                ChatSubmissionIntent::Steer,
            ),
            None => (SubmissionKind::StartTurn, ChatSubmissionIntent::NewTurn),
        };
        let starts_turn = kind == SubmissionKind::StartTurn;
        let carries_context = starts_turn
            && self.refreshing.is_none()
            && (self.session_context.is_some() || self.pending_link_context().is_some());
        // The frozen guide can go on its own while link context is refreshing.
        let needs_guide = starts_turn && (carries_context || !runtime.workflow_guide_given);
        let native_session = runtime.native_session.clone();
        let attempt = Uuid::new_v4().to_string();
        let chat = self.chat_id.clone();
        let unattended = self.unattended.clone();
        let mut image_needs_new_turn = false;
        let recorded = self.write_input(|core| {
            core.require_review_handoff_runtime(
                message_id,
                native_session.as_ref().map(|id| id.0.as_str()),
            )?;
            let attachments = core.chat_message_attachment_contents(&chat, message_id)?;
            if !starts_turn
                && handle.supports_steer_image_input() == Some(false)
                && attachments.iter().any(ChatAttachmentContent::is_image)
            {
                image_needs_new_turn = true;
                return Ok(None);
            }
            let message = if let Some(agent) = unattended {
                let Some(message) = core.record_automation_chat_submission(
                    &chat,
                    &agent.settings.run_id,
                    message_id,
                    &attempt,
                )?
                else {
                    return Ok(None);
                };
                message
            } else if resend {
                core.record_chat_resubmission(&chat, message_id, &attempt)?
            } else if from_queue {
                let Some(message) =
                    core.try_record_chat_queue_submission(&chat, message_id, &attempt, intent)?
                else {
                    return Ok(None);
                };
                message
            } else {
                core.record_chat_submission(&chat, message_id, &attempt, intent)?
            };
            let guide = if needs_guide {
                core.chat_workflow_guide(&chat)
            } else {
                Ok(None)
            };
            Ok(Some((message, attachments, guide)))
        });
        let (message, attachments, guide) = match recorded {
            Ok(Some(recorded)) => recorded,
            Ok(None) if image_needs_new_turn => return DispatchProgress::ImageNeedsNewTurn,
            Ok(None) => return DispatchProgress::Skipped,
            Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                return DispatchProgress::WorkspaceBusy;
            }
            Err(error) => {
                // A storage failure is already reported; a refusal is said here.
                // The queue is paused so the same refusal is not met again unasked.
                if is_refusal(&error) {
                    if self
                        .core(|core| core.is_review_handoff(message_id))
                        .unwrap_or(false)
                    {
                        self.pause(ChatProblem::DispatchRefused {
                            detail: error.to_string(),
                        });
                    } else {
                        self.notice(format!("A message was not sent: {error}"));
                        let _ = self.stage_pause();
                    }
                }
                return DispatchProgress::Finished;
            }
        };
        // Settle a recorded attempt as unsent if its context cannot be prepared.
        // Anything this input would have used stays for the next one.
        let (guide, note) = match guide.and_then(|guide| {
            self.lost_sub_agents_note(&message)
                .map(|note| (guide, note))
        }) {
            Ok(context) => context,
            Err(error) => {
                let detail = format!("ticketd could not record what it tells the harness: {error}");
                // Nothing went out: say so, so the input is not left as possibly sent.
                self.record(vec![ChatObservation::SubmissionNotDelivered {
                    attempt_id: attempt,
                    detail: Some(detail.clone()),
                }]);
                if is_refusal(&error) {
                    self.notice(format!("A message was not sent: {detail}"));
                    let _ = self.stage_pause();
                } else {
                    self.mark_storage_failed(&error);
                }
                return DispatchProgress::Finished;
            }
        };
        if starts_turn {
            // An earlier Stop was about an earlier submission.
            self.stop_when_turn_known = false;
        }
        let preamble = if starts_turn {
            self.preamble.take()
        } else {
            None
        };
        let (link_context, link_context_silent_seq) = if carries_context {
            // A written turn can time out without having received its context.
            match self.session_context.take() {
                Some(context) => (Some(context), self.session_context_silent_link_seq.take()),
                None => self
                    .pending_link_context_transfer()
                    .map_or((None, None), |transfer| {
                        (transfer.link_context.clone(), transfer.silent_link_seq)
                    }),
            }
        } else {
            (None, None)
        };
        let (guide_title, guide_text) = match guide {
            Some(guide) => {
                let title = guide.title.escape_debug();
                let text = format!(
                    "Workflow guide for this Workspace: {title}\n\n\
                     Follow this guide for ticketd work. The person's request comes first.\n\n\
                     {}\n\nEnd of workflow guide.",
                    guide.markdown
                );
                (Some(format!("Workflow guide: {title}")), Some(text))
            }
            None => (None, None),
        };
        // What finished since their last message goes ahead of this one, in place of the
        // message ticketd would have sent.
        let finished = if self.unattended.is_none() {
            std::mem::take(&mut self.unreported)
        } else {
            Vec::new()
        };
        if !finished.is_empty() {
            self.wake_after = None;
        }
        let finished_note = self.finished_note(&finished);
        // Context, selected history and ticketd's notes go to the harness with the input;
        // the stored message stays the person's own words.
        let text = [
            link_context
                .as_deref()
                .filter(|context| !context.is_empty()),
            guide_text.as_deref(),
            preamble.as_deref(),
            note.as_ref().map(|note| note.text.as_str()),
            finished_note.as_deref(),
            (!message.text.is_empty()).then_some(message.text.as_str()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");
        let submission = Submission {
            submission: SubmissionId(attempt.clone()),
            generation,
            kind,
            text,
            attachments,
        };
        if link_context.is_some() || guide_title.is_some() {
            // An older attempt can still settle delivery without a context record.
            if self.pending_contexts.len() == MAX_PENDING_CONTEXTS {
                self.pending_contexts.pop_front();
            }
            self.pending_contexts.push_back(ContextTransfer {
                attempt_id: attempt.clone(),
                link_context,
                silent_link_seq: link_context_silent_seq,
                workflow_guide_title: guide_title,
            });
        }
        if let (false, Some(active)) = (starts_turn, &self.active) {
            self.steers.insert(
                attempt.clone(),
                SteerInFlight {
                    text: message.text.clone(),
                    turn: active.native.clone(),
                    written: false,
                },
            );
        }
        self.dispatching = Some(Dispatch {
            attempt,
            generation,
            starts_turn,
            early_rejection: None,
            preamble,
            finished,
        });
        if let Some(refusal) = self.attachment_refusal(&submission.attachments) {
            self.on_dispatched(DispatchOutcome::NotSent(refusal));
            return DispatchProgress::Finished;
        }
        let done = self.done.clone();
        let open_workspace = self.open_workspace.clone();
        let lifecycle = self.lifecycle.clone();
        let workspace_generation = self.workspace_generation;
        let admission = self
            .unattended
            .as_ref()
            .map(|agent| AutomationPromptAdmission {
                fence: agent.prompt_fence.clone(),
                open_workspace: open_workspace.clone(),
                lifecycle: lifecycle.clone(),
                workspace_generation,
                chat_id: chat.clone(),
                run_id: agent.settings.run_id.clone(),
            });
        tokio::spawn(async move {
            let attempt_id = submission.submission.0.clone();
            let outcome = timeout(
                HARNESS_CALL_TIMEOUT,
                handle.submit_with_admission(submission, admission),
            )
            .await
            .ok();
            let admission_refusal = match &outcome {
                Some(DispatchOutcome::NotSent(refusal)) if prompt_admission_refused(refusal) => {
                    Some((attempt_id.clone(), refusal.reason().to_owned()))
                }
                _ => None,
            };
            let _ = done.send(Done::Dispatched {
                attempt_id,
                outcome,
            });
            if let Some((attempt_id, detail)) = admission_refusal {
                // The actor may already be closing. Settle the known non-delivery
                // independently without delaying its dispatch completion.
                tokio::task::spawn_blocking(move || {
                    if lifecycle.serving().is_ok()
                        && let Ok(mut workspace) = open_workspace()
                        && lifecycle.serves_workspace_generation(workspace_generation)
                    {
                        let _ = workspace.record_chat_observations(
                            &chat,
                            vec![ChatObservation::SubmissionNotDelivered {
                                attempt_id,
                                detail: Some(detail),
                            }],
                        );
                    }
                });
            }
        });
        DispatchProgress::Finished
    }

    /// The note the person's message carries after sub-agents lost contact: what ticketd
    /// says to the harness about them, kept on the message so the person sees exactly it,
    /// and told once. A message that was sent before keeps the note it carried.
    fn lost_sub_agents_note(
        &mut self,
        message: &ChatMessage,
    ) -> Result<Option<ChatMessageNote>, Error> {
        if let Some(note) = &message.note {
            return Ok(Some(note.clone()));
        }
        if self.unattended.is_some() || message.role != ChatRole::User {
            return Ok(None);
        }
        let chat = self.chat_id.clone();
        let Ok((lost, lost_tasks)) = self.core(|core| {
            Ok((
                core.chat_restart_notice(&chat)?,
                core.chat_background_restart_notice(&chat)?,
            ))
        }) else {
            return Ok(None);
        };
        if lost.is_empty() && lost_tasks.is_empty() {
            return Ok(None);
        }
        let resume = self
            .adapter
            .as_ref()
            .is_some_and(|adapter| adapter.harness().sub_agents.resume);
        let titles: Vec<String> = lost.iter().map(ChatSubAgent::title).collect();
        let task_labels: Vec<String> = lost_tasks
            .iter()
            .map(background_tasks::task_label)
            .collect();
        // Sub-agents first; a note about both says both, one line each.
        let mut lines = Vec::new();
        if !lost.is_empty() {
            lines.push(lost_sub_agents_text(&titles, resume));
        }
        if !lost_tasks.is_empty() {
            lines.push(background_tasks::lost_background_tasks_text(&task_labels));
        }
        let note = ChatMessageNote {
            kind: if lost.is_empty() {
                ChatMessageNoteKind::LostBackgroundTasks
            } else {
                ChatMessageNoteKind::LostSubAgents
            },
            sub_agents: lost.into_iter().map(|record| record.native_id).collect(),
            background_tasks: lost_tasks.into_iter().map(|task| task.native_id).collect(),
            text: lines.join("\n"),
        };
        // Told with this message, whether or not it gets through: a resend carries the
        // stored note again.
        // On failure the caller records that the submission never went out before
        // marking storage failed, which stops accepting observations.
        self.core(|core| core.record_chat_message_note(&chat, &message.id, &note))?;
        self.unpublished = true;
        Ok(Some(note))
    }

    // ------------------------------------------------------------------
    // Completed adapter calls
    // ------------------------------------------------------------------

    fn on_done(&mut self, done: Done) {
        match done {
            Done::OpenCleanupComplete => {}
            Done::HistoryRead {
                cursor,
                committed,
                result,
            } => self.on_history_read(cursor, committed, result),
            Done::Dispatched {
                attempt_id,
                outcome,
            } => {
                if self
                    .dispatching
                    .as_ref()
                    .is_some_and(|dispatch| dispatch.attempt == attempt_id)
                {
                    if let Some(outcome) = outcome {
                        self.on_dispatched(outcome);
                    } else {
                        // The adapter may have written the input before it stopped answering.
                        self.on_dispatched(DispatchOutcome::Written);
                        if self.unconfirmed_start.as_ref() == Some(&attempt_id) {
                            self.unconfirmed_start = None;
                            self.unconfirmed_deadline = None;
                            self.delivery_unconfirmed(attempt_id);
                        } else {
                            self.settle_unconfirmed_steers(
                                "the harness did not reply in time",
                                Some(&attempt_id),
                            );
                        }
                    }
                }
            }
            Done::SubAgentDispatched {
                sub_agent,
                submission,
                outcome,
                reply,
            } => {
                if matches!(
                    outcome,
                    DispatchOutcome::NotSent(_) | DispatchOutcome::Rejected { .. }
                ) {
                    self.clear_sub_agent_start(&sub_agent, &submission);
                }
                let (evidence, error) = match outcome {
                    DispatchOutcome::Acknowledged { turn } => (
                        ChatSubAgentInputOutcome::Accepted {
                            native_run_id: turn.0,
                        },
                        Some(HostError::SubAgentInputUnconfirmed),
                    ),
                    DispatchOutcome::NotSent(reason) => (
                        ChatSubAgentInputOutcome::NotSent,
                        Some(HostError::SubAgentInputRefused(reason)),
                    ),
                    DispatchOutcome::Rejected { reason } => (
                        ChatSubAgentInputOutcome::NotSent,
                        Some(HostError::SubAgentInputRejected(reason)),
                    ),
                    DispatchOutcome::Written | DispatchOutcome::UnknownAfterLoss => (
                        ChatSubAgentInputOutcome::Uncertain,
                        Some(HostError::SubAgentInputUnconfirmed),
                    ),
                };
                let result = self
                    .settle_sub_agent_input(&sub_agent, &submission, evidence)
                    .and_then(|accepted| match error {
                        Some(error) if !accepted => Err(error),
                        _ => Ok(()),
                    });
                let _ = reply.send(result);
            }
            Done::Context {
                generation,
                request,
                silent_link_seq,
                context,
            } => {
                let Some(ContextRefresh::Reading {
                    request: latest,
                    retrying,
                    scope,
                }) = self.refreshing
                else {
                    return;
                };
                let current = self.runtime.as_ref().map(|runtime| runtime.generation);
                if latest != request || current != Some(generation) {
                    return;
                }
                self.refreshing = None;
                let silent_change_pending = self.runtime.as_ref().is_some_and(|runtime| {
                    match (runtime.seen_silent_link_seq, silent_link_seq) {
                        (Some(seen), Some(refresh)) => seen != refresh,
                        _ => true,
                    }
                });
                match context {
                    // Told with the next new turn, and only when it is news to the session
                    // or a silent agent change happened since the last settled refresh.
                    Ok(Some(context))
                        if self.link_context_given() != Some(context.as_str())
                            || silent_change_pending =>
                    {
                        if let Some(runtime) = &mut self.runtime {
                            runtime.seen_silent_link_seq = silent_link_seq;
                        }
                        self.set_session_context(context, silent_link_seq);
                    }
                    Ok(None) => {
                        self.session_context = None;
                        self.session_context_silent_link_seq = None;
                        if let Some(runtime) = &mut self.runtime {
                            runtime.link_context = None;
                            runtime.seen_silent_link_seq = silent_link_seq;
                        }
                    }
                    Ok(Some(_)) => {
                        if let Some(runtime) = &mut self.runtime {
                            runtime.seen_silent_link_seq = silent_link_seq;
                        }
                    }
                    Err(error) => self.context_read_failed(error, retrying, scope),
                }
            }
            Done::Interrupted {
                generation,
                outcome,
            } => {
                let current = self.runtime.as_ref().map(|runtime| runtime.generation);
                if current != Some(generation) || self.active.is_none() || self.stop.is_none() {
                    return;
                }
                self.stop = Some(match outcome {
                    InterruptOutcome::Acknowledged => StopState::Acknowledged,
                    InterruptOutcome::NotSent(_) | InterruptOutcome::Unconfirmed => {
                        StopState::Unconfirmed
                    }
                });
            }
            Done::TaskStopsRefused { generation, tasks } => {
                if self.runtime.as_ref().map(|runtime| runtime.generation) == Some(generation) {
                    self.unmark_stopping(&tasks);
                }
            }
            Done::Responded {
                interaction_id,
                response,
                outcome,
                reply,
            } => {
                let (state, result) = match outcome {
                    RespondOutcome::Sent => (ChatInteractionState::Answered, Ok(())),
                    RespondOutcome::NotSent(_) => (
                        ChatInteractionState::Expired,
                        Err(HostError::InteractionExpired),
                    ),
                    // The loss itself expires the request; the answer may have arrived.
                    RespondOutcome::UnknownAfterLoss => {
                        let _ = reply.send(Err(HostError::ContactLost));
                        return;
                    }
                };
                if self.interactions.remove(&interaction_id).is_some() {
                    self.record(vec![ChatObservation::InteractionResolved {
                        interaction_id,
                        state,
                        response: (state == ChatInteractionState::Answered).then_some(response),
                    }]);
                }
                let _ = reply.send(result);
            }
            Done::SettingChanged {
                generation,
                setting,
                value,
                outcome,
            } => {
                let Some(runtime) = self
                    .runtime
                    .as_mut()
                    .filter(|runtime| runtime.generation == generation)
                else {
                    return;
                };
                if outcome == SettingOutcome::Applied
                    && let Some(reported) = runtime
                        .settings
                        .as_mut()
                        .and_then(|settings| settings.get_mut(setting))
                {
                    reported.current = Some(value.clone());
                }
                // A later change of the same setting replaced this one.
                let Some(change) = runtime.setting_changes.iter_mut().find(|change| {
                    change.setting == setting
                        && change.value == value
                        && change.state == SettingChangeState::Sent
                }) else {
                    return;
                };
                change.state = SettingChangeState::Done(outcome.clone());
                if setting == SettingKey::Permission {
                    if outcome == SettingOutcome::ReopenSession {
                        self.reopen_for_permission = Some(value);
                    } else if outcome == SettingOutcome::Applied {
                        // The harness already runs it: unsaved, this process still opens
                        // the next session with it.
                        if self.record_permission(&value).is_err() {
                            self.start_settings.permission = Some(value);
                        }
                    } else {
                        // Nothing runs on a mode the person left: the queue waits for
                        // them, and the dock says why the change did not take.
                        self.hold_queue();
                    }
                }
            }
        }
    }

    fn on_opened(&mut self, opened: FinishedOpen) {
        let FinishedOpen {
            generation,
            result,
            accepted,
            context,
            previous_context,
            task_runs,
        } = opened;
        let Some(opening) = self
            .opening
            .take_if(|opening| opening.generation == generation)
        else {
            return;
        };
        let _ = accepted.send(());
        let result = match result {
            Ok(opened) => {
                self.start_settings = StartSettings::default();
                self.permission_restart_pending = false;
                self.task_runs = task_runs;
                let silent_changed_since_context =
                    match (&previous_context, opening.silent_link_seq) {
                        (Some(previous), Some(seq)) => {
                            let baseline = previous.silent_link_seq.unwrap_or(previous.position);
                            seq > baseline
                        }
                        (Some(_), None) => true,
                        _ => false,
                    };
                let previous_context_text = previous_context.map(|previous| previous.input);
                let workflow_guide_given = previous_context_text.is_some();
                let link_context: Option<Arc<str>> = previous_context_text
                    .filter(|text| !text.is_empty())
                    .map(Arc::from);
                self.runtime = Some(Runtime {
                    generation,
                    execution_folder: opening.execution_folder,
                    worktree_use: opening.worktree_use,
                    run: Uuid::new_v4().to_string(),
                    handle: opened.runtime,
                    events: opened.events,
                    capabilities: opened.capabilities,
                    origin: opening.origin,
                    native_session: opening.native_session,
                    turns: HashSet::new(),
                    sub_agent_direct_input: HashSet::new(),
                    sub_agent_starts: HashMap::new(),
                    tools: HashSet::new(),
                    shell_windows: HashSet::new(),
                    said: HashSet::new(),
                    context: None,
                    workflow_guide_given,
                    link_context,
                    seen_silent_link_seq: opening.silent_link_seq,
                    compacted_at: None,
                    settings: None,
                    setting_changes: Vec::new(),
                    commands: Vec::new(),
                });
                if opening.preamble.is_some() {
                    self.preamble = opening.preamble;
                }
                match context {
                    Ok(Some(context))
                        if opening.origin == ChatSessionOrigin::NativeResume
                            && !silent_changed_since_context
                            && self.link_context_given() == Some(context.as_str()) => {}
                    Ok(Some(context)) => self.set_session_context(context, opening.silent_link_seq),
                    Ok(None) => {
                        self.session_context = None;
                        self.session_context_silent_link_seq = None;
                        if let Some(runtime) = &mut self.runtime {
                            runtime.link_context = None;
                        }
                    }
                    Err(error) => {
                        if silent_changed_since_context && let Some(runtime) = &mut self.runtime {
                            runtime.seen_silent_link_seq = None;
                        }
                        self.notice(format!(
                            "ticketd could not prepare this Chat's context: {error}"
                        ));
                        self.schedule_context_retry(ContextRefreshScope::LinkedInput);
                    }
                }
                if let Some(scope) = opening.context_changed
                    && !self.closing
                {
                    self.refresh_context(scope);
                }
                self.problem = None;
                Ok(())
            }
            Err(problem) => {
                // A handoff can arrive during the open, remain queued across retries,
                // or be explicitly resent after uncertain delivery.
                let can_open_fresh = problem.kind == crate::ProblemKind::NativeHistoryUnavailable
                    && opening.origin == ChatSessionOrigin::NativeResume
                    && !self.permission_restart_pending
                    && matches!(
                        self.core(|core| {
                            if let Some(input) = &self.resend
                                && core.is_review_handoff(&input.id)?
                            {
                                return Ok(true);
                            }
                            core.has_queued_review_handoff(&self.chat_id)
                        }),
                        Ok(false)
                    );
                if can_open_fresh
                    && self.native_history_only()
                    && let Ok(chat) = self.core(|core| core.chat(&self.chat_id))
                {
                    self.notice(
                        "The harness could not resume its history. The Chat will continue in a new session.".to_owned(),
                    );
                    self.open(
                        &chat,
                        SessionStart::New,
                        ChatSessionOrigin::New,
                        None,
                        opening.reply,
                    );
                    return;
                }
                // A take-over: Codex records a thread id when it starts one but keeps nothing until
                // the first turn runs, so a Chat whose session never completed a turn (a run
                // taken over early) has nothing to resume: open a fresh session, with
                // the same reply, rather than a dead Chat (#387 6A1).
                if can_open_fresh
                    && self.unattended.is_none()
                    && self
                        .core(|core| core.chat_ran_an_automation_agent(&self.chat_id))
                        .unwrap_or(false)
                    && self.never_completed_a_turn()
                    && let Ok(chat) = self.core(|core| core.chat(&self.chat_id))
                {
                    self.open(
                        &chat,
                        SessionStart::New,
                        ChatSessionOrigin::New,
                        opening.preamble,
                        opening.reply,
                    );
                    return;
                }
                self.pause(ChatProblem::OpenFailed {
                    problem: problem.clone(),
                    native_resume: opening.origin == ChatSessionOrigin::NativeResume,
                });
                Err(HostError::Harness(problem))
            }
        };
        if let Some(reply) = opening.reply {
            let _ = reply.send(result);
        }
    }

    /// Whether no turn of this Chat ever completed, so the harness may have kept nothing.
    /// Unreadable counts as having completed one.
    fn never_completed_a_turn(&self) -> bool {
        const SCAN: usize = 200;
        self.core(|core| core.chat_snapshot(&self.chat_id, SCAN))
            .is_ok_and(|snapshot| {
                !snapshot.earlier
                    && !snapshot.items.iter().any(|item| {
                        matches!(item, ticketd_core::ChatItem::Turn(turn) if turn.state == ChatTurnState::Completed)
                    })
            })
    }

    /// Maps what the adapter observed about one submission to core observations. An
    /// outcome that arrives after its runtime was lost still settles the same attempt,
    /// but can no longer start a turn.
    fn on_dispatched(&mut self, outcome: DispatchOutcome) {
        let Some(mut dispatch) = self.dispatching.take() else {
            return;
        };
        let attempt_id = dispatch.attempt.clone();
        let current = self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.generation == dispatch.generation);
        // A rejection can reach the event stream before the write task reports back.
        let outcome = match (outcome, dispatch.early_rejection.take()) {
            (DispatchOutcome::Written | DispatchOutcome::UnknownAfterLoss, Some(reason)) => {
                DispatchOutcome::Rejected { reason }
            }
            (outcome, _) => outcome,
        };
        if is_wake(&attempt_id) {
            self.on_wake_dispatched(attempt_id, current, outcome);
            return;
        }
        // Only a written steer with no answer stays open; every other outcome settles it.
        if !(current && matches!(outcome, DispatchOutcome::Written)) {
            self.steers.remove(&attempt_id);
        }
        match outcome {
            DispatchOutcome::NotSent(refusal) => {
                let detail = refusal.reason().to_owned();
                self.record(vec![ChatObservation::SubmissionNotDelivered {
                    attempt_id,
                    detail: Some(detail.clone()),
                }]);
                let admission_refused = prompt_admission_refused(&refusal);
                if current && admission_refused {
                    self.problem = Some(match refusal {
                        Refusal::AutomationPromptOwnershipUnavailable => {
                            ChatProblem::StorageFailed {
                                detail: detail.clone(),
                            }
                        }
                        _ => ChatProblem::DispatchRefused {
                            detail: detail.clone(),
                        },
                    });
                }
                self.not_accepted(dispatch, current && !admission_refused, detail);
            }
            DispatchOutcome::Rejected { reason } => {
                self.record(vec![ChatObservation::SubmissionRejected {
                    attempt_id,
                    detail: Some(reason.clone()),
                }]);
                self.not_accepted(dispatch, current, reason);
            }
            DispatchOutcome::Written => {
                if current && !dispatch.starts_turn {
                    // The turn the steer joined can have ended before this was handled.
                    let ended = self.steers.get(&attempt_id).is_some_and(|steer| {
                        self.active
                            .as_ref()
                            .is_none_or(|active| active.native != steer.turn)
                    });
                    if ended {
                        self.settle_unconfirmed_steers("the turn ended", Some(&attempt_id));
                    } else if let Some(steer) = self.steers.get_mut(&attempt_id) {
                        steer.written = true;
                    }
                }
                if current && dispatch.starts_turn && self.active.is_none() {
                    self.unconfirmed_start = Some(attempt_id);
                    self.unconfirmed_deadline =
                        Some(Instant::now() + DELIVERY_CONFIRMATION_TIMEOUT);
                }
            }
            DispatchOutcome::Acknowledged { turn } => {
                let mut observations = vec![ChatObservation::SubmissionAcknowledged {
                    attempt_id: attempt_id.clone(),
                }];
                if current && let Some(turn_id) = self.turn(&turn, &mut observations) {
                    self.submission_processing(attempt_id, turn_id, &mut observations);
                }
                self.record(observations);
            }
            DispatchOutcome::UnknownAfterLoss => {
                let detail = "contact was lost before the harness replied".to_owned();
                self.record(vec![ChatObservation::SubmissionUncertain {
                    attempt_id,
                    detail: Some(detail.clone()),
                }]);
                // The loss may have been seen first, with nothing else in flight: it
                // was not a quiet end, since this input may have reached the harness.
                if self.problem.is_none() {
                    self.pause(ChatProblem::RuntimeLost { detail });
                }
            }
        }
    }

    /// Non-acceptance is established, so the input is back in the queue. Steering then
    /// simply waits its turn; a refused new turn pauses the queue instead of retrying.
    fn not_accepted(&mut self, dispatch: Dispatch, current: bool, detail: String) {
        if dispatch.preamble.is_some() {
            self.preamble = dispatch.preamble;
        }
        if !dispatch.finished.is_empty() {
            // Not told after all, whatever finished meanwhile: for a sub-agent in both,
            // the newer result is the one that stands.
            let newer = std::mem::take(&mut self.unreported);
            let mut merged: Vec<Finished> = dispatch
                .finished
                .into_iter()
                .filter(|old| newer.iter().all(|new| new.native != old.native))
                .collect();
            merged.extend(newer);
            self.unreported = merged;
            self.wake_after
                .get_or_insert_with(|| Instant::now() + WAKE_SETTLE);
        }
        self.restore_rejected_context(&dispatch.attempt);
        if dispatch.starts_turn {
            self.stop_when_turn_known = false;
            if self.active.is_none() {
                self.stop = None;
            }
            if current {
                self.pause(ChatProblem::DispatchRefused { detail });
            }
        }
    }

    /// A turn ended, or contact was lost, while steers sent into it had no answer. The
    /// harness may or may not have taken them, so they are recorded as uncertain, never
    /// sent again by ticketd, and the person is told which ones to decide about.
    ///
    /// `only` limits this to one steer. A stop settles the steers of the turn it stopped,
    /// written or not, since it can come before a write's outcome. A turn that ended on
    /// its own settles the written ones; the rest settle when their write outcome shows
    /// the turn was over. A steer belongs to the turn it joined, never to a later stop.
    fn settle_unconfirmed_steers(&mut self, cause: &str, only: Option<&str>) {
        self.settle_steers(cause, |attempt_id, _| {
            only.is_none_or(|only| only == attempt_id)
        });
    }

    fn settle_turn_steers(&mut self, cause: &str, turn: &NativeTurnId, written_only: bool) {
        self.settle_steers(cause, |_, steer| {
            steer.turn == *turn && (steer.written || !written_only)
        });
    }

    fn settle_steers(&mut self, cause: &str, settles: impl Fn(&str, &SteerInFlight) -> bool) {
        let mut open: Vec<String> = self
            .steers
            .iter()
            .filter(|(attempt_id, steer)| settles(attempt_id, steer))
            .map(|(attempt_id, _)| attempt_id.clone())
            .collect();
        open.sort();
        for attempt_id in open {
            let Some(steer) = self.steers.remove(&attempt_id) else {
                continue;
            };
            let detail = format!("{cause} before the harness confirmed this steer");
            self.record(vec![ChatObservation::SubmissionUncertain {
                attempt_id,
                detail: Some(detail),
            }]);
            let words = notice_excerpt(&steer.text);
            self.notice(format!(
                "The steer \"{words}\" may not have reached the harness when {cause}. It was \
                 not sent again; send it again if you still want it."
            ));
        }
    }

    fn restore_rejected_context(&mut self, attempt_id: &str) {
        if let Some(index) = self
            .pending_contexts
            .iter()
            .position(|transfer| transfer.attempt_id == attempt_id)
            && let Some(transfer) = self.pending_contexts.remove(index)
            && let Some(link_context) = transfer.link_context
            && self
                .pending_contexts
                .range(index..)
                .all(|later| later.link_context.is_none())
            && self.session_context.is_none()
        {
            self.session_context = Some(link_context);
            self.session_context_silent_link_seq = transfer.silent_link_seq;
        }
    }

    // ------------------------------------------------------------------
    // Runtime events
    // ------------------------------------------------------------------

    /// The record ID of a native turn, starting the turn if this is its first sighting.
    /// `None` when the event names a turn that cannot be the active one.
    fn turn(
        &mut self,
        native: &NativeTurnId,
        observations: &mut Vec<ChatObservation>,
    ) -> Option<String> {
        self.turn_by(native, None, observations)
    }

    /// As [`Self::turn`], and a turn seen for the first time says who started it when the
    /// person did not.
    fn turn_by(
        &mut self,
        native: &NativeTurnId,
        origin: Option<TurnOrigin>,
        observations: &mut Vec<ChatObservation>,
    ) -> Option<String> {
        if self.pending_runtime_loss.is_some() {
            // Storage recovery owns the last observed end while the runtime closes.
            return None;
        }
        let runtime = self.runtime.as_mut()?;
        let turn_id = format!("{}:{}", runtime.run, native.0);
        if runtime.turns.contains(&native.0) {
            return Some(turn_id);
        }
        if self.active.is_some() {
            return None;
        }
        // The first turn after ticketd's wake message is the one that message started.
        let origin = origin.or_else(|| {
            self.wake_sent.take().map(|sub_agent| TurnOrigin {
                by: TurnStarter::Ticketd,
                sub_agent,
            })
        });
        runtime.turns.insert(native.0.clone());
        if origin.is_none()
            && let Some(unattended) = &self.unattended
        {
            let _ = unattended.turn_id.set(turn_id.clone());
        }
        self.turn_start = Some(self.persistence.receipt_reader.capture(turn_id.clone()));
        observations.push(ChatObservation::TurnStarted {
            turn_id: turn_id.clone(),
            native_turn_id: Some(native.0.clone()),
            origin: origin.as_ref().map(|origin| ChatTurnOrigin {
                by: match origin.by {
                    TurnStarter::Harness => ChatTurnStarter::Harness,
                    TurnStarter::Ticketd => ChatTurnStarter::Ticketd,
                },
                sub_agent: origin.sub_agent.as_ref().map(|agent| agent.0.clone()),
            }),
        });
        // The main agent resumed: the grace for it to do so is over.
        self.wake_until = None;
        self.active = Some(ActiveTurn {
            turn_id: turn_id.clone(),
            native: native.clone(),
            by_itself: origin.is_some(),
            span: tracing::info_span!("chat_turn"),
        });
        self.unconfirmed_start = None;
        if self.stop_when_turn_known {
            self.stop_when_turn_known = false;
            self.interrupt();
        }
        Some(turn_id)
    }

    fn submission_processing(
        &mut self,
        attempt_id: String,
        turn_id: String,
        observations: &mut Vec<ChatObservation>,
    ) {
        if is_wake(&attempt_id) {
            // ticketd's own message has no stored message to settle.
            return;
        }
        if let Some(index) = self
            .pending_contexts
            .iter()
            .position(|transfer| transfer.attempt_id == attempt_id)
            && let Some(runtime) = &mut self.runtime
            && let Some(transfer) = self.pending_contexts.remove(index)
        {
            let link_context = transfer.link_context;
            if let Some(context) = &link_context {
                // Older link transfers cannot replace a newer confirmed one.
                self.pending_contexts.drain(..index);
                runtime.link_context = Some(context.clone());
            }
            if link_context.is_some() || !runtime.workflow_guide_given {
                runtime.workflow_guide_given = true;
                let tool_id = format!("{turn_id}:ticketd-context");
                observations.push(ChatObservation::Tool {
                    tool_id: tool_id.clone(),
                    turn_id: Some(turn_id.clone()),
                    owner: ChatOwner::Main,
                    name: CONTEXT_RECORD_NAME.to_owned(),
                    input: link_context.as_deref().unwrap_or_default().to_owned(),
                    state: ChatToolState::Completed,
                    output: transfer.workflow_guide_title,
                });
                if link_context.is_some()
                    && let Some(silent_link_seq) = transfer.silent_link_seq
                {
                    observations.push(ChatObservation::LinkContextRecorded {
                        tool_id,
                        silent_link_seq,
                    });
                }
            }
        }
        observations.push(ChatObservation::SubmissionProcessing {
            attempt_id,
            turn_id,
        });
    }

    /// The Turn in progress, for the work done on its behalf; the Chat's own span when none is.
    fn turn_span(&self) -> tracing::Span {
        self.active
            .as_ref()
            .map_or_else(tracing::Span::current, |active| active.span.clone())
    }

    fn on_event(&mut self, event: Option<RuntimeEvent>) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let Some(event) = event else {
            return self.on_loss("the connection to the harness ended".to_owned());
        };
        if event.generation != runtime.generation {
            return;
        }
        let (run, origin, generation) = (runtime.run.clone(), runtime.origin, runtime.generation);
        let mut observations = Vec::new();
        match event.kind {
            EventKind::SessionIdentified { native_session } => {
                self.record(vec![ChatObservation::SessionIdentified {
                    native_session_id: native_session.0.clone(),
                    origin,
                }]);
                if let Some(runtime) = &mut self.runtime {
                    runtime.native_session = Some(native_session);
                }
            }
            EventKind::SubmissionEvidence {
                submission,
                evidence,
            } => {
                let attempt_id = submission.0;
                self.steers.remove(&attempt_id);
                let unconfirmed = self.unconfirmed_start.as_ref() == Some(&attempt_id);
                if unconfirmed {
                    self.unconfirmed_start = None;
                }
                if is_wake(&attempt_id) {
                    // ticketd's own message: no stored message to settle, only its turn.
                    match evidence {
                        DeliveryEvidence::Acknowledged { turn }
                        | DeliveryEvidence::Processing { turn } => {
                            self.turn(&turn, &mut observations);
                            self.record_if_any(observations);
                        }
                        DeliveryEvidence::Rejected { reason } => {
                            if self.active.is_none() {
                                self.wake_failed(&reason);
                            }
                        }
                    }
                    return;
                }
                match evidence {
                    DeliveryEvidence::Acknowledged { turn } => {
                        observations.push(ChatObservation::SubmissionAcknowledged {
                            attempt_id: attempt_id.clone(),
                        });
                        if let Some(turn_id) = self.turn(&turn, &mut observations) {
                            self.submission_processing(attempt_id, turn_id, &mut observations);
                        }
                    }
                    DeliveryEvidence::Processing { turn } => {
                        if let Some(turn_id) = self.turn(&turn, &mut observations) {
                            self.submission_processing(attempt_id, turn_id, &mut observations);
                        }
                    }
                    DeliveryEvidence::Rejected { reason } => {
                        observations.push(ChatObservation::SubmissionRejected {
                            attempt_id: attempt_id.clone(),
                            detail: Some(reason.clone()),
                        });
                        self.restore_rejected_context(&attempt_id);
                        if unconfirmed {
                            self.stop_when_turn_known = false;
                            self.pause(ChatProblem::DispatchRefused { detail: reason });
                        } else if let Some(dispatch) = &mut self.dispatching
                            && dispatch.starts_turn
                            && dispatch.attempt == attempt_id
                        {
                            dispatch.early_rejection = Some(reason);
                        }
                    }
                }
                self.record(observations);
            }
            EventKind::TurnStarted { turn, origin } => {
                self.turn_by(&turn, origin, &mut observations);
                self.record(observations);
            }
            EventKind::TextDelta { turn, item, text } => {
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return;
                };
                self.record_if_any(observations);
                let message_id = format!("{run}:{}", item.0);
                let buffered: usize = self.text.iter().map(|buffer| buffer.text.len()).sum();
                if text.len() > TEXT_BUFFER_BYTES.saturating_sub(buffered) {
                    self.lose_stop_checkpoint_prefix();
                    self.storage_failed =
                        Some("The Harness response exceeded the Chat history limit.".into());
                    return;
                }
                match self.text.iter_mut().find(|b| b.message_id == message_id) {
                    Some(buffer) => buffer.text.push_str(&text),
                    None => self.text.push(TextBuffer {
                        message_id,
                        turn_id,
                        text,
                        follows: self.accepted,
                        shown: 0,
                        saved: 0,
                    }),
                }
                let now = Instant::now();
                self.show_text_at.get_or_insert(now + TEXT_UPDATE_INTERVAL);
                self.checkpoint_at
                    .get_or_insert(now + TEXT_CHECKPOINT_INTERVAL);
                if self
                    .text
                    .iter()
                    .map(|buffer| buffer.text.len() - buffer.saved)
                    .sum::<usize>()
                    >= TEXT_CHECKPOINT_BYTES
                {
                    self.record(Vec::new());
                }
            }
            EventKind::MessageCompleted { turn, item, text } => {
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return;
                };
                let message_id = format!("{run}:{}", item.0);
                // The final text is authoritative and replaces the streamed deltas.
                self.text.retain(|buffer| buffer.message_id != message_id);
                observations.push(ChatObservation::AssistantText {
                    message_id,
                    turn_id: Some(turn_id),
                    owner: ChatOwner::Main,
                    text,
                    complete: true,
                });
                self.record(observations);
            }
            EventKind::ToolUpdated {
                turn,
                item,
                title,
                status,
                output,
                detail,
            } => {
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return;
                };
                self.on_tool(
                    &run,
                    Some(turn_id),
                    ChatOwner::Main,
                    item,
                    title,
                    status,
                    output,
                    detail,
                    observations,
                );
            }
            EventKind::SubAgentToolUpdated {
                sub_agent,
                item,
                title,
                status,
                output,
                detail,
            } => {
                // A sub-agent's Step belongs to the turn that is active, if one is, and
                // opens none.
                let turn_id = self.active.as_ref().map(|active| active.turn_id.clone());
                self.on_tool(
                    &run,
                    turn_id,
                    ChatOwner::SubAgent {
                        native_id: sub_agent.0,
                    },
                    item,
                    title,
                    status,
                    output,
                    detail,
                    observations,
                );
            }
            EventKind::SubAgentMessage {
                sub_agent,
                item,
                text,
            } => {
                if let Some(note) = self.sub_agent_notes.get_mut(&sub_agent.0) {
                    note.report = Some(text.clone());
                }
                // Said in the turn that is active, if one is; it opens none.
                let turn_id = self.active.as_ref().map(|active| active.turn_id.clone());
                observations.push(ChatObservation::AssistantText {
                    message_id: format!("{run}:{}:{}", sub_agent.0, item.0),
                    turn_id,
                    owner: ChatOwner::SubAgent {
                        native_id: sub_agent.0,
                    },
                    text,
                    complete: true,
                });
                self.record(observations);
            }
            EventKind::SubAgentReasoningUpdated {
                sub_agent,
                run: native_run,
                item,
                running,
                started_at,
                ended_at,
                text,
            } => {
                let record = ReasoningRecord {
                    running,
                    started_at,
                    ended_at,
                    text,
                    heading: None,
                };
                let state = if running {
                    ChatToolState::Running
                } else {
                    ChatToolState::Completed
                };
                let id = format!(
                    "{run}:reasoning:{}:{}:{}",
                    sub_agent.0,
                    native_run.as_deref().unwrap_or("-"),
                    item.0
                );
                self.sub_agent_record(sub_agent, id, REASONING_RECORD_NAME, &record, state);
            }
            EventKind::SubAgentFilesChanged {
                sub_agent,
                run: native_run,
                files,
            } => {
                let id = format!(
                    "{run}:files:{}:{}",
                    sub_agent.0,
                    native_run.as_deref().unwrap_or("-")
                );
                let record = FilesRecord::from(files.as_slice());
                self.sub_agent_record(
                    sub_agent,
                    id,
                    FILES_RECORD_NAME,
                    &record,
                    ChatToolState::Completed,
                );
            }
            EventKind::BackgroundTaskStarted(start) => self.task_started(start, &run),
            EventKind::BackgroundTaskUpdated(update) => self.task_updated(update, &run),
            EventKind::BackgroundTaskProgress(progress) => self.task_progress(progress),
            EventKind::BackgroundTaskOutputDelta(delta) => self.task_output(delta),
            EventKind::BackgroundTaskEnded(end) => self.task_ended(end),
            EventKind::BackgroundTasksSnapshot(snapshot) => self.task_snapshot(snapshot, &run),
            EventKind::SubAgentDirectInput {
                sub_agent,
                available,
            } => {
                if let Some(runtime) = &mut self.runtime {
                    if available {
                        runtime.sub_agent_direct_input.insert(sub_agent.0);
                    } else {
                        runtime.sub_agent_direct_input.remove(&sub_agent.0);
                    }
                }
            }
            EventKind::SubAgentStartInvalidated {
                sub_agent,
                submission,
            } => self.clear_sub_agent_start(&sub_agent, &submission),
            EventKind::SubAgentInputAccepted {
                sub_agent,
                submission,
                run,
                launch_confirmed,
            } => {
                if launch_confirmed {
                    self.clear_sub_agent_start(&sub_agent, &submission);
                }
                let _ = self.settle_sub_agent_input(
                    &sub_agent,
                    &submission,
                    ChatSubAgentInputOutcome::Accepted {
                        native_run_id: run.0,
                    },
                );
            }
            EventKind::SubAgentInputEnded {
                sub_agent,
                submission,
                run,
                outcome,
                detail,
            } => {
                self.clear_sub_agent_start(&sub_agent, &submission);
                let (state, stopped_by) = sub_agent_ending(outcome);
                let _ = self.settle_sub_agent_input(
                    &sub_agent,
                    &submission,
                    ChatSubAgentInputOutcome::AcceptedEnded {
                        native_run_id: run.0,
                        state,
                        stopped_by,
                        detail,
                    },
                );
            }
            EventKind::SubAgentInputRejected {
                sub_agent,
                submission,
            } => {
                self.clear_sub_agent_start(&sub_agent, &submission);
                let _ = self.settle_sub_agent_input(
                    &sub_agent,
                    &submission,
                    ChatSubAgentInputOutcome::NotSent,
                );
            }
            EventKind::SubAgentDirectInputRefreshNeeded(sub_agent) => {
                self.refresh_sub_agent_direct_input(sub_agent);
            }
            EventKind::SubAgentStarted(mut start) => {
                self.name_the_model(&mut start.native);
                if start.run.is_some() {
                    self.refresh_sub_agent_direct_input(start.sub_agent.clone());
                }
                self.sub_agents
                    .insert(start.sub_agent.0.clone(), start.background);
                if let Some(run) = &start.run {
                    self.sub_agent_runs
                        .insert(start.sub_agent.0.clone(), run.clone());
                }
                // Something runs again: the main agent is not about to resume alone, and a
                // sub-agent that runs again has nothing to be told yet.
                self.wake_until = None;
                self.unreported
                    .retain(|finished| finished.native != start.sub_agent.0);
                if self.unreported.is_empty() {
                    self.wake_after = None;
                }
                let note = self
                    .sub_agent_notes
                    .entry(start.sub_agent.0.clone())
                    .or_insert_with(|| SubAgentNote {
                        parent: None,
                        title: "Sub-agent".to_owned(),
                        report: None,
                        spawned_in: None,
                    });
                note.parent = start.parent.as_ref().map(|parent| parent.0.clone());
                let main_turn = if start.started_by_person {
                    None
                } else {
                    self.active.as_ref().map(|active| active.turn_id.clone())
                };
                note.spawned_in.clone_from(&main_turn);
                if let Some(title) = ticketd_core::sub_agent_title(&start.native) {
                    note.title = title;
                }
                observations.push(ChatObservation::SubAgentStarted {
                    native_id: start.sub_agent.0,
                    parent: start.parent.map(|parent| parent.0),
                    tool_id: start.tool.map(|item| format!("{run}:{}", item.0)),
                    turn_id: main_turn,
                    native_run_id: start.run,
                    background: start.background,
                    payload: start.native.to_string(),
                });
                self.record(observations);
            }
            EventKind::SubAgentUpdated {
                sub_agent,
                run: native_run_id,
                background,
                mut native,
            } => {
                if let Some(native) = &mut native {
                    self.name_the_model(native);
                }
                if let (Some(background), Some(running)) = (
                    background.filter(|_| !self.late_sub_agent_run(&sub_agent.0, &native_run_id)),
                    self.sub_agents.get_mut(&sub_agent.0),
                ) {
                    *running = background;
                }
                if let (Some(title), Some(note)) = (
                    native.as_ref().and_then(ticketd_core::sub_agent_title),
                    self.sub_agent_notes.get_mut(&sub_agent.0),
                ) {
                    note.title = title;
                }
                self.record(vec![ChatObservation::SubAgentUpdated {
                    native_id: sub_agent.0,
                    native_run_id,
                    background,
                    payload: native.map(|native| native.to_string()),
                }]);
            }
            EventKind::SubAgentEnded {
                sub_agent,
                run: native_run_id,
                outcome,
                detail,
            } => {
                let late = self.late_sub_agent_run(&sub_agent.0, &native_run_id);
                if !late {
                    self.sub_agent_ended(&sub_agent.0, &outcome);
                }
                let (state, stopped_by) = sub_agent_ending(outcome);
                // An earlier run's late end says nothing of what a resumed run asked.
                let mut observations = if late {
                    Vec::new()
                } else {
                    self.withdraw_asked_by(Some(&sub_agent.0))
                };
                observations.push(ChatObservation::SubAgentEnded {
                    native_id: sub_agent.0,
                    native_run_id,
                    state,
                    stopped_by,
                    stop_reason: None,
                    detail,
                });
                self.record(observations);
            }
            EventKind::InteractionRequested(request) => {
                self.on_interaction(&run, generation, request, observations);
            }
            EventKind::InteractionResolved {
                request,
                resolution,
            } => {
                let interaction_id = format!("{run}:request:{}", request.0);
                // The harness may confirm an answer before writing it returns: the
                // answer being written is what was chosen.
                let answering = self
                    .interactions
                    .remove(&interaction_id)
                    .and_then(|live| live.answering);
                let (state, response) = match resolution {
                    InteractionResolution::Answered => (ChatInteractionState::Answered, answering),
                    InteractionResolution::Withdrawn => (ChatInteractionState::Expired, None),
                };
                self.record(vec![ChatObservation::InteractionResolved {
                    interaction_id,
                    state,
                    response,
                }]);
            }
            EventKind::TurnEvidence { turn, evidence } => {
                self.turn_evidence = Some((turn, evidence));
            }
            EventKind::TurnEnded {
                turn,
                outcome,
                submissions,
            } => {
                let observed_at = Instant::now();
                let evidence = match self.turn_evidence.take() {
                    Some((evidenced, evidence)) if evidenced == turn => evidence,
                    _ => TurnEvidence::default(),
                };
                let outcome = settle(outcome, &evidence);
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return;
                };
                let is_active = self.active.as_ref().is_some_and(|a| a.turn_id == turn_id);
                let receipt =
                    is_active.then(|| self.persistence.receipt_reader.capture(turn_id.clone()));
                for submission in submissions {
                    self.steers.remove(&submission.0);
                    if self.unconfirmed_start.as_ref() == Some(&submission.0) {
                        self.unconfirmed_start = None;
                    }
                    self.submission_processing(submission.0, turn_id.clone(), &mut observations);
                }
                // The harness ended the turn, so text it streamed without a final copy
                // is all there is: it is kept whole. Only lost contact leaves a response
                // cut off.
                let (ended, streaming) = std::mem::take(&mut self.text)
                    .into_iter()
                    .partition(|buffer| buffer.turn_id == turn_id);
                self.text = streaming;
                observations.extend(ended.into_iter().map(|buffer: TextBuffer| {
                    ChatObservation::AssistantText {
                        message_id: buffer.message_id,
                        turn_id: Some(buffer.turn_id),
                        owner: ChatOwner::Main,
                        text: buffer.text,
                        complete: true,
                    }
                }));
                // A turn the person stopped is theirs to have stopped, even when the
                // harness ends it as completed (Codex can, once interrupted).
                let stopped = self.stop.is_some() && is_active;
                let ending = match outcome {
                    TurnOutcome::Completed if stopped => self
                        .shut_down_for
                        .map_or(TurnEnding::StoppedByPerson, TurnEnding::StoppedByTicketd),
                    TurnOutcome::Completed => TurnEnding::Completed,
                    TurnOutcome::Interrupted if self.stopping_for_person.is_some() => {
                        TurnEnding::StoppedByPerson
                    }
                    TurnOutcome::Interrupted => self
                        .shut_down_for
                        .map_or(TurnEnding::StoppedByPerson, TurnEnding::StoppedByTicketd),
                    TurnOutcome::Failed(problem) => TurnEnding::failed(&problem),
                };
                // Queued input does not follow a turn that did not complete. A
                // take-over ends the agent's turn for the person, who is about to
                // send (#387 M2): their Chat's queue is not paused for it.
                // A turn the harness or ticketd started is not one the person is waiting on:
                // its failure shows, and notifies, but pauses nothing of theirs.
                let by_itself = is_active && self.active.as_ref().is_some_and(|a| a.by_itself);
                let pause_queue = ending != TurnEnding::Completed
                    && self.shut_down_for != Some(StopReason::TakenOver)
                    && !by_itself;
                if let Some(receipt) = receipt {
                    self.observe_ending(&turn_id, &ending, observed_at);
                    let mut preceding = self.observation_batch(observations);
                    preceding.push(ending.observation(turn_id.clone()));
                    preceding.push(ChatObservation::CaptureAgentChanges {
                        turn_id: turn_id.clone(),
                    });
                    let mut batch = ChatObservationBatch::new(self.chat_id.clone(), preceding);
                    batch.turn_start = self.turn_start.take();
                    batch.turn_end = Some(receipt);
                    batch.pause_queue = pause_queue;
                    self.record_observed_ending(batch, turn_id.clone());
                } else {
                    observations.push(ending.observation(turn_id.clone()));
                    self.record(observations);
                }
                self.text.retain(|buffer| buffer.turn_id != turn_id);
                self.interactions
                    .retain(|_, live| live.turn_id.as_ref() != Some(&turn_id));
                if stopped {
                    self.settle_turn_steers("the turn was stopped", &turn, false);
                } else {
                    self.settle_turn_steers("the turn ended", &turn, true);
                }
                if is_active {
                    // A sub-agent in the foreground ended with its turn. When the person
                    // stopped the turn, every sub-agent still running was stopped with it.
                    self.sub_agents.retain(|_, background| *background);
                    // Takeover also shows Stop in the dock. Its remaining background
                    // sub-agents are attributed to ticketd once closing is confirmed.
                    if stopped && self.shut_down_for != Some(StopReason::TakenOver) {
                        self.end_sub_agents_stopped(&mut Vec::new(), None);
                    }
                    self.active = None;
                    self.stop = None;
                    self.stop_deadline = None;
                    if pause_queue {
                        self.queue_paused = true;
                        self.direct.clear();
                    }
                }
            }
            EventKind::RuntimeLost {
                exit_code,
                diagnostics,
            } => {
                let exit = exit_code.map_or_else(String::new, |code| format!(", exit code {code}"));
                let reason = if diagnostics.is_empty() {
                    String::new()
                } else {
                    format!(": {diagnostics}")
                };
                self.on_loss(format!("the harness process ended{exit}{reason}"));
            }
            // The harness keeps the turn; nothing is retried or ended here.
            EventKind::Notice {
                kind,
                message,
                detail,
                ..
            } => match kind {
                // An unavailable capability stops nothing, so it is a stored notice like
                // the others and never the Chat's problem.
                NoticeKind::Retrying | NoticeKind::Warning | NoticeKind::CapabilityUnavailable => {
                    self.harness_notice(message);
                }
                NoticeKind::EffectiveSettings => {
                    let settings = detail.map_or(message, |detail| detail.payload().to_owned());
                    let _ = self.record_effective_settings(settings);
                }
            },
            EventKind::ReasoningUpdated {
                turn,
                item,
                running,
                started_at,
                ended_at,
                text,
                heading,
            } => {
                let record = ReasoningRecord {
                    running,
                    started_at,
                    ended_at,
                    text,
                    heading,
                };
                let state = if running {
                    ChatToolState::Running
                } else {
                    ChatToolState::Completed
                };
                let id = format!("{run}:reasoning:{}", item.0);
                self.turn_record(&turn, id, REASONING_RECORD_NAME, &record, state);
            }
            EventKind::PlanUpdated { turn, plan } => {
                let id = format!("{run}:plan:{}", turn.0);
                let record = PlanRecord::from(&plan);
                self.turn_record(
                    &turn,
                    id,
                    PLAN_RECORD_NAME,
                    &record,
                    ChatToolState::Completed,
                );
            }
            EventKind::FilesChanged { turn, files } => {
                let id = format!("{run}:files:{}", turn.0);
                let record = FilesRecord::from(files.as_slice());
                self.turn_record(
                    &turn,
                    id,
                    FILES_RECORD_NAME,
                    &record,
                    ChatToolState::Completed,
                );
            }
            EventKind::ContextUsage(usage) => {
                if let Some(runtime) = &mut self.runtime {
                    runtime.context = Some(ContextReport {
                        usage,
                        at: now_millis(),
                        compacted_at: runtime.compacted_at,
                    });
                }
            }
            EventKind::Compacted => {
                if let Some(runtime) = &mut self.runtime {
                    let at = Some(now_millis());
                    runtime.compacted_at = at;
                    if let Some(context) = &mut runtime.context {
                        context.compacted_at = at;
                    }
                }
            }
            EventKind::SettingsState(settings) => {
                if let Some(runtime) = &mut self.runtime {
                    runtime.settings = Some(settings);
                }
            }
            EventKind::CommandsListed(commands) => {
                if let Some(runtime) = &mut self.runtime {
                    runtime.commands = commands;
                }
            }
            EventKind::Unknown { summary, .. } => self.harness_notice(summary),
        }
    }

    /// A tool item's latest state: recorded at once when it is new or finished, and with
    /// the next checkpoint while it only reports progress.
    #[allow(clippy::too_many_arguments)]
    fn on_tool(
        &mut self,
        run: &str,
        turn_id: Option<String>,
        owner: ChatOwner,
        item: NativeItemId,
        title: String,
        status: ToolStatus,
        output: Option<String>,
        detail: Option<ProviderDetail>,
        mut observations: Vec<ChatObservation>,
    ) {
        let tool_id = format!("{run}:{}", item.0);
        let state = tool_state(status);
        let input = detail.map(|d| d.payload().to_owned()).unwrap_or_default();
        let first = self
            .runtime
            .as_mut()
            .is_some_and(|runtime| runtime.tools.insert(tool_id.clone()));
        // A shell Step's window opens when it is first seen, so a write made while it runs
        // can be credited to the agent that ran it. A Step reported before its command is
        // known opens it with the update that first has the command.
        let has_window = self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.shell_windows.contains(&tool_id));
        let window = if first || (state == ChatToolState::Running && !has_window) {
            self.shell_window(&title, &input, state)
        } else {
            None
        };
        if window.is_some()
            && let Some(runtime) = &mut self.runtime
        {
            runtime.shell_windows.insert(tool_id.clone());
        }
        let tool = ChatObservation::Tool {
            tool_id: tool_id.clone(),
            turn_id,
            owner,
            name: title,
            input,
            state,
            output,
        };
        self.pending_tools.retain(|(id, _)| *id != tool_id);
        if first || state != ChatToolState::Running {
            observations.push(tool);
            if let Some(writes) = window {
                observations.push(ChatObservation::ShellStep {
                    tool_id: tool_id.clone(),
                    writes,
                });
            }
            self.record(observations);
        } else {
            // Progress of a running tool is saved with the next checkpoint; its window,
            // when this update opens one, goes now (the Step itself was saved when first seen).
            if let Some(writes) = window {
                observations.push(ChatObservation::ShellStep {
                    tool_id: tool_id.clone(),
                    writes,
                });
            }
            self.record_if_any(observations);
            self.pending_tools.push((tool_id, tool));
            self.checkpoint_at
                .get_or_insert(Instant::now() + TEXT_CHECKPOINT_INTERVAL);
        }
    }

    /// What the plain `ticketd` calls of a Step could write, when it is a shell Step.
    fn shell_window(
        &self,
        title: &str,
        input: &str,
        state: ChatToolState,
    ) -> Option<Vec<ticketd_core::ChatPlannedWrite>> {
        let adapter = self.adapter.as_ref()?;
        crate::write_credit::shell_step_writes(adapter.harness().key.as_str(), title, input, state)
    }

    /// Records a turn's reasoning, plan or files as the tool record that keeps it,
    /// replacing what the harness reported before.
    fn turn_record<T: serde::Serialize>(
        &mut self,
        turn: &NativeTurnId,
        tool_id: String,
        name: &str,
        record: &T,
        state: ChatToolState,
    ) {
        let mut observations = Vec::new();
        let Some(turn_id) = self.turn(turn, &mut observations) else {
            return;
        };
        let Ok(input) = serde_json::to_string(record) else {
            return;
        };
        observations.push(ChatObservation::Tool {
            tool_id,
            turn_id: Some(turn_id),
            owner: ChatOwner::Main,
            name: name.to_owned(),
            input,
            state,
            output: None,
        });
        self.record(observations);
    }

    /// Records a sub-agent's reasoning or files as the tool record that keeps it, owned by
    /// it. Like its Steps, it belongs to the turn that is active, if one is, and opens none.
    fn sub_agent_record<T: serde::Serialize>(
        &mut self,
        sub_agent: NativeSubAgentId,
        tool_id: String,
        name: &str,
        record: &T,
        state: ChatToolState,
    ) {
        let Ok(input) = serde_json::to_string(record) else {
            return;
        };
        self.record(vec![ChatObservation::Tool {
            tool_id,
            turn_id: self.active.as_ref().map(|active| active.turn_id.clone()),
            owner: ChatOwner::SubAgent {
                native_id: sub_agent.0,
            },
            name: name.to_owned(),
            input,
            state,
            output: None,
        }]);
    }

    fn record_if_any(&mut self, observations: Vec<ChatObservation>) {
        if !observations.is_empty() {
            self.record(observations);
        }
    }

    fn on_interaction(
        &mut self,
        run: &str,
        generation: RuntimeGeneration,
        request: InteractionRequest,
        mut observations: Vec<ChatObservation>,
    ) {
        // A sub-agent's request belongs to the sub-agent, not to the turn that happens to
        // be running: it needs no turn, and no turn's end takes it away.
        let (turn_id, owner) = match request.owner {
            Some(owner) => (None, ChatOwner::SubAgent { native_id: owner.0 }),
            None => {
                let native_turn = request
                    .turn
                    .or_else(|| self.active.as_ref().map(|active| active.native.clone()));
                let Some(turn_id) =
                    native_turn.and_then(|turn| self.turn(&turn, &mut observations))
                else {
                    // It cannot be recorded, so it cannot be offered; it stays unanswered.
                    self.notice(
                        "The harness asked something outside a turn; it was not answered."
                            .to_owned(),
                    );
                    return;
                };
                (Some(turn_id), ChatOwner::Main)
            }
        };
        let interaction_id = format!("{run}:request:{}", request.request.0);
        let (kind, prompt, reason) = match &request.kind {
            InteractionKind::Approval {
                description,
                reason,
                ..
            }
            | InteractionKind::NativeApproval {
                description,
                reason,
                ..
            } => (
                ChatInteractionKind::Approval,
                description.clone(),
                reason.clone(),
            ),
            InteractionKind::Question { questions } => (
                ChatInteractionKind::Question,
                questions
                    .iter()
                    .map(|question| question.prompt.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                None,
            ),
        };
        observations.push(ChatObservation::InteractionRequested {
            interaction_id: interaction_id.clone(),
            turn_id: turn_id.clone(),
            owner: owner.clone(),
            kind,
            native_request_id: Some(request.request.0.clone()),
            prompt,
            reason,
            tool_id: request
                .item
                .as_ref()
                .map(|item| format!("{run}:{}", item.0)),
        });
        self.record(observations);
        self.interactions.insert(
            interaction_id,
            LiveRequest {
                generation,
                request: request.request,
                turn_id,
                owner,
                kind: request.kind,
                answering: None,
            },
        );
    }

    // ------------------------------------------------------------------
    // Timers and views
    // ------------------------------------------------------------------

    fn on_timer(&mut self) {
        let now = Instant::now();
        if self.retry_history_at.is_some_and(|at| at <= now) {
            self.retry_history_at = None;
        }
        if let Some(opening) = self.opening.take_if(|opening| opening.deadline <= now) {
            if opening.start_claimed.swap(true, Ordering::SeqCst) {
                // The adapter may still open a process. The opening worker owns its cleanup.
                self.lifecycle.hold_pending_open_cleanup(&self.chat_id);
            } else {
                opening.worker.abort();
            }
            let problem = Problem {
                kind: crate::ProblemKind::Other,
                message: "The harness did not finish starting in time.".to_owned(),
                detail: None,
                resets_at: None,
            };
            if let Some(reply) = opening.reply {
                let _ = reply.send(Err(HostError::Harness(problem.clone())));
            }
            self.pause(ChatProblem::OpenFailed {
                problem,
                native_resume: opening.origin == ChatSessionOrigin::NativeResume,
            });
        }
        if self.context_retry_at().is_some_and(|at| at <= now) {
            self.retry_link_context();
        }
        if self.show_text_at.is_some_and(|at| at <= now) {
            self.show_text();
        }
        if self.checkpoint_at.is_some_and(|at| at <= now) {
            self.record(Vec::new());
        }
        if self.stale_tasks_due().is_some_and(|at| at <= now) {
            self.settle_stale_tasks(now);
        }
        if self.wake_until.is_some_and(|at| at <= now) {
            // The main agent did not resume: the Chat is quiet.
            self.wake_until = None;
            self.unpublished = true;
        }
        if self.stop_deadline.is_some_and(|at| at <= now) {
            self.stop_deadline = None;
            if self.stop.is_some() {
                self.stop = Some(StopState::Unconfirmed);
            }
        }
        if self.unconfirmed_deadline.is_some_and(|at| at <= now) {
            self.unconfirmed_deadline = None;
            if let Some(attempt_id) = self.unconfirmed_start.take() {
                self.delivery_unconfirmed(attempt_id);
            }
        }
    }

    /// Sends views the streamed text they have not seen, coalesced since the last call.
    fn show_text(&mut self) {
        self.show_text_at = None;
        for index in 0..self.text.len() {
            let buffer = &self.text[index];
            if buffer.shown >= buffer.text.len() {
                continue;
            }
            if buffer.shown == 0 {
                self.publish_before_text(buffer.follows);
            }
            let buffer = &mut self.text[index];
            let update = ChatUpdate::Text {
                message_id: buffer.message_id.clone(),
                turn_id: buffer.turn_id.clone(),
                delta: buffer.text[buffer.shown..].to_owned(),
            };
            buffer.shown = buffer.text.len();
            for subscriber in &self.subscribers {
                subscriber.publisher.push(update.clone());
            }
        }
    }

    fn publish_before_text(&mut self, through: u64) {
        if self.subscribers.is_empty() || !self.preview.has_unpublished_through(through) {
            return;
        }
        // The authoritative catch-up may still be reading SQLite.
        self.publish_previews_through(through);
    }

    /// A notice from the harness. One it repeats word for word (the same unknown
    /// message every turn, a warning on every start) is kept once per session, so the
    /// conversation is not buried under it.
    fn harness_notice(&mut self, text: String) {
        let first = self
            .runtime
            .as_mut()
            .is_none_or(|runtime| runtime.said.insert(text.clone()));
        if first {
            self.record_notice(text, true);
        }
    }

    /// Keeps something worth telling the person that belongs to no other record. It is
    /// stored, so it is there for a view that attaches later.
    fn notice(&mut self, text: String) {
        self.record_notice(text, false);
    }

    fn record_notice(&mut self, text: String, from_harness: bool) {
        self.record(vec![ChatObservation::Notice {
            notice_id: Uuid::new_v4().to_string(),
            text,
            from_harness,
        }]);
    }

    /// Results are waiting to be told to the main agent and nothing blocks the wake. A
    /// paused queue does: they stay kept for the next input that can go, and are not work.
    fn wake_waiting(&self) -> bool {
        !self.unreported.is_empty() && !self.queue_paused
    }

    fn live(&mut self) -> ChatLive {
        let shared_failure = {
            let report = self.confirmations.borrow();
            report
                .admission_failure
                .clone()
                .or_else(|| report.failure.clone())
        };
        self.retired_cleanup = self.lifecycle.watch_retired_runtime_cleanup(&self.chat_id);
        let can_retry_stop = self.retired_cleanup.is_some();
        let sub_agent_starting = self.has_pending_sub_agent_start();
        let working = self.active.is_some()
            || !self.sub_agents.is_empty()
            || sub_agent_starting
            || self.wake_until.is_some()
            || self.wake_waiting()
            || self.wake_sent.is_some()
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some();
        ChatLive {
            activity: if !self.interactions.is_empty() {
                Activity::WaitingForYou
            } else if working {
                Activity::Working
            } else {
                Activity::Idle
            },
            running: self.runtime.is_some(),
            sub_agents: self.sub_agents.len(),
            background_tasks: self.background_tasks.len(),
            sub_agent_starting,
            sub_agent_direct_input: self.runtime.as_ref().map_or_else(HashSet::new, |runtime| {
                runtime.sub_agent_direct_input.clone()
            }),
            waking: self.wake_until.is_some() || self.wake_waiting() || self.wake_sent.is_some(),
            // Until the session's first turn starts, whatever the process is doing.
            opening: match (&self.opening, &self.runtime) {
                _ if !working => None,
                (Some(opening), _) => Some(opening.origin),
                (None, Some(runtime)) if runtime.turns.is_empty() => Some(runtime.origin),
                _ => None,
            },
            steering: self.active.as_ref().and_then(|_| self.steering()),
            steering_interrupts_tools: self.active.is_some()
                && self.runtime.as_ref().is_some_and(|runtime| {
                    runtime
                        .capabilities
                        .steering
                        .behavior()
                        .is_some_and(|steering| steering.interrupts_tools)
                }),
            steering_images_refused: self.active.is_some() && self.images_refused(true),
            delivery_unconfirmed: self.unconfirmed_start.is_some(),
            saving: self.saving(),
            sending: self
                .direct
                .iter()
                .map(|(input, _)| input.id.clone())
                .collect(),
            prepared_queue_edits: self.prepared_queue_edits.clone(),
            interactions: self
                .interactions
                .iter()
                .filter(|(_, live)| live.answering.is_none())
                .map(|(id, live)| LiveInteraction {
                    interaction_id: id.clone(),
                    kind: live.kind.clone(),
                })
                .collect(),
            stop: self.stop,
            can_retry_stop,
            // A failed drain blocks every Chat behind it, including one with
            // nothing of its own waiting to be saved.
            problem: match self.storage_failed.as_ref().or(shared_failure.as_ref()) {
                Some(detail) => Some(ChatProblem::StorageFailed {
                    detail: match &self.problem {
                        Some(ChatProblem::CleanupUnconfirmed { reason }) => format!(
                            "{detail} Stopping the harness was not confirmed. Tools it started may still be running. {reason}"
                        ),
                        _ => detail.clone(),
                    },
                }),
                // The Automation still reports the reason it lost its own run.
                // A replacement supervisor reports the pending cleanup instead.
                None if self.unattended.is_none() && can_retry_stop => {
                    Some(ChatProblem::CleanupUnconfirmed {
                        reason: HostError::PermissionRestartCleanupUnconfirmed.to_string(),
                    })
                }
                None => self.problem.clone(),
            },
            context: self.runtime.as_ref().and_then(|r| r.context.clone()),
            settings: match &self.runtime {
                Some(runtime) => runtime.settings.clone().map(|reported| {
                    Box::new(LiveSettings {
                        reported,
                        changes: runtime.setting_changes.clone(),
                    })
                }),
                None => self.settings_before_session().map(|reported| {
                    Box::new(LiveSettings {
                        reported,
                        changes: Vec::new(),
                    })
                }),
            },
            commands: self
                .runtime
                .as_ref()
                .map(|runtime| runtime.commands.clone())
                .unwrap_or_default(),
        }
    }

    /// Stop must be visible and reach the Harness even when a history read would wait.
    fn publish_takeover_stop(&mut self, state: StopState) {
        self.stop = Some(state);
        let live = self.live();
        self.board
            .report(&self.chat_id, self.number, Some(live.clone()));
        self.publish_live(live);
    }

    /// Publishes history and changes to live state since the last call.
    fn publish(&mut self) {
        // Reading the changes moves nothing live state is built from: built once.
        let live = self.live();
        self.board
            .report(&self.chat_id, self.number, Some(live.clone()));
        self.subscribers
            .retain(|subscriber| subscriber.publisher.open());
        let (committed, workspace_waiting, preview_available) = {
            let report = self.confirmations.borrow();
            (
                report.committed,
                report.waiting_for_workspace,
                report.waiting_for_workspace || report.failure.is_some(),
            )
        };
        if self.subscribers.is_empty() {
            if live.activity == Activity::Idle && !live.saving {
                self.attached_history = None;
            }
            if self.attached_history.is_none() {
                self.preview.retire_committed(
                    committed,
                    |id| self.interactions.contains_key(id),
                    None,
                );
                return;
            }
        }

        // A later batch can be blocked even when an earlier batch already committed.
        // Keep that prefix available to the preview feed until views can read it.
        if !workspace_waiting && self.accepted <= committed {
            self.read_history(committed);
        }
        self.publish_live(live);
        if !self.subscribers.is_empty() {
            let through = if preview_available {
                Some(self.accepted)
            } else {
                self.preview.should_flush(committed).then_some(committed)
            };
            if let Some(through) = through {
                self.publish_previews_through(through);
            }
        }
        let retire_through = if self.subscribers.is_empty() {
            committed
        } else {
            self.preview.published_through().min(committed)
        };
        if retire_through > self.preview.retired_through() {
            self.preview.retire_committed(
                retire_through,
                |id| self.interactions.contains_key(id),
                self.attached_history.as_mut(),
            );
        }
    }

    fn publish_previews_through(&mut self, through: u64) {
        for (position, items) in self.preview.for_feed(through) {
            if !items.is_empty() {
                for subscriber in &self.subscribers {
                    if position > subscriber.preview_through {
                        subscriber
                            .publisher
                            .push(ChatUpdate::Preview(items.clone()));
                    }
                }
            }
        }
    }

    fn read_history(&mut self, committed: u64) {
        if self.shutting_down
            || self.history_reader.is_some()
            || self.retry_history_at.is_some_and(|at| at > Instant::now())
        {
            return;
        }
        self.retry_history_at = None;
        if !std::mem::take(&mut self.unpublished) && committed <= self.preview.retired_through() {
            return;
        }
        let chat = self.chat_id.clone();
        let open = self.open_workspace.clone();
        let done = self.done.clone();
        let cursor = self.cursor;
        self.history_reader = Some(tokio::task::spawn_blocking(move || {
            let result = open().and_then(|workspace| workspace.chat_changes(&chat, cursor, 500));
            drop(open);
            let _ = done.send(Done::HistoryRead {
                cursor,
                committed,
                result,
            });
        }));
    }

    async fn finish_history_read(&mut self) -> bool {
        let Some(reader) = self.history_reader.take() else {
            return true;
        };
        // A blocking read already in flight retains the Workspace journal owner
        // through its opener. Keep the shutdown receipt behind that release.
        reader.abort();
        timeout(CLOSE_TIMEOUT, reader).await.is_ok()
    }

    fn on_history_read(
        &mut self,
        cursor: i64,
        committed: u64,
        result: Result<ticketd_core::ChatCatchUp, Error>,
    ) {
        self.history_reader = None;
        if self.cursor != cursor {
            // An attach with no prior subscribers already advanced the cursor.
            self.unpublished = true;
            return;
        }
        match result {
            Ok(ticketd_core::ChatCatchUp::Changes {
                mut changes,
                sequence,
                more,
            }) => {
                self.cursor = sequence;
                if let Some(history) = &mut self.attached_history {
                    history.committed(&changes, sequence);
                }
                // A persisted checkpoint can be shorter than the text already shown.
                for change in &mut changes {
                    if let ticketd_core::ChatRecord::Item(ChatItem::Message(message)) =
                        &mut change.record
                        && !message.complete
                        && let Some(buffer) = self
                            .text
                            .iter()
                            .find(|buffer| buffer.message_id == message.id)
                        && buffer.shown > message.text.len()
                    {
                        message.text = buffer.text[..buffer.shown].to_owned();
                    }
                }
                if !changes.is_empty() {
                    for subscriber in &self.subscribers {
                        let first = changes.partition_point(|change| {
                            change.sequence <= subscriber.changes_through
                        });
                        if first < changes.len() {
                            subscriber
                                .publisher
                                .push(ChatUpdate::Changes(changes[first..].to_vec()));
                        }
                    }
                }
                self.unpublished |= more;
                if !more {
                    self.preview.retire_committed(
                        committed,
                        |id| self.interactions.contains_key(id),
                        None,
                    );
                }
            }
            Ok(ticketd_core::ChatCatchUp::Resync) => {
                self.attached_history = None;
                for subscriber in self.subscribers.drain(..) {
                    subscriber.publisher.resync();
                }
            }
            Err(_) => {
                self.unpublished = true;
                self.retry_history_at = Some(Instant::now() + QUEUE_READ_RETRY);
            }
        }
    }

    fn publish_live(&mut self, live: ChatLive) {
        if self.last_live.as_ref() != Some(&live) {
            for subscriber in &self.subscribers {
                subscriber
                    .publisher
                    .push(ChatUpdate::Live(Box::new(live.clone())));
            }
            self.last_live = Some(live);
        }
    }
}

/// How to reopen a Chat's harness: its native session when it has one.
fn native_session(chat: &Chat) -> (SessionStart, ChatSessionOrigin, Option<String>) {
    match &chat.native_session_id {
        Some(session) => (
            SessionStart::Resume(NativeSessionId(session.clone())),
            ChatSessionOrigin::NativeResume,
            None,
        ),
        None => (SessionStart::New, ChatSessionOrigin::New, None),
    }
}

/// Store typed diagnostics without forwarding error text that can contain Chat data or paths.
fn storage_error_detail(error: &Error) -> Option<String> {
    match error {
        Error::WorkspaceUnavailable { source, .. }
        | Error::Migration { source, .. }
        | Error::Restore { source, .. }
        | Error::SafetyCopy { source } => storage_error_detail(source),
        Error::PreMigrationBackup { source, .. } => storage_error_detail(source),
        Error::Database(source) => source.sqlite_error().map(ToString::to_string),
        Error::Directory(source) | Error::RestoreLock { source } => Some(source.kind().to_string()),
        Error::NoDataDirectory
        | Error::LegacyEffortWorkspace
        | Error::NewerSchema(_)
        | Error::UnknownWorkspaceMigration(_) => Some(error.to_string()),
        _ => None,
    }
}

fn recovery_batch_bytes(batch: &ChatObservationBatch) -> Option<usize> {
    let bytes = serde_json::to_vec(batch).ok()?.len();
    (bytes <= MAX_PENDING_BYTES).then_some(bytes)
}

fn sub_agent_ending(outcome: SubAgentOutcome) -> (ChatSubAgentState, Option<ChatSubAgentStopper>) {
    match outcome {
        SubAgentOutcome::Completed => (ChatSubAgentState::Completed, None),
        SubAgentOutcome::Failed => (ChatSubAgentState::Failed, None),
        SubAgentOutcome::Stopped(by) => (
            ChatSubAgentState::Stopped,
            Some(match by {
                SubAgentStopper::Person => ChatSubAgentStopper::Person,
                SubAgentStopper::MainAgent => ChatSubAgentStopper::MainAgent,
            }),
        ),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test setup and assertions

    use super::*;
    use crate::persistence::{MemoryStore, PendingObservation, PendingStore};
    use crate::testing::{FakeAdapter, Written};
    use std::path::Path;
    use ticketd_core::{ChatLink, ChatLinkKind, NewChat, WorkspaceSession};

    mod background;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn workspace_readback_does_not_starve_the_framed_harness_event_stream() {
        use crate::json_rpc::{CallOutcome, Connection, Incoming, Options, Peer, Response};

        struct StreamingHarness;
        impl Peer for StreamingHarness {
            type Call = ();

            fn replied(&mut self, (): (), _: &crate::json_rpc::Reply, _: bool) -> Vec<EventKind> {
                Vec::new()
            }

            fn received(&mut self, frame: Incoming) -> (Vec<EventKind>, Option<Response>) {
                let events = if matches!(frame, Incoming::Notification { .. }) {
                    vec![EventKind::TextDelta {
                        turn: NativeTurnId::new("turn"),
                        item: NativeItemId::new("item"),
                        text: ".".to_owned(),
                    }]
                } else {
                    Vec::new()
                };
                (events, None)
            }

            fn disconnected(&mut self) {}
        }

        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::TurnStarted {
                turn: NativeTurnId::new("turn"),
                origin: None,
            },
        }));
        supervisor.wait_for_save().await.unwrap();
        let (_view, _subscription) = supervisor.attach(None, false).unwrap();
        supervisor.unpublished = true;

        let open = supervisor.open_workspace.clone();
        let (entered, waiting) = oneshot::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(Some((entered, gate)));
        supervisor.open_workspace = Arc::new(move || {
            if let Some((entered, gate)) = gate.lock().unwrap().take() {
                let _ = entered.send(());
                let _ = gate.recv_timeout(Duration::from_secs(8));
            }
            open()
        });

        let (mut harness, io) = crate::scripted::pipes();
        let (connection, events, _) = Connection::start(
            io,
            StreamingHarness,
            generation,
            Options {
                harness: &ticketd_core::harnesses::CODEX,
                include_version: false,
                reply_timeout: Duration::from_secs(3),
            },
        );
        supervisor.runtime.as_mut().unwrap().events = events;
        let (commands, receiver) = mpsc::channel(1);
        supervisor.commands = receiver;
        let actor = tokio::spawn(supervisor.run());

        let progress = "{\"method\":\"progress\"}\n";
        harness.send(progress).await;
        timeout(Duration::from_secs(2), waiting)
            .await
            .unwrap()
            .unwrap();
        let request = tokio::spawn(async move {
            connection
                .call("probe", |_| Ok((serde_json::Value::Null, ())))
                .await
        });
        let id = harness.written().await["id"].clone();
        harness
            .send(&progress.repeat(crate::EVENT_BUFFER + 2))
            .await;
        harness
            .send(&format!("{{\"id\":{id},\"result\":true}}\n"))
            .await;

        let reply = timeout(Duration::from_secs(2), request).await;
        let _ = release.send(());
        assert!(matches!(
            reply,
            Ok(Ok(CallOutcome::Reply(serde_json::Value::Bool(true))))
        ));
        drop(commands);
        harness.exit(0);
        actor.await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_releases_the_durable_journal_after_an_outstanding_history_read() {
        use crate::persistence::DurableStore;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&path).unwrap();
        let journal = DurableStore::open(&workspace, MAX_PENDING_BYTES, None).unwrap();
        drop(workspace);
        let (mut supervisor, _chat) =
            supervisor_with_store(path.clone(), FakeAdapter::codex(), Box::new(journal));
        let open = supervisor.open_workspace.clone();
        let (entered, started) = oneshot::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(Some((entered, gate)));
        supervisor.open_workspace = Arc::new(move || {
            if let Some((entered, gate)) = gate.lock().unwrap().take() {
                let _ = entered.send(());
                let _ = gate.recv_timeout(Duration::from_secs(3));
            }
            open()
        });
        supervisor.read_history(0);
        timeout(Duration::from_secs(2), started)
            .await
            .unwrap()
            .unwrap();

        let (commands, receiver) = mpsc::channel(1);
        supervisor.commands = receiver;
        let actor = tokio::spawn(supervisor.run());
        let (reply, mut stopped) = oneshot::channel();
        commands
            .send(Command::Shutdown(StopReason::Quit, reply))
            .await
            .unwrap();
        let completed_while_held = timeout(Duration::from_millis(150), &mut stopped).await;
        let _ = release.send(());
        assert!(
            completed_while_held.is_err(),
            "shutdown confirmed while the reader still owned the journal"
        );
        assert_eq!(
            timeout(Duration::from_secs(2), stopped)
                .await
                .unwrap()
                .unwrap(),
            None
        );
        actor.await.unwrap();

        let reopened = Workspace::open(&path).unwrap();
        assert!(DurableStore::open(&reopened, MAX_PENDING_BYTES, None).is_ok());
    }

    fn supervisor(path: PathBuf) -> (Supervisor, Chat) {
        supervisor_with(path, FakeAdapter::codex())
    }

    fn supervisor_with(path: PathBuf, fake: FakeAdapter) -> (Supervisor, Chat) {
        supervisor_with_store(path, fake, Box::new(MemoryStore::default()))
    }

    fn supervisor_with_store(
        path: PathBuf,
        fake: FakeAdapter,
        store: Box<dyn PendingStore>,
    ) -> (Supervisor, Chat) {
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: fake.harness().key.as_str().to_owned(),
                    execution_folder: path.parent().unwrap().to_str().unwrap().to_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let lifecycle = Arc::new(HostLifecycle::default());
        let reader = WorkspaceSession::for_file(&path)
            .unwrap()
            .workspace()
            .unwrap()
            .chat_receipt_reader();
        let persistence = Persistence::new(
            Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
            lifecycle.clone(),
            reader,
            store,
        );
        let (supervisor, _) = Supervisor::new(
            &chat,
            persistence,
            Some(Arc::new(fake)),
            None,
            Arc::new(Board::new()),
            None,
            lifecycle,
        );
        (supervisor, chat)
    }

    #[derive(Default)]
    struct AdmissionGate {
        blocked: Arc<AtomicBool>,
        store: MemoryStore,
        committed_batches: Arc<std::sync::Mutex<Vec<Arc<ChatObservationBatch>>>>,
    }

    impl PendingStore for AdmissionGate {
        fn accept(&mut self, generation: u64, batch: &ChatObservationBatch) -> Result<u64, Error> {
            self.check_writable()?;
            self.store.accept(generation, batch)
        }

        fn first(&self) -> Result<Option<PendingObservation>, Error> {
            self.store.first()
        }

        fn committed(&mut self, entry: &PendingObservation) -> Result<(), Error> {
            self.store.committed(entry)?;
            if let PendingObservation::Memory { batch, .. } = entry {
                self.committed_batches.lock().unwrap().push(batch.clone());
            }
            Ok(())
        }

        fn check_writable(&mut self) -> Result<(), Error> {
            if self.blocked.load(Ordering::SeqCst) {
                return Err(Error::ChatJournal("the test journal is unavailable".into()));
            }
            Ok(())
        }
    }

    fn observed_tool(id: &str, state: ChatToolState) -> ChatObservation {
        ChatObservation::Tool {
            tool_id: id.into(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: id.into(),
            input: String::new(),
            state,
            output: None,
        }
    }

    fn queue_preview(supervisor: &mut Supervisor, observations: Vec<ChatObservation>) {
        let batch = ChatObservationBatch::new(supervisor.chat_id.clone(), observations);
        let items = supervisor.preview.observe(&batch, supervisor.cursor);
        supervisor.accepted += 1;
        supervisor.preview.accepted(supervisor.accepted, items);
    }

    #[tokio::test]
    async fn a_first_streamed_fragment_stays_between_its_earlier_and_later_steps() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _) = supervisor(dir.path().join("workspace.sqlite3"));
        let (_, mut updates) = supervisor.attach(None, false).unwrap();
        queue_preview(
            &mut supervisor,
            vec![observed_tool("first", ChatToolState::Completed)],
        );
        let (_confirmation, receiver) = watch::channel(Confirmation {
            waiting_for_workspace: true,
            ..Confirmation::default()
        });
        supervisor.confirmations = receiver;
        supervisor.text.push(TextBuffer {
            message_id: "message".into(),
            turn_id: "turn".into(),
            text: "response".into(),
            follows: supervisor.accepted,
            shown: 0,
            saved: 0,
        });
        let batch =
            supervisor.observation_batch(vec![observed_tool("second", ChatToolState::Completed)]);
        queue_preview(&mut supervisor, batch);
        supervisor.publish();

        let mut shown = Vec::new();
        while shown.len() < 3 {
            match timeout(Duration::from_secs(1), updates.next())
                .await
                .unwrap()
                .unwrap()
            {
                ChatUpdate::Text { delta, .. } => shown.push(delta),
                ChatUpdate::Preview(items) => {
                    shown.extend(items.into_iter().filter_map(|item| match item {
                        ChatItem::Tool(tool) => Some(tool.id),
                        _ => None,
                    }));
                }
                _ => {}
            }
        }
        assert_eq!(shown, ["first", "response", "second"]);
    }

    #[tokio::test]
    async fn a_late_subscriber_skips_preview_and_change_records_already_in_its_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let (_, _earlier) = supervisor.attach(None, false).unwrap();
        supervisor
            .core(|core| {
                core.record_chat_observations(
                    &chat.id,
                    vec![observed_tool("committed", ChatToolState::Completed)],
                )
            })
            .unwrap();
        queue_preview(
            &mut supervisor,
            vec![observed_tool("step", ChatToolState::Running)],
        );
        queue_preview(
            &mut supervisor,
            vec![observed_tool("step", ChatToolState::Completed)],
        );
        let (late, mut updates) = supervisor.attach(None, false).unwrap();
        assert!(late.snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Tool(tool) if tool.id == "step" && tool.state == ChatToolState::Completed
        )));
        supervisor.publish_previews_through(2);
        supervisor
            .core(|core| {
                core.record_chat_observations(
                    &chat.id,
                    vec![observed_tool("step", ChatToolState::Completed)],
                )
            })
            .unwrap();
        let report = Confirmation {
            committed: 2,
            ..Confirmation::default()
        };
        let (_confirmation, receiver) = watch::channel(report.clone());
        supervisor.confirmations = receiver;
        supervisor.on_confirmation(report);
        supervisor.publish();
        if supervisor.history_reader.is_some() {
            let saved = supervisor.finished.recv().await.unwrap();
            supervisor.on_done(saved);
        }
        supervisor.subscribers[1].publisher.push(ChatUpdate::Resync);

        let mut changed = Vec::new();
        let mut previewed = 0;
        loop {
            match timeout(Duration::from_secs(1), updates.next())
                .await
                .unwrap()
                .unwrap()
            {
                ChatUpdate::Preview(items) => previewed += items.len(),
                ChatUpdate::Changes(changes) => {
                    changed.extend(
                        changes
                            .into_iter()
                            .filter_map(|change| match change.record {
                                ticketd_core::ChatRecord::Item(ChatItem::Tool(tool)) => {
                                    Some(tool.id)
                                }
                                _ => None,
                            }),
                    );
                }
                ChatUpdate::Resync => break,
                _ => {}
            }
        }
        assert_eq!(previewed, 0);
        assert_eq!(changed, ["step"]);
    }

    #[tokio::test]
    async fn the_latest_cached_view_keeps_a_streamed_response_older_than_its_window() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        supervisor
            .core(|core| {
                core.record_chat_observations(
                    &chat.id,
                    vec![observed_tool("recent-step", ChatToolState::Completed)],
                )
            })
            .unwrap();
        let (view, _updates) = supervisor.attach(None, false).unwrap();
        let mut snapshot = view.snapshot;
        snapshot.earlier = true;
        supervisor.attached_history = Some(AttachedHistory::new(snapshot));
        let text = "older prefix and new text";
        supervisor.text.push(TextBuffer {
            message_id: "old-response".into(),
            turn_id: "turn".into(),
            text: text.into(),
            follows: 0,
            shown: text.len(),
            saved: text.len(),
        });
        queue_preview(
            &mut supervisor,
            vec![ChatObservation::AssistantTextAppend {
                message_id: "old-response".into(),
                turn_id: "turn".into(),
                offset: "older prefix".len(),
                text: " and new text".into(),
            }],
        );
        let (_confirmation, receiver) = watch::channel(Confirmation {
            committed: 1,
            waiting_for_workspace: true,
            ..Confirmation::default()
        });
        supervisor.confirmations = receiver;
        let checkout_attempted = Arc::new(AtomicBool::new(false));
        let checkout = checkout_attempted.clone();
        supervisor.open_workspace = Arc::new(move || {
            checkout.store(true, Ordering::SeqCst);
            Err(Error::NoDataDirectory)
        });
        supervisor.unpublished = true;
        supervisor.pump().await;
        let (late, _) = supervisor.attach(None, false).unwrap();
        let start = late.snapshot.items.first().unwrap().position();
        let (resynced, _) = supervisor.attach(Some(start), false).unwrap();
        assert!(!checkout_attempted.load(Ordering::SeqCst));
        for snapshot in [late.snapshot, resynced.snapshot] {
            let mut messages = snapshot.items.into_iter().filter_map(|item| match item {
                ChatItem::Message(message) => Some(message.text),
                _ => None,
            });
            assert_eq!(messages.next().as_deref(), Some(text));
            assert_eq!(messages.next(), None);
        }
    }

    #[tokio::test]
    async fn a_committed_step_stays_ahead_of_a_later_preview_while_checkout_is_blocked() {
        async fn next_steps(updates: &mut Subscription) -> Vec<(String, bool)> {
            timeout(Duration::from_secs(1), async {
                let mut steps = Vec::new();
                while let Some(update) = updates.next().await {
                    let (items, committed) = match update {
                        ChatUpdate::Changes(changes) => (
                            changes
                                .into_iter()
                                .filter_map(|change| match change.record {
                                    ticketd_core::ChatRecord::Item(item) => Some(item),
                                    _ => None,
                                })
                                .collect(),
                            true,
                        ),
                        ChatUpdate::Preview(items) => (items, false),
                        _ => continue,
                    };
                    steps.extend(items.into_iter().filter_map(|item| match item {
                        ChatItem::Tool(tool) => Some((tool.id, committed)),
                        _ => None,
                    }));
                    if steps.len() >= 2 {
                        break;
                    }
                }
                steps
            })
            .await
            .unwrap()
        }

        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let turn_id = "turn-1";
        supervisor
            .core(|core| {
                core.record_chat_observations(
                    &chat.id,
                    vec![ChatObservation::TurnStarted {
                        turn_id: turn_id.into(),
                        native_turn_id: None,
                        origin: None,
                    }],
                )
            })
            .unwrap();
        let (_, mut updates) = supervisor.attach(None, false).unwrap();
        let tool = |id: &str| ChatObservation::Tool {
            tool_id: id.into(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: id.into(),
            input: String::new(),
            state: ChatToolState::Completed,
            output: None,
        };
        let append = |offset, text: &str| ChatObservation::AssistantTextAppend {
            message_id: "response".into(),
            turn_id: turn_id.into(),
            offset,
            text: text.into(),
        };
        let first = vec![append(0, "é"), tool("first")];
        let second = vec![append(2, "tail"), tool("second")];
        for (position, observations) in [(1, &first), (2, &second)] {
            let batch = ChatObservationBatch::new(chat.id.clone(), observations.clone());
            let items = supervisor.preview.observe(&batch, supervisor.cursor);
            supervisor.preview.accepted(position, items);
        }
        supervisor.accepted = 2;
        supervisor
            .core(|core| core.record_chat_observations(&chat.id, first))
            .unwrap();
        let report = Confirmation {
            committed: 1,
            waiting_for_workspace: true,
            ..Confirmation::default()
        };
        let (confirmation, receiver) = watch::channel(report.clone());
        supervisor.confirmations = receiver;
        let checkout_attempted = Arc::new(AtomicBool::new(false));
        let checkout = checkout_attempted.clone();
        let opener = std::mem::replace(
            &mut supervisor.open_workspace,
            Arc::new(move || {
                checkout.store(true, Ordering::SeqCst);
                Err(Error::Database(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    None,
                )))
            }),
        );
        supervisor.on_confirmation(report);
        supervisor.publish();
        assert!(!checkout_attempted.load(Ordering::SeqCst));
        assert_eq!(
            next_steps(&mut updates).await,
            [("first".into(), false), ("second".into(), false)]
        );

        assert_eq!(supervisor.preview.retired_through(), 1);
        let cursor = supervisor.cursor;
        let (late, _) = supervisor.attach(None, false).unwrap();
        assert!(!checkout_attempted.load(Ordering::SeqCst));
        assert_eq!(late.snapshot.sequence, cursor);
        assert!(late.snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Message(message) if message.id == "response" && message.text == "étail"
        )));
        let tools: Vec<_> = late
            .snapshot
            .items
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Tool(tool) => Some(tool.id),
                _ => None,
            })
            .collect();
        assert_eq!(tools, ["first", "second"]);

        supervisor.open_workspace = opener;
        supervisor
            .core(|core| core.record_chat_observations(&chat.id, second))
            .unwrap();
        let report = Confirmation {
            committed: 2,
            ..Confirmation::default()
        };
        confirmation.send_replace(report.clone());
        supervisor.on_confirmation(report);
        supervisor.publish();
        let saved = supervisor.finished.recv().await.unwrap();
        supervisor.on_done(saved);
        assert_eq!(
            next_steps(&mut updates).await,
            [("first".into(), true), ("second".into(), true)]
        );
    }

    #[tokio::test]
    async fn confirmed_turn_endings_reach_a_cached_reattach_during_a_later_save() {
        for contact_lost in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
            let turn_id = "runtime-1:turn-1";
            supervisor
                .core(|core| {
                    core.record_chat_observations(
                        &chat.id,
                        vec![ChatObservation::TurnStarted {
                            turn_id: turn_id.into(),
                            native_turn_id: Some("turn-1".into()),
                            origin: Some(ChatTurnOrigin {
                                by: ChatTurnStarter::Harness,
                                sub_agent: Some("agent-1".into()),
                            }),
                        }],
                    )
                })
                .unwrap();
            let (attached, _earlier) = supervisor.attach(None, false).unwrap();
            let active = attached.snapshot.chat.active_turn.unwrap();

            let mut batch = ChatObservationBatch::new(chat.id.clone(), Vec::new());
            batch.turn_end = Some(
                supervisor
                    .persistence
                    .receipt_reader
                    .capture(turn_id.into()),
            );
            if contact_lost {
                batch.runtime_loss = Some(ChatRuntimeLoss {
                    detail: "Connection lost".to_owned(),
                    ending: TurnEnding::ContactLost(None).key(),
                });
            } else {
                batch.observations.push(ChatObservation::TurnEnded {
                    turn_id: turn_id.into(),
                    state: ChatTurnState::Failed,
                    detail: Some("Usage limit reached".to_owned()),
                    problem: Some("usage-limit".to_owned()),
                    problem_resets_at: Some(123),
                    ending: Some("failed".to_owned()),
                });
            }
            let items = supervisor.preview.observe(&batch, supervisor.cursor);
            supervisor.accepted = 1;
            supervisor.preview.accepted(1, items);
            queue_preview(
                &mut supervisor,
                vec![observed_tool("later", ChatToolState::Completed)],
            );

            let (pending, _updates) = supervisor.attach(None, false).unwrap();
            assert_eq!(pending.snapshot.chat.active_turn, Some(active.clone()));
            let expected = supervisor
                .core(|core| {
                    core.apply_chat_observation_batch(&batch)?;
                    core.chat_latest_turn(&chat.id)
                })
                .unwrap()
                .unwrap();
            assert_eq!(expected.started_at, active.started_at);
            assert_eq!(expected.native_turn_id, active.native_turn_id);
            assert_eq!(expected.origin, active.origin);
            assert!(expected.ended_at.is_some());

            let report = Confirmation {
                committed: 1,
                waiting_for_workspace: true,
                ..Confirmation::default()
            };
            let (_confirmation, receiver) = watch::channel(report.clone());
            supervisor.confirmations = receiver;
            supervisor.on_confirmation(report);
            supervisor.open_workspace = Arc::new(|| Err(Error::NoDataDirectory));
            supervisor.publish();
            assert_eq!(supervisor.preview.retired_through(), 1);
            let (late, _) = supervisor.attach(None, false).unwrap();
            assert_eq!(late.snapshot.sequence, attached.snapshot.sequence);
            assert_eq!(late.snapshot.chat.active_turn, None);
            assert!(late.snapshot.items.contains(&ChatItem::Turn(expected)));
            assert!(late.snapshot.items.iter().any(|item| matches!(
                item, ChatItem::Tool(tool) if tool.id == "later"
            )));
        }
    }

    #[tokio::test]
    async fn confirmed_projections_move_into_the_cache_even_after_the_last_view_detaches() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let (_, updates) = supervisor.attach(None, false).unwrap();
        drop(updates);
        for (position, id) in [(1, "first"), (2, "second")] {
            let batch = ChatObservationBatch::new(
                chat.id.clone(),
                vec![ChatObservation::Tool {
                    tool_id: id.into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    name: id.into(),
                    input: String::new(),
                    state: ChatToolState::Completed,
                    output: None,
                }],
            );
            let items = supervisor.preview.observe(&batch, supervisor.cursor);
            supervisor.preview.accepted(position, items);
        }
        supervisor.accepted = 2;
        let (_confirmation, receiver) = watch::channel(Confirmation {
            committed: 1,
            ..Confirmation::default()
        });
        supervisor.confirmations = receiver;
        let cursor = supervisor.cursor;
        supervisor.publish();
        assert_eq!(supervisor.preview.retired_through(), 1);
        let mut snapshot = supervisor
            .attached_history
            .as_ref()
            .unwrap()
            .window(None)
            .unwrap();
        let tools = |snapshot: &ticketd_core::ChatSnapshot| {
            snapshot
                .items
                .iter()
                .filter_map(|item| match item {
                    ChatItem::Tool(tool) => Some(tool.id.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(snapshot.sequence, cursor);
        assert_eq!(tools(&snapshot), ["first"]);
        supervisor
            .preview
            .overlay(&mut snapshot, std::iter::empty());
        assert_eq!(tools(&snapshot), ["first", "second"]);
    }

    #[test]
    fn storage_recovery_clears_an_admission_failure_after_reads_return() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _) = supervisor(dir.path().join("workspace.sqlite3"));
        supervisor.unattended = Some(UnattendedChat::new(
            crate::Unattended {
                run_id: "run-1".to_owned(),
                model: None,
                tools: ticketd_core::AutomationAgentTools::default(),
                turn_limit: 1,
            },
            Arc::new(tokio::sync::Mutex::new(())),
            supervisor.workspace_generation,
        ));
        let opener = std::mem::replace(
            &mut supervisor.open_workspace,
            Arc::new(|| Err(Error::NoDataDirectory)),
        );
        // The ownership read failed, but the refusal itself was recorded successfully.
        supervisor.problem = Some(ChatProblem::StorageFailed {
            detail: Refusal::AutomationPromptOwnershipUnavailable
                .reason()
                .to_owned(),
        });
        assert!(matches!(
            supervisor.recover_storage(),
            Err(HostError::StorageFailed(_))
        ));
        assert!(matches!(
            supervisor.live().problem,
            Some(ChatProblem::StorageFailed { .. })
        ));
        assert!(supervisor.storage_failed.is_none());

        supervisor.open_workspace = opener;
        supervisor.recover_storage().unwrap();
        assert_eq!(supervisor.live().problem, None);
    }

    #[test]
    fn storage_failure_logs_the_sqlite_code_without_private_details() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let logs_dir = dir.path().join("logs");
        let logs = ticketd_diagnostics::DesktopLogs::open(
            &logs_dir,
            ticketd_diagnostics::Config::default(),
        );
        let error = Error::WorkspaceUnavailable {
            path: PathBuf::from("private-workspace-path"),
            source: Box::new(
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY_SNAPSHOT),
                    Some("private Chat data".into()),
                )
                .into(),
            ),
        };

        logs.with_default(|| {
            assert!(supervisor.write::<()>(|_| Err(error)).is_err());
        });

        let log_file = std::fs::read_dir(&logs_dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|extension| extension == "log"))
            .unwrap();
        let text = std::fs::read_to_string(log_file).unwrap();
        let event = text
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .find(|event| event["message"] == "chat storage failed")
            .unwrap();
        assert_eq!(event["chat_id"], chat.id);
        assert_eq!(event["error_kind"], "workspace_unavailable");
        assert_eq!(event["failure_code"], "workspace_locked");
        assert!(
            event["error"]
                .as_str()
                .is_some_and(|detail| detail.contains("Error code 517"))
        );
        assert!(!text.contains("private-workspace-path"));
        assert!(!text.contains("private Chat data"));
    }

    fn start_child(
        supervisor: &mut Supervisor,
        generation: RuntimeGeneration,
        native: &str,
        run: Option<&str>,
    ) {
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::SubAgentStarted(crate::SubAgentStart {
                sub_agent: NativeSubAgentId::new(native),
                run: run.map(str::to_owned),
                parent: None,
                tool: None,
                started_by_person: false,
                background: true,
                native: serde_json::json!({"description": "Slow check"}),
            }),
        }));
    }

    /// How the Chat's history ends the sub-agent's latest run: its state and who stopped it.
    fn latest_run(
        path: &Path,
        chat: &Chat,
        native: &str,
    ) -> (ChatSubAgentState, Option<ChatSubAgentStopper>) {
        let snapshot = Workspace::open(path)
            .unwrap()
            .chat_snapshot(&chat.id, 500)
            .unwrap();
        let record = snapshot
            .sub_agents
            .iter()
            .find(|record| record.native_id == native)
            .unwrap();
        let run = record.latest().unwrap();
        (run.state, run.stopped_by)
    }

    async fn open(supervisor: &mut Supervisor, chat: &Chat) -> RuntimeGeneration {
        supervisor.open(chat, SessionStart::New, ChatSessionOrigin::New, None, None);
        let opened = supervisor.finished_open.recv().await.unwrap();
        let generation = opened.generation;
        supervisor.on_opened(opened);
        generation
    }

    #[tokio::test]
    async fn stale_context_completion_cannot_release_pending_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor
            .send(None, "queued reply", SendMode::Auto, &[], None)
            .unwrap();
        let latest = Uuid::new_v4();
        let reading = Some(ContextRefresh::Reading {
            request: latest,
            retrying: false,
            scope: ContextRefreshScope::NextTurn,
        });
        supervisor.refreshing = reading;

        supervisor.on_done(Done::Context {
            generation,
            request: Uuid::new_v4(),
            silent_link_seq: Some(0),
            context: Ok(Some("old links".to_owned())),
        });
        supervisor.pump().await;
        assert!(supervisor.dispatching.is_none());
        assert_eq!(supervisor.refreshing, reading);

        supervisor.on_done(Done::Context {
            generation,
            request: latest,
            silent_link_seq: Some(0),
            context: Ok(Some("new links".to_owned())),
        });
        supervisor.pump().await;
        assert_eq!(
            supervisor.pending_link_context().map(Arc::as_ref),
            Some("new links")
        );
    }

    #[tokio::test]
    async fn silent_cli_unlink_forces_next_links_changed_refresh_even_when_links_match_delivered_context()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor(path.clone());
        let (t1, t2) = {
            let mut core = Workspace::open(&path).unwrap();
            let t1 = core.create_ticket("Ticket One").unwrap();
            let t2 = core.create_ticket("Ticket Two").unwrap();
            for ticket in [&t1, &t2] {
                core.set_chat_link(
                    &chat.id,
                    ChatLink {
                        kind: ChatLinkKind::Ticket,
                        id: ticket.id.clone(),
                    },
                    true,
                )
                .unwrap();
            }
            (t1, t2)
        };
        let generation = open(&mut supervisor, &chat).await;
        supervisor.context = Some(Arc::new(|_| Ok(Some("linked: T-1".to_owned()))));
        supervisor.runtime.as_mut().unwrap().link_context = Some("linked: T-1".into());
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().seen_silent_link_seq,
            Some(0)
        );

        // Agent unlinks T-1 via CLI without sending notify_changed; human later re-links T-1 and calls links_changed.
        {
            let mut cli = Workspace::open(&path).unwrap();
            cli.act_for_chat(&chat.id).unwrap();
            cli.cli_chat_unlink(
                &chat.id,
                None,
                ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
            )
            .unwrap();
        }
        let first_seq = Workspace::open(&path)
            .unwrap()
            .chat_silent_link_change_seq(&chat.id)
            .unwrap();
        assert!(first_seq > 0);

        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let first = supervisor.finished.recv().await.unwrap();
        assert!(
            matches!(first, Done::Context { generation: runtime, silent_link_seq: Some(seq), .. } if runtime == generation && seq == first_seq)
        );

        // Even if another CLI unlink arrives mid-read and Done::Context returns the same
        // "linked: T-1" string previously delivered, it must re-inject and keep the mid-read change pending.
        {
            let mut cli = Workspace::open(&path).unwrap();
            cli.act_for_chat(&chat.id).unwrap();
            cli.cli_chat_unlink(
                &chat.id,
                None,
                ticketd_core::ChatLinkTarget::Ticket(t2.reference.clone()),
            )
            .unwrap();
        }
        let second_seq = Workspace::open(&path)
            .unwrap()
            .chat_silent_link_change_seq(&chat.id)
            .unwrap();
        assert!(second_seq > first_seq);

        supervisor.on_done(first);
        assert_eq!(supervisor.session_context.as_deref(), Some("linked: T-1"));
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().seen_silent_link_seq,
            Some(first_seq)
        );

        // Next LinksChanged sees seen (first_seq) != refresh (second_seq), so even unchanged text re-injects
        // once and then catches up to second_seq.
        supervisor.session_context = None;
        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let next = supervisor.finished.recv().await.unwrap();
        supervisor.on_done(next);
        assert_eq!(supervisor.session_context.as_deref(), Some("linked: T-1"));
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().seen_silent_link_seq,
            Some(second_seq)
        );
    }

    #[tokio::test]
    async fn failed_refresh_after_silent_cli_unlink_keeps_change_pending_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor(path.clone());
        let t1 = {
            let mut core = Workspace::open(&path).unwrap();
            let t1 = core.create_ticket("Ticket One").unwrap();
            core.set_chat_link(
                &chat.id,
                ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: t1.id.clone(),
                },
                true,
            )
            .unwrap();
            t1
        };
        let generation = open(&mut supervisor, &chat).await;
        supervisor.context = Some(Arc::new(|_| Ok(None)));
        supervisor.runtime.as_mut().unwrap().link_context = Some("linked: T-1".into());

        {
            let mut cli = Workspace::open(&path).unwrap();
            cli.act_for_chat(&chat.id).unwrap();
            cli.cli_chat_unlink(
                &chat.id,
                None,
                ticketd_core::ChatLinkTarget::Ticket(t1.reference.clone()),
            )
            .unwrap();
        }
        let silent_seq = Workspace::open(&path)
            .unwrap()
            .chat_silent_link_change_seq(&chat.id)
            .unwrap();
        assert!(silent_seq > 0);

        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let first_req = match supervisor.refreshing {
            Some(ContextRefresh::Reading { request, .. }) => request,
            other => panic!("expected ContextRefresh::Reading, got {other:?}"),
        };
        supervisor.on_done(Done::Context {
            generation,
            request: first_req,
            silent_link_seq: Some(silent_seq),
            context: Err("transient storage error".to_owned()),
        });
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().seen_silent_link_seq,
            Some(0)
        );
        assert_eq!(supervisor.session_context, None);

        // Clear retry backoff for immediate retry and verify the pending silent change still triggers injection.
        supervisor.refreshing = None;
        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let retry_req = match supervisor.refreshing {
            Some(ContextRefresh::Reading { request, .. }) => request,
            other => panic!("expected ContextRefresh::Reading, got {other:?}"),
        };
        supervisor.on_done(Done::Context {
            generation,
            request: retry_req,
            silent_link_seq: Some(silent_seq),
            context: Ok(Some("linked: T-1".to_owned())),
        });
        assert_eq!(supervisor.session_context.as_deref(), Some("linked: T-1"));
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().seen_silent_link_seq,
            Some(silent_seq)
        );
    }

    #[tokio::test]
    async fn links_changed_without_silent_link_change_skips_unchanged_context_even_after_command_changed()
     {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor.context = Some(Arc::new(|_| Ok(None)));
        supervisor.runtime.as_mut().unwrap().link_context = Some("linked: T-1".into());

        // Unrelated Command::Changed (e.g., rename/mute/branch/sub-agent link) must not force re-injection.
        supervisor.on_command(Command::Changed).await;
        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let req = match supervisor.refreshing {
            Some(ContextRefresh::Reading { request, .. }) => request,
            other => panic!("expected ContextRefresh::Reading, got {other:?}"),
        };
        supervisor.on_done(Done::Context {
            generation,
            request: req,
            silent_link_seq: Some(0),
            context: Ok(Some("linked: T-1".to_owned())),
        });
        assert_eq!(supervisor.session_context, None);
    }

    #[tokio::test]
    async fn rejected_submission_keeps_newer_link_context_for_the_next_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor.session_context = Some("old links".into());
        supervisor
            .send(None, "reply", SendMode::Auto, &[], None)
            .unwrap();
        supervisor.pump().await;
        supervisor.dispatching.as_mut().unwrap().early_rejection =
            Some("harness rejected the request".to_owned());
        let latest = Uuid::new_v4();
        supervisor.refreshing = Some(ContextRefresh::Reading {
            request: latest,
            retrying: false,
            scope: ContextRefreshScope::NextTurn,
        });
        supervisor.on_done(Done::Context {
            generation,
            request: latest,
            silent_link_seq: Some(0),
            context: Ok(Some("new links".to_owned())),
        });
        supervisor.on_dispatched(DispatchOutcome::Written);

        supervisor.wait_for_save().await.unwrap();
        supervisor.resume_queue().await.unwrap();
        supervisor.pump().await;
        assert_eq!(
            supervisor.pending_link_context().map(Arc::as_ref),
            Some("new links")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn closing_while_initial_context_is_blocked_cancels_the_open() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let fake = FakeAdapter::codex();
        supervisor.adapter = Some(Arc::new(fake.clone()));
        let (entered, mut reading) = mpsc::unbounded_channel();
        let (released, mut finished) = mpsc::unbounded_channel();
        supervisor.context = Some(Arc::new(move |_| {
            let (resume, held) = std::sync::mpsc::channel();
            if entered.send(resume).is_ok() {
                let _ = held.recv();
            }
            let _ = released.send(());
            Ok(Some("initial context".to_owned()))
        }));
        let (reply, cancelled) = oneshot::channel();
        supervisor.open(
            &chat,
            SessionStart::New,
            ChatSessionOrigin::New,
            None,
            Some(reply),
        );
        let release = timeout(Duration::from_secs(10), reading.recv())
            .await
            .unwrap()
            .unwrap();
        let worker = supervisor.opening.as_ref().unwrap().worker.abort_handle();

        assert_eq!(
            timeout(
                CLOSE_TIMEOUT,
                supervisor.close_runtime(StopReason::TurnedOff, false)
            )
            .await
            .unwrap(),
            None
        );
        assert!(matches!(cancelled.await.unwrap(), Err(HostError::Quitting)));
        assert!(worker.is_finished());
        assert!(!supervisor.lifecycle.has_runtime_cleanup(&chat.id));
        release.send(()).unwrap();
        timeout(Duration::from_secs(10), finished.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(fake.opens().is_empty());
    }

    /// The main agent's sub-agent finishes, at rest, in a Chat the supervisor serves.
    async fn sub_agent_finishes_at_rest(
        supervisor: &mut Supervisor,
        generation: RuntimeGeneration,
    ) {
        for kind in [
            EventKind::SubAgentStarted(crate::SubAgentStart {
                sub_agent: NativeSubAgentId::new("child"),
                run: None,
                parent: None,
                tool: None,
                started_by_person: false,
                background: true,
                native: serde_json::json!({"description": "Slow check"}),
            }),
            EventKind::SubAgentEnded {
                sub_agent: NativeSubAgentId::new("child"),
                run: None,
                outcome: SubAgentOutcome::Completed,
                detail: None,
            },
        ] {
            supervisor.on_event(Some(RuntimeEvent { generation, kind }));
        }
        tokio::time::advance(WAKE_SETTLE).await;
        supervisor.on_timer();
        supervisor.wait_for_save().await.unwrap();
        supervisor.pump().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ticketd_wakes_the_main_agent_for_a_finished_sub_agent_but_never_in_an_automation() {
        let dir = tempfile::tempdir().unwrap();
        let (mut attended, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut attended, &chat).await;
        sub_agent_finishes_at_rest(&mut attended, generation).await;
        let wake = attended
            .dispatching
            .as_ref()
            .expect("the main agent is woken");
        assert_eq!(wake.attempt, "wake-1");

        let dir = tempfile::tempdir().unwrap();
        let (mut automation, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        automation.unattended = Some(UnattendedChat::new(
            crate::Unattended {
                run_id: "run-1".to_owned(),
                model: None,
                tools: ticketd_core::AutomationAgentTools {
                    read_files: true,
                    edit_files: false,
                    run_commands: true,
                    any_command: true,
                    allowed_commands: Vec::new(),
                    use_web: false,
                },
                turn_limit: 1,
            },
            Arc::new(tokio::sync::Mutex::new(())),
            automation.workspace_generation,
        ));
        let generation = open(&mut automation, &chat).await;
        sub_agent_finishes_at_rest(&mut automation, generation).await;
        assert!(automation.dispatching.is_none());
        assert!(automation.unreported.is_empty());
        assert!(automation.wake_sent.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_harness_that_resumes_the_main_agent_itself_is_not_woken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor(path);
        supervisor.adapter = Some(Arc::new(FakeAdapter::claude()));
        let generation = open(&mut supervisor, &chat).await;
        sub_agent_finishes_at_rest(&mut supervisor, generation).await;
        assert!(supervisor.dispatching.is_none());
        assert!(supervisor.unreported.is_empty());
        // Claude Code's own wake is waited for instead.
        assert!(supervisor.wake_until.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn timed_out_resends_share_a_bounded_context_and_evicted_evidence_still_settles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor(path.clone());
        let generation = open(&mut supervisor, &chat).await;
        let original_context: Arc<str> = "original links".into();
        supervisor.session_context = Some(original_context.clone());
        let input = supervisor
            .send(None, "first", SendMode::Auto, &[], None)
            .unwrap();
        supervisor.pump().await;
        let first_attempt = supervisor.dispatching.as_ref().unwrap().attempt.clone();

        for _ in 0..MAX_PENDING_CONTEXTS {
            supervisor.on_dispatched(DispatchOutcome::Written);
            tokio::time::advance(DELIVERY_CONFIRMATION_TIMEOUT).await;
            supervisor.on_timer();
            supervisor.wait_for_save().await.unwrap();
            supervisor.request_resend(input.id.clone()).await.unwrap();
            supervisor.pump().await;
            assert!(supervisor.dispatching.is_some());
        }
        assert_eq!(supervisor.pending_contexts.len(), MAX_PENDING_CONTEXTS);
        assert!(supervisor.pending_contexts.iter().all(|transfer| {
            transfer.attempt_id != first_attempt
                && transfer
                    .link_context
                    .as_ref()
                    .is_some_and(|text| Arc::ptr_eq(text, &original_context))
        }));

        supervisor.on_dispatched(DispatchOutcome::Written);
        tokio::time::advance(DELIVERY_CONFIRMATION_TIMEOUT).await;
        supervisor.on_timer();
        supervisor.wait_for_save().await.unwrap();
        supervisor.set_session_context("edited links".to_owned(), None);
        supervisor
            .send(None, "second", SendMode::Auto, &[], None)
            .unwrap();
        supervisor.pump().await;
        let first_turn = NativeTurnId::new("first");
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::SubmissionEvidence {
                submission: SubmissionId(first_attempt.clone()),
                evidence: DeliveryEvidence::Acknowledged {
                    turn: first_turn.clone(),
                },
            },
        }));

        supervisor.wait_for_save().await.unwrap();
        let workspace = Workspace::open(&path).unwrap();
        let items = workspace.chat_snapshot(&chat.id, 100).unwrap().items;
        let first = items
            .iter()
            .find_map(|item| match item {
                ticketd_core::ChatItem::Message(message) if message.id == input.id => message
                    .attempts
                    .iter()
                    .find(|attempt| attempt.id == first_attempt),
                _ => None,
            })
            .unwrap();
        assert_eq!(first.delivery, ticketd_core::ChatDelivery::Acknowledged);
        assert_eq!(
            workspace
                .chat_latest_tool_input(&chat.id, CONTEXT_RECORD_NAME)
                .unwrap(),
            None
        );
        assert_eq!(
            supervisor.pending_link_context().map(Arc::as_ref),
            Some("edited links")
        );

        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::TurnEnded {
                turn: first_turn,
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            },
        }));
        supervisor.on_dispatched(DispatchOutcome::Acknowledged {
            turn: NativeTurnId::new("second"),
        });
        supervisor.wait_for_save().await.unwrap();
        assert_eq!(
            workspace
                .chat_latest_tool_input(&chat.id, CONTEXT_RECORD_NAME)
                .unwrap()
                .as_deref(),
            Some("edited links"),
        );
        assert!(supervisor.pending_contexts.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn late_evidence_only_records_its_own_context_before_or_after_a_newer_confirmation() {
        for newer_first in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("workspace.sqlite3");
            let (mut supervisor, chat) = supervisor(path.clone());
            let generation = open(&mut supervisor, &chat).await;
            supervisor.session_context = Some("original links".into());
            let original = supervisor
                .send(None, "first", SendMode::Auto, &[], None)
                .unwrap();
            supervisor.pump().await;
            let first_attempt = supervisor.dispatching.as_ref().unwrap().attempt.clone();
            supervisor.on_dispatched(DispatchOutcome::Written);
            tokio::time::advance(DELIVERY_CONFIRMATION_TIMEOUT).await;
            supervisor.on_timer();
            assert!(supervisor.unconfirmed_start.is_none());

            supervisor.wait_for_save().await.unwrap();
            supervisor.session_context = Some("edited links".into());
            supervisor
                .send(None, "second", SendMode::Auto, &[], None)
                .unwrap();
            supervisor.pump().await;
            let later_attempt = supervisor.dispatching.as_ref().unwrap().attempt.clone();
            let first = NativeTurnId::new("first");
            let later = NativeTurnId::new("second");
            let ended = |turn| {
                Some(RuntimeEvent {
                    generation,
                    kind: EventKind::TurnEnded {
                        turn,
                        outcome: TurnOutcome::Completed,
                        submissions: Vec::new(),
                    },
                })
            };
            let latest = || {
                Workspace::open(&path)
                    .unwrap()
                    .chat_latest_tool_input(&chat.id, CONTEXT_RECORD_NAME)
                    .unwrap()
                    .unwrap()
            };
            if newer_first {
                // The turn's named processing evidence can arrive before submit replies.
                supervisor.on_event(Some(RuntimeEvent {
                    generation,
                    kind: EventKind::TurnEnded {
                        turn: later.clone(),
                        outcome: TurnOutcome::Completed,
                        submissions: vec![SubmissionId(later_attempt.clone())],
                    },
                }));
                supervisor.wait_for_save().await.unwrap();
                assert_eq!(latest(), "edited links");
            }
            supervisor.on_event(Some(RuntimeEvent {
                generation,
                kind: EventKind::SubmissionEvidence {
                    submission: SubmissionId(first_attempt),
                    evidence: DeliveryEvidence::Acknowledged {
                        turn: first.clone(),
                    },
                },
            }));
            supervisor.on_event(ended(first));
            supervisor.wait_for_save().await.unwrap();
            if newer_first {
                assert_eq!(latest(), "edited links");
            } else {
                assert_eq!(latest(), "original links");
                assert_eq!(
                    supervisor.pending_contexts.back().unwrap().attempt_id,
                    later_attempt
                );
                supervisor.on_dispatched(DispatchOutcome::Acknowledged { turn: later });
                supervisor.wait_for_save().await.unwrap();
                assert_eq!(latest(), "edited links");
            }
            let items = Workspace::open(&path)
                .unwrap()
                .chat_snapshot(&chat.id, 100)
                .unwrap()
                .items;
            let attempt = items
                .iter()
                .find_map(|item| match item {
                    ticketd_core::ChatItem::Message(message) if message.id == original.id => {
                        message.attempts.first()
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(attempt.delivery, ticketd_core::ChatDelivery::Acknowledged);
            let tools = items
                .iter()
                .filter(|item| {
                    matches!(item,
                        ticketd_core::ChatItem::Tool(tool) if tool.name == CONTEXT_RECORD_NAME
                    )
                })
                .count();
            assert_eq!(tools, if newer_first { 1 } else { 2 });
        }
    }

    #[tokio::test]
    async fn replacement_open_refuses_a_retired_late_runtime_after_its_hold_releases() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        open(&mut supervisor, &chat).await;
        let runtime = supervisor.runtime.take().unwrap();
        let lifecycle = supervisor.lifecycle.clone();
        lifecycle.hold_pending_open_cleanup(&chat.id);
        lifecycle.retire_runtime(&chat.id, runtime.handle, true, None);
        lifecycle.release_pending_open_cleanup(&chat.id);

        let (send, mut reply) = oneshot::channel();
        supervisor.open(
            &chat,
            SessionStart::New,
            ChatSessionOrigin::New,
            None,
            Some(send),
        );
        assert!(matches!(
            reply.try_recv(),
            Ok(Err(HostError::PermissionRestartCleanupUnconfirmed))
        ));
        assert!(supervisor.opening.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_wake_deadline_that_falls_due_after_the_pump_still_gets_its_timer() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _chat) = supervisor(dir.path().join("workspace.sqlite3"));
        supervisor.wake_after = Some(Instant::now() + WAKE_SETTLE);
        supervisor.pump().await;
        // The deadline passes between the pump's look and the next wait.
        tokio::time::advance(WAKE_SETTLE).await;
        assert_eq!(supervisor.next_timer(), supervisor.wake_after);
        // Once looked at again and still blocked, it does not keep waking the loop.
        supervisor.pump().await;
        assert_ne!(supervisor.next_timer(), supervisor.wake_after);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_closes_the_process_when_child_interrupts_do_not_finish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        let interrupt = fake.hold_next_child_interrupts();
        let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        start_child(&mut supervisor, generation, "child", None);

        timeout(
            CLOSE_TIMEOUT + Duration::from_secs(1),
            supervisor.stop_sub_agents_or_pending_start(),
        )
        .await
        .expect("child interrupts cannot hold Stop open")
        .unwrap();
        supervisor.wait_for_save().await.unwrap();

        assert!(interrupt.send(()).is_err());
        assert_eq!(
            latest_run(&path, &chat, "child"),
            (
                ChatSubAgentState::Stopped,
                Some(ChatSubAgentStopper::Person)
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stop_at_rest_records_the_sub_agents_stopped_only_once_the_exit_is_confirmed() {
        for confirmed in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("workspace.sqlite3");
            let fake = FakeAdapter::codex();
            if !confirmed {
                fake.set_close_outcome(CloseOutcome::Unconfirmed {
                    reason: "the process did not exit".to_owned(),
                });
            }
            let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
            let generation = open(&mut supervisor, &chat).await;
            start_child(&mut supervisor, generation, "child", None);

            let result = supervisor.stop_sub_agents_or_pending_start().await;
            supervisor.wait_for_save().await.unwrap();

            if confirmed {
                assert!(result.is_ok());
                assert_eq!(
                    latest_run(&path, &chat, "child"),
                    (
                        ChatSubAgentState::Stopped,
                        Some(ChatSubAgentStopper::Person)
                    )
                );
            } else {
                // Stop cannot say it worked, and nothing claims the child stopped.
                assert!(matches!(result, Err(HostError::SubAgentNotStopped(_))));
                assert_eq!(
                    latest_run(&path, &chat, "child"),
                    (ChatSubAgentState::Lost, None)
                );
            }
            // Either way the queue is not paused by a Stop at rest.
            assert!(
                !supervisor
                    .core(|core| core.chat(&chat.id))
                    .unwrap()
                    .queue_paused
            );
            if confirmed {
                assert!(!supervisor.lifecycle.has_runtime_cleanup(&chat.id));
                continue;
            }
            let live = supervisor.live();
            assert_eq!(live.activity, Activity::Idle);
            assert!(live.can_retry_stop);
            assert!(matches!(
                live.problem,
                Some(ChatProblem::CleanupUnconfirmed { .. })
            ));

            let (send, mut reply) = oneshot::channel();
            supervisor.open(
                &chat,
                SessionStart::New,
                ChatSessionOrigin::New,
                None,
                Some(send),
            );
            assert!(matches!(
                reply.try_recv(),
                Ok(Err(HostError::PermissionRestartCleanupUnconfirmed))
            ));

            let (send, reply) = oneshot::channel();
            supervisor.on_command(Command::Stop(send)).await;
            assert!(matches!(
                reply.await.unwrap(),
                Err(HostError::PermissionRestartCleanupUnconfirmed)
            ));
            fake.set_close_outcome(CloseOutcome::Confirmed { exit_code: None });
            let (send, reply) = oneshot::channel();
            supervisor.on_command(Command::Stop(send)).await;
            assert!(reply.await.unwrap().is_ok());
            let live = supervisor.live();
            assert!(!live.can_retry_stop);
            assert_eq!(live.problem, None);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_stop_pause_saves_the_preceding_output_before_the_harness_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        let turn = NativeTurnId::new("turn-1");
        let tool = NativeItemId::new("tool");
        let tool_update = |output| RuntimeEvent {
            generation,
            kind: EventKind::ToolUpdated {
                turn: turn.clone(),
                item: tool.clone(),
                title: "Run checks".to_owned(),
                status: ToolStatus::Running,
                output,
                detail: None,
            },
        };
        supervisor.on_event(Some(tool_update(None)));
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::TextDelta {
                turn: turn.clone(),
                item: NativeItemId::new("answer"),
                text: "Before Stop".to_owned(),
            },
        }));
        supervisor.on_event(Some(tool_update(Some("Checks underway".to_owned()))));

        supervisor.request_stop().unwrap();
        supervisor.wait_for_save().await.unwrap();

        let snapshot = supervisor
            .core(|core| core.chat_snapshot(&chat.id, 500))
            .unwrap();
        assert!(snapshot.chat.queue_paused);
        assert!(snapshot.chat.active_turn.is_some());
        assert!(snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Message(message) if message.text == "Before Stop" && !message.complete
        )));
        assert!(snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Tool(tool) if tool.output.as_deref() == Some("Checks underway")
        )));
    }

    #[tokio::test(start_paused = true)]
    async fn storage_retry_saves_the_rejected_stop_checkpoint_and_keeps_the_queue_paused() {
        let dir = tempfile::tempdir().unwrap();
        let fake = FakeAdapter::codex();
        let store = AdmissionGate::default();
        let blocked = store.blocked.clone();
        let (mut supervisor, chat) = supervisor_with_store(
            dir.path().join("workspace.sqlite3"),
            fake.clone(),
            Box::new(store),
        );
        let generation = open(&mut supervisor, &chat).await;
        supervisor
            .send(None, "keep queued", SendMode::Queue, &[], None)
            .unwrap();
        let turn = NativeTurnId::new("turn-1");
        assert!(
            fake.emit(EventKind::TurnStarted {
                turn: turn.clone(),
                origin: None
            })
            .await
        );
        let started = next_event(&mut supervisor.runtime).await;
        supervisor.on_event(started);
        let tool_update = |output| RuntimeEvent {
            generation,
            kind: EventKind::ToolUpdated {
                turn: turn.clone(),
                item: NativeItemId::new("tool"),
                title: "Run checks".into(),
                status: ToolStatus::Running,
                output,
                detail: None,
            },
        };
        let text_delta = |text: &str| RuntimeEvent {
            generation,
            kind: EventKind::TextDelta {
                turn: turn.clone(),
                item: NativeItemId::new("response"),
                text: text.into(),
            },
        };
        supervisor.on_event(Some(tool_update(None)));
        supervisor.on_event(Some(text_delta("Already saved ")));
        supervisor.record(Vec::new());
        supervisor.wait_for_save().await.unwrap();

        supervisor.on_event(Some(text_delta("before Stop")));
        supervisor.on_event(Some(tool_update(Some("Checks underway".into()))));
        blocked.store(true, Ordering::SeqCst);
        assert!(matches!(
            supervisor.request_stop(),
            Err(HostError::StorageFailed(_))
        ));
        let interrupted = supervisor.finished.recv().await.unwrap();
        supervisor.on_done(interrupted);
        assert!(fake.written().iter().any(|written| matches!(
            written, Written::Interrupt(request)
                if request.generation == generation && request.expected_turn == turn
        )));

        fake.script_interrupt(InterruptOutcome::Unconfirmed);
        supervisor.stop_if_storage_failed().await;
        assert!(supervisor.runtime.is_none());
        assert!(matches!(
            supervisor.recover_pending_storage().await,
            Err(HostError::StorageFailed(_))
        ));
        blocked.store(false, Ordering::SeqCst);
        supervisor.recover_pending_storage().await.unwrap();
        supervisor.recover_pending_storage().await.unwrap();

        let snapshot = supervisor
            .core(|core| core.chat_snapshot(&chat.id, 500))
            .unwrap();
        assert!(snapshot.chat.queue_paused);
        assert!(snapshot.chat.active_turn.is_none());
        assert!(snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Message(message)
                if message.text == "Already saved before Stop" && !message.complete
        )));
        assert!(snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Tool(tool) if tool.output.as_deref() == Some("Checks underway")
        )));
        let queue = supervisor.core(|core| core.chat_queue(&chat.id)).unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].text, "keep queued");
        assert!(
            !fake
                .written()
                .iter()
                .any(|written| matches!(written, Written::Submit(_)))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn storage_retry_saves_an_observed_ending_after_an_intact_stop_checkpoint() {
        for lost_observation in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let fake = FakeAdapter::codex();
            let store = AdmissionGate::default();
            let blocked = store.blocked.clone();
            let committed = store.committed_batches.clone();
            let (mut supervisor, chat) = supervisor_with_store(
                dir.path().join("workspace.sqlite3"),
                fake.clone(),
                Box::new(store),
            );
            open(&mut supervisor, &chat).await;
            let turn = NativeTurnId::new("turn-1");
            let response = NativeItemId::new("response");
            assert!(
                fake.emit(EventKind::TurnStarted {
                    turn: turn.clone(),
                    origin: None,
                })
                .await
            );
            let event = next_event(&mut supervisor.runtime).await;
            supervisor.on_event(event);
            supervisor.wait_for_save().await.unwrap();
            committed.lock().unwrap().clear();

            assert!(
                fake.emit(EventKind::TextDelta {
                    turn: turn.clone(),
                    item: response.clone(),
                    text: "before Stop".to_owned(),
                })
                .await
            );
            let event = next_event(&mut supervisor.runtime).await;
            supervisor.on_event(event);
            blocked.store(true, Ordering::SeqCst);
            let (reply, result) = oneshot::channel();
            supervisor.on_command(Command::Stop(reply)).await;
            assert!(matches!(
                result.await.unwrap(),
                Err(HostError::StorageFailed(_))
            ));
            let interrupted = supervisor.finished.recv().await.unwrap();
            supervisor.on_done(interrupted);

            tokio::join!(supervisor.stop_if_storage_failed(), async {
                if lost_observation {
                    assert!(
                        fake.emit(EventKind::MessageCompleted {
                            turn: turn.clone(),
                            item: NativeItemId::new("other-response"),
                            text: "a rejected final response before the ending".to_owned(),
                        })
                        .await
                    );
                }
                assert!(
                    fake.emit(EventKind::TurnEnded {
                        turn,
                        outcome: TurnOutcome::Failed(Problem {
                            kind: crate::ProblemKind::Other,
                            message: "the Harness reported a failure".to_owned(),
                            detail: None,
                            resets_at: None,
                        }),
                        submissions: Vec::new(),
                    })
                    .await
                );
            });
            assert!(supervisor.runtime.is_none());
            assert!(committed.lock().unwrap().is_empty());

            blocked.store(false, Ordering::SeqCst);
            for _ in 0..2 {
                let (reply, result) = oneshot::channel();
                supervisor.on_command(Command::RecoverStorage(reply)).await;
                result.await.unwrap().unwrap();
            }
            let snapshot = supervisor
                .core(|core| core.chat_snapshot(&chat.id, 10))
                .unwrap();
            let saved_turn = supervisor
                .core(|core| core.chat_latest_turn(&chat.id))
                .unwrap()
                .unwrap();
            let batches = committed.lock().unwrap();
            assert_eq!(batches.len(), if lost_observation { 2 } else { 3 });
            let checkpoint = &batches[0];
            assert!(checkpoint.pause_queue);
            assert!(matches!(
                checkpoint.observations.as_slice(),
                [ChatObservation::AssistantTextAppend { text, .. }] if text == "before Stop"
            ));
            assert!(checkpoint.turn_end.is_none());
            let cleanup = batches.last().unwrap();
            assert!(cleanup.runtime_loss.is_some());
            assert!(cleanup.turn_end.is_none());
            if lost_observation {
                assert_eq!(saved_turn.state, ChatTurnState::Unknown);
            } else {
                let ending = &batches[1];
                assert_eq!(ending.turn_end.as_ref().unwrap().turn_id(), saved_turn.id);
                assert!(matches!(
                    ending.observations.as_slice(),
                    [
                        ChatObservation::AssistantText { complete: true, .. },
                        ChatObservation::TurnEnded {
                            state: ChatTurnState::Failed,
                            ..
                        },
                        ChatObservation::CaptureAgentChanges { .. }
                    ]
                ));
                assert_eq!(saved_turn.state, ChatTurnState::Failed);
            }
            assert!(snapshot.chat.queue_paused);
            assert!(snapshot.chat.active_turn.is_none());
            assert!(snapshot.items.iter().any(|item| matches!(
                item, ChatItem::Message(message)
                    if message.text == "before Stop" && message.complete != lost_observation
            )));
            assert!(!supervisor.saving());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn resume_waits_for_storage_retry_when_cleanup_observes_a_rejected_turn_ending() {
        let dir = tempfile::tempdir().unwrap();
        let fake = FakeAdapter::codex();
        let store = AdmissionGate::default();
        let blocked = store.blocked.clone();
        let (mut supervisor, chat) = supervisor_with_store(
            dir.path().join("workspace.sqlite3"),
            fake.clone(),
            Box::new(store),
        );
        open(&mut supervisor, &chat).await;
        let turn = NativeTurnId::new("turn-1");
        assert!(
            fake.emit(EventKind::TurnStarted {
                turn: turn.clone(),
                origin: None
            })
            .await
        );
        let started = next_event(&mut supervisor.runtime).await;
        supervisor.on_event(started);
        supervisor.wait_for_save().await.unwrap();

        blocked.store(true, Ordering::SeqCst);
        let (reply, result) = oneshot::channel();
        let ((), emitted) = tokio::join!(supervisor.resume(ResumeMode::Native, reply), async {
            assert!(
                fake.written()
                    .iter()
                    .any(|written| matches!(written, Written::Interrupt(_)))
            );
            fake.emit(EventKind::TurnEnded {
                turn,
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
        });
        assert!(emitted);
        assert!(
            supervisor.opening.is_none(),
            "replacement opened before the previous ending saved"
        );
        assert!(matches!(
            result.await.unwrap(),
            Err(HostError::StorageFailed(_))
        ));
        assert_eq!(fake.opens().len(), 1);
        let last_turn = |supervisor: &Supervisor| {
            supervisor
                .core(|core| core.chat_latest_turn(&chat.id))
                .unwrap()
                .unwrap()
        };
        assert_eq!(last_turn(&supervisor).state, ChatTurnState::Active);

        blocked.store(false, Ordering::SeqCst);
        supervisor.recover_pending_storage().await.unwrap();
        assert_eq!(last_turn(&supervisor).state, ChatTurnState::Completed);
        let (reply, result) = oneshot::channel();
        supervisor.resume(ResumeMode::Native, reply).await;
        let opened = supervisor.finished_open.recv().await.unwrap();
        supervisor.on_opened(opened);
        result.await.unwrap().unwrap();
        assert_eq!(fake.opens().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn takeover_stop_attributes_background_sub_agents_to_ticketd_after_close() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        let turn = NativeTurnId::new("turn-1");
        let started = EventKind::TurnStarted {
            turn: turn.clone(),
            origin: None,
        };
        assert!(fake.emit(started).await);
        let started = next_event(&mut supervisor.runtime).await;
        supervisor.on_event(started);
        start_child(&mut supervisor, generation, "child", None);

        // Deliver the main Turn's ending once the takeover interrupt is acknowledged.
        let (unconfirmed, emitted) =
            tokio::join!(supervisor.stop_runtime(StopReason::TakenOver), async {
                assert!(
                    fake.written()
                        .iter()
                        .any(|command| matches!(command, crate::testing::Written::Interrupt(_)))
                );
                fake.emit(EventKind::TurnEnded {
                    turn,
                    outcome: TurnOutcome::Interrupted,
                    submissions: Vec::new(),
                })
                .await
            },);
        assert!(emitted);
        assert!(unconfirmed.is_none());
        supervisor.wait_for_save().await.unwrap();

        let snapshot = supervisor
            .core(|core| core.chat_snapshot(&chat.id, 500))
            .unwrap();
        assert!(snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Turn(turn) if turn.state == ChatTurnState::Interrupted
        )));
        let run = snapshot.sub_agents[0].latest().unwrap();
        assert_eq!(run.state, ChatSubAgentState::Stopped);
        assert_eq!(run.stopped_by, Some(ChatSubAgentStopper::Ticketd));
        assert_eq!(
            run.stop_reason.as_deref(),
            Some(StopReason::TakenOver.marker())
        );
        assert!(!snapshot.chat.queue_paused);
    }

    #[tokio::test(start_paused = true)]
    async fn turning_chat_off_does_not_record_ticketd_stopping_what_it_could_not_confirm() {
        for confirmed in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("workspace.sqlite3");
            let fake = FakeAdapter::codex();
            if !confirmed {
                fake.set_close_outcome(CloseOutcome::Unconfirmed {
                    reason: "the process did not exit".to_owned(),
                });
            }
            let (mut supervisor, chat) = supervisor_with(path.clone(), fake);
            let generation = open(&mut supervisor, &chat).await;
            start_child(&mut supervisor, generation, "child", None);

            let unconfirmed = supervisor.stop_runtime(StopReason::TurnedOff).await;
            supervisor.wait_for_save().await.unwrap();

            assert_eq!(unconfirmed.is_none(), confirmed);
            assert_eq!(
                latest_run(&path, &chat, "child"),
                if confirmed {
                    (
                        ChatSubAgentState::Stopped,
                        Some(ChatSubAgentStopper::Ticketd),
                    )
                } else {
                    (ChatSubAgentState::Lost, None)
                }
            );
        }
    }

    #[tokio::test]
    async fn a_rejected_input_gives_back_its_results_beside_newer_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let finished = |native: &str, failed| Finished {
            native: native.to_owned(),
            failed,
        };
        supervisor.unreported = vec![finished("b", false), finished("a", true)];
        let dispatch = Dispatch {
            attempt: "attempt".to_owned(),
            generation: RuntimeGeneration(1),
            starts_turn: false,
            early_rejection: None,
            preamble: None,
            finished: vec![finished("a", false), finished("c", false)],
        };

        supervisor.not_accepted(dispatch, false, "rejected".to_owned());

        // Not told after all: all three wait, and `a` is the newer, failed result.
        let mut kept = supervisor.unreported.clone();
        kept.sort_by(|one, other| one.native.cmp(&other.native));
        assert_eq!(
            kept,
            [
                finished("a", true),
                finished("b", false),
                finished("c", false)
            ]
        );
        assert!(supervisor.wake_after.is_some());
    }

    #[tokio::test]
    async fn an_earlier_runs_late_end_does_not_expire_a_resumed_runs_approval() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        start_child(&mut supervisor, generation, "child", Some("r1"));
        start_child(&mut supervisor, generation, "child", Some("r2"));
        supervisor.interactions.insert(
            "ask".to_owned(),
            LiveRequest {
                generation,
                request: NativeRequestId::new("ask"),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "child".to_owned(),
                },
                kind: InteractionKind::Approval {
                    description: "cargo test".to_owned(),
                    reason: None,
                    decisions: vec![ApprovalDecision::Allow],
                },
                answering: None,
            },
        );
        let ended = |run: &str| {
            Some(RuntimeEvent {
                generation,
                kind: EventKind::SubAgentEnded {
                    sub_agent: NativeSubAgentId::new("child"),
                    run: Some(run.to_owned()),
                    outcome: SubAgentOutcome::Completed,
                    detail: None,
                },
            })
        };

        supervisor.on_event(ended("r1"));
        assert!(supervisor.interactions.contains_key("ask"));
        supervisor.on_event(ended("r2"));
        assert!(supervisor.interactions.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_wake_the_paused_queue_blocks_is_not_work_in_progress() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor
            .write(|core| core.set_chat_queue_paused(&chat.id, true))
            .unwrap();

        sub_agent_finishes_at_rest(&mut supervisor, generation).await;

        // The result is kept for the next input that can go, and the Chat is quiet.
        assert!(!supervisor.unreported.is_empty());
        assert!(supervisor.dispatching.is_none());
        let live = supervisor.live();
        assert_eq!(live.activity, Activity::Idle);
        assert!(!live.waking);

        supervisor.resume_queue().await.unwrap();
        supervisor.pump().await;
        assert!(supervisor.dispatching.is_some());
        assert_eq!(supervisor.live().activity, Activity::Working);
    }

    #[tokio::test(start_paused = true)]
    async fn a_shell_step_opens_its_write_window_when_its_command_first_arrives() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor_with(path.clone(), FakeAdapter::claude());
        let generation = open(&mut supervisor, &chat).await;
        start_child(&mut supervisor, generation, "child", None);
        let windows = || -> i64 {
            rusqlite::Connection::open(&path)
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM chat_step_windows WHERE chat_id = ?1",
                    [&chat.id],
                    |row| row.get(0),
                )
                .unwrap()
        };
        let update = |supervisor: &mut Supervisor, input: serde_json::Value| {
            supervisor.on_event(Some(RuntimeEvent {
                generation,
                kind: EventKind::SubAgentToolUpdated {
                    sub_agent: NativeSubAgentId::new("child"),
                    item: NativeItemId::new("tool-1"),
                    title: "Bash".to_owned(),
                    status: ToolStatus::Running,
                    output: None,
                    detail: Some(ProviderDetail::new("tool_use", &input.to_string())),
                },
            }));
        };

        // First seen with no command yet: no window.
        update(&mut supervisor, serde_json::json!({}));
        supervisor.wait_for_save().await.unwrap();
        assert_eq!(windows(), 0);
        // The update that supplies the command opens it, once.
        let command = serde_json::json!({"command": "ticketd activity add T-KQ1 --brief x"});
        update(&mut supervisor, command.clone());
        supervisor.wait_for_save().await.unwrap();
        assert_eq!(windows(), 1);
        update(&mut supervisor, command);
        supervisor.wait_for_save().await.unwrap();
        assert_eq!(windows(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_does_not_leave_finished_results_on_an_input_that_is_then_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _chat) = supervisor(dir.path().join("workspace.sqlite3"));
        supervisor.dispatching = Some(Dispatch {
            attempt: "attempt".to_owned(),
            generation: RuntimeGeneration(1),
            starts_turn: false,
            early_rejection: None,
            preamble: None,
            finished: vec![Finished {
                native: "a".to_owned(),
                failed: false,
            }],
        });

        supervisor.request_stop().unwrap();
        let dispatch = supervisor.dispatching.take().unwrap();
        supervisor.not_accepted(dispatch, false, "rejected".to_owned());

        // Nothing is told to the main agent after a Stop, not even by the next message.
        assert!(supervisor.unreported.is_empty());
        assert!(supervisor.wake_after.is_none());
    }

    #[tokio::test]
    async fn an_answer_on_its_way_is_not_expired_when_its_sub_agent_ends_first() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        start_child(&mut supervisor, generation, "child", None);
        for (id, answering) in [("answered", Some("allow".to_owned())), ("waiting", None)] {
            supervisor.interactions.insert(
                id.to_owned(),
                LiveRequest {
                    generation,
                    request: NativeRequestId::new(id),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "child".to_owned(),
                    },
                    kind: InteractionKind::Approval {
                        description: "cargo test".to_owned(),
                        reason: None,
                        decisions: vec![ApprovalDecision::Allow],
                    },
                    answering,
                },
            );
        }
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::SubAgentEnded {
                sub_agent: NativeSubAgentId::new("child"),
                run: None,
                outcome: SubAgentOutcome::Completed,
                detail: None,
            },
        }));
        // The unanswered request goes with its asker; the answer on its way stays, so
        // the reply that settles it still finds it.
        assert_eq!(
            supervisor.interactions.keys().collect::<Vec<_>>(),
            ["answered"]
        );
        let (reply, answered) = oneshot::channel();
        supervisor.on_done(Done::Responded {
            interaction_id: "answered".to_owned(),
            response: "allow".to_owned(),
            outcome: RespondOutcome::Sent,
            reply,
        });
        assert!(answered.await.unwrap().is_ok());
        assert!(supervisor.interactions.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn closing_after_the_event_stream_is_lost_mid_stop_still_confirms_the_exit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        fake.set_close_outcome(CloseOutcome::Unconfirmed {
            reason: "the process did not exit".to_owned(),
        });
        let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        start_child(&mut supervisor, generation, "child", None);
        // A turn runs; the stream is lost while ticketd waits for its interrupt.
        fake.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new("turn-1"),
            origin: None,
        })
        .await;
        let started = next_event(&mut supervisor.runtime).await;
        supervisor.on_event(started);
        assert!(supervisor.active.is_some());
        fake.emit(EventKind::RuntimeLost {
            exit_code: None,
            diagnostics: "stream ended".to_owned(),
        })
        .await;

        let unconfirmed = supervisor.close_runtime(StopReason::TurnedOff, false).await;
        supervisor.wait_for_save().await.unwrap();

        // The retained handle was closed, found not to have exited, and nothing claims
        // the child stopped.
        assert!(unconfirmed.is_some());
        assert_eq!(
            latest_run(&path, &chat, "child"),
            (ChatSubAgentState::Lost, None)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn run_ended_keeps_runtime_loss_recovery_when_journal_rejects_it() {
        use ticketd_core::{
            AutomationAgentSettings, AutomationDefinition, RunAction, Step, StepAction, Trigger,
        };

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
                steps: vec![Step {
                    id: "agent".into(),
                    action: StepAction::RunAgent {
                        agent_id: Some(agent.id.clone()),
                        execution_folder: Some(dir.path().to_string_lossy().into_owned()),
                        on_failure: None,
                    },
                }],
            })
            .unwrap();
        workspace
            .set_automation_enabled(&automation.id, true)
            .unwrap();
        let ticket = workspace.create_ticket("Recover runtime loss").unwrap();
        workspace.add_tag(&ticket.reference, "triage").unwrap();
        workspace.queue_automation_runs().unwrap();
        let run = workspace.start_automation_runs(1).unwrap().remove(0);
        let RunAction::RunAgent(start) = workspace.advance_automation_run(&run.id, None).unwrap()
        else {
            panic!("the run did not start its agent");
        };
        drop(workspace);

        let fake = FakeAdapter::claude();
        let host = crate::test_hooks::chat_host_with_durable_pending_bytes(
            Arc::new({
                let path = path.clone();
                move || WorkspaceSession::for_file(&path)?.workspace()
            }),
            vec![Arc::new(fake.clone())],
            2048,
        )
        .unwrap();
        let settings = crate::Unattended {
            run_id: run.id.clone(),
            model: None,
            tools: agent.settings.tools,
            turn_limit: 1,
        };
        let run_handle = tokio::spawn({
            let host = host.clone();
            let chat_id = start.chat_id.clone();
            async move {
                host.run_unattended(&chat_id, "Inspect T-1", settings, Duration::from_secs(600))
                    .await
            }
        });
        tokio::time::timeout(Duration::from_secs(10), fake.wait_for_submissions(1))
            .await
            .unwrap();
        fake.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new("turn-1"),
            origin: None,
        })
        .await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while host
                .workspace()
                .unwrap()
                .chat(&start.chat_id)
                .unwrap()
                .active_turn
                .is_none()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        // Fail journal admission cleanly while the turn is active without queueing deferred batches:
        // emit an oversized delta (rejected on admission) and end the run cleanly before TurnEnded.
        let _ = fake
            .emit(EventKind::TextDelta {
                turn: NativeTurnId::new("turn-1"),
                item: NativeItemId::new("big"),
                text: "x".repeat(4096),
            })
            .await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while !matches!(
                host.live()
                    .get(&start.chat_id)
                    .and_then(|live| live.problem.as_ref()),
                Some(ChatProblem::StorageFailed { .. })
            ) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        let _ = host
            .end_run_agents(std::slice::from_ref(&start.chat_id))
            .await;
        let _ = run_handle.await;

        assert!(matches!(
            host.live()
                .get(&start.chat_id)
                .and_then(|live| live.problem.as_ref()),
            Some(ChatProblem::StorageFailed { .. })
        ));
        assert!(
            host.workspace()
                .unwrap()
                .chat(&start.chat_id)
                .unwrap()
                .active_turn
                .is_some()
        );

        // Retry storage recovers the kept runtime-loss record and closes the active Turn.
        host.recover_storage(&start.chat_id).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while host
                .workspace()
                .unwrap()
                .chat(&start.chat_id)
                .unwrap()
                .active_turn
                .is_some()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(
            host.live()
                .get(&start.chat_id)
                .is_none_or(|live| live.problem.is_none())
        );
    }
}
