//! One Chat's supervisor: a task that handles one message at a time and owns the
//! Chat's dispatch, queue policy, active turn, live requests and runtime lifetime.
//!
//! Adapter calls that can wait on the harness (open, submit, interrupt, respond) run in
//! their own tasks and report back as messages, so runtime events and commands keep
//! being handled while they are pending. Every durable write goes through the core.

mod background_tasks;
mod handover;
mod held;
pub(crate) use handover::OpeningRequest;
mod journal;
mod link_context;
mod permissions;
mod sub_agents;
mod views;

#[cfg(any(test, feature = "test-support"))]
pub(crate) use journal::raise_input_checkout_timeout;

#[cfg(test)]
use link_context::MAX_PENDING_CONTEXTS;
use link_context::{ContextRefreshScope, LinkContext, SessionContext};
use sub_agents::lost_work_note;

mod questions;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::{Future, pending};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use ticketd_core::HandoverWait;
use ticketd_core::{
    AddressedInput, Addressing, Chat, ChatAttachmentContent, ChatBackgroundTaskRuns,
    ChatContextRecord, ChatDispatch, ChatInputChange, ChatInputReceipt, ChatInteractionKind,
    ChatInteractionState, ChatItem, ChatMessage, ChatMessageNote, ChatMessageNoteKind,
    ChatObservation, ChatObservationBatch, ChatOwner, ChatSessionOrigin, ChatSubAgent,
    ChatSubAgentInputOutcome, ChatSubAgentState, ChatSubAgentStopper, ChatSubmissionIntent,
    ChatToolState, ChatTurnOrigin, ChatTurnReceipt, ChatTurnStarter, ChatTurnState,
    ContextSectionKind, Error, FailureKind, SessionModel,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use tracing::Instrument;
use uuid::Uuid;

use crate::host::{
    Activity, Board, CLOSE_TIMEOUT, CONTEXT_RECORD_NAME, ChatLive, ChatProblem, ChatView,
    ContextReport, ContextSource, DELIVERY_CONFIRMATION_TIMEOUT, HostError, HostLifecycle,
    INTERRUPT_TIMEOUT, LiveInteraction, LiveSettings, ResumeMode, SendMode, SettingChangeState,
    StopState, TEXT_CHECKPOINT_INTERVAL, TEXT_UPDATE_INTERVAL, WorkspaceOpener, is_refusal,
};
use crate::persistence::Persistence;
use crate::preview::assistant_message;
use crate::records::{
    FILES_RECORD_NAME, FilesRecord, PLAN_RECORD_NAME, PlanRecord, REASONING_RECORD_NAME,
    ReasoningRecord,
};
use crate::{HarnessCommand, SettingKey, SettingOutcome, StartSettings, StopReason, TurnEnding};

/// Now, in milliseconds since the Unix epoch.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}
use crate::addressed::{self, AddressSource};
use crate::outcome::{settle, tool_state};
use crate::subscription::ChatUpdate;
use crate::unattended::{SavedPrompt, UnattendedChat, replay_prompt_end, set_aside_first_message};
use crate::{
    ApprovalDecision, Capabilities, CloseOutcome, DeliveryEvidence, DispatchOutcome, EventKind,
    HarnessAdapter, HarnessRuntime, InteractionAnswer, InteractionKind, InteractionRequest,
    InteractionResolution, InteractionResponse, InterruptOutcome, InterruptRequest, NativeItemId,
    NativeRequestId, NativeSessionId, NativeSubAgentId, NativeTurnId, NoticeKind, OpenRequest,
    OpenedRuntime, Problem, PromptAdmission, ProviderDetail, Refusal, RespondOutcome, RuntimeEvent,
    RuntimeGeneration, SendSubAgentRequest, SessionStart, StopSubAgentOutcome, StopSubAgentRequest,
    SubAgentOutcome, SubAgentStopper, Submission, SubmissionId, SubmissionKind, Subscription,
    ToolStatus, TurnEvidence, TurnOrigin, TurnOutcome, TurnStarter,
};
use views::{AttachRequest, AttachSnapshot, HistorySource, JournalProgress, LiveRevisions, Views};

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
const QUEUE_READ_TIMEOUT: Duration = Duration::from_millis(250);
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
        note: Option<ChatMessageNote>,
        admission: Option<crate::StartAdmission>,
        reply: Reply<ChatInputReceipt>,
    },
    ScheduleSaved {
        message_id: String,
        reply: Reply<()>,
    },
    /// A held message the person has released and now sends.
    SendReleased {
        message_id: String,
        stop_epoch: u64,
        reply: Reply<()>,
    },
    SendUnattended {
        owner: Arc<UnattendedChat>,
        number: Option<u32>,
        text: String,
        reply: Reply<SavedPrompt>,
    },
    Stop(Reply<()>),
    StopOrdinary(Reply<bool>),
    StopInput {
        message_id: String,
        reply: Reply<()>,
    },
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
    ResumeQueue(Option<crate::StartAdmission>, Reply<()>),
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
    AskConnectorApproval {
        admission: crate::CallerAdmission,
        approval: Box<ticketd_core::connector_calls::ConnectorApproval>,
        reply: Reply<ApprovalDecision>,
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
    /// Continues a Chat after a claimed usage-limit reset.
    ContinueAfterLimit(SystemTime, Reply<()>),
    ContinueInterrupted {
        turn_id: String,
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
    /// The Chat's handover hold began or ended.
    HandoverChanged(Reply<()>),
    /// Proves the held Chat's work has ended, closing its program once it can.
    Release(Reply<crate::Release>),
    /// The Stop a handover begins with. Not the person's separate Stop, so it does not
    /// cancel the handover.
    StopForHandover(Reply<()>),
    /// Stops one thing a held Chat has not finished, and answers with what is left.
    StopHandoverWork {
        work_id: String,
        reply: Reply<crate::Release>,
    },
    /// Settles what can be known of a delivery nobody is sure of, without sending.
    LookAgain(Reply<crate::Release>),
    /// Open the handover's destination and give it the reviewed message.
    SendOpening(Box<OpeningRequest>, Reply<()>),
    /// Whether a fresh supervisor may take this one's place.
    Replaceable(Reply<()>),
    /// End, handing over what is still waiting. Answers `None` when a program of its
    /// own stops it from ending.
    Retire(oneshot::Sender<Option<Retired>>),
    HistoryChanged,
    Changed,
    #[cfg(test)]
    StallNextClaimedWrite(Box<dyn FnOnce() + Send + Sync>),
    #[cfg(test)]
    BeforeNextNoteWrite(Box<dyn FnOnce() + Send + Sync>),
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
        generation: RuntimeGeneration,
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
        withdrawn: Vec<String>,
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
    session: Option<crate::caller::SessionGuard>,
    generation: RuntimeGeneration,
    result: Result<OpenedRuntime, Problem>,
    accepted: oneshot::Sender<()>,
    context: Result<Option<String>, String>,
    previous_context: Option<ChatContextRecord>,
    participant: Option<String>,
    task_runs: HashMap<String, ChatBackgroundTaskRuns>,
    worktree_use: Option<ticketd_core::ManagedWorktreeUse>,
    silent_link_seq: Option<i64>,
}

struct Runtime {
    session: Option<crate::caller::SessionGuard>,
    generation: RuntimeGeneration,
    /// Whose native session this process holds; `None` for the Chat's own.
    participant: Option<String>,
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
    sub_agent_input: sub_agents::RuntimeSubAgents,
    tools: HashSet<String>,
    /// The shell Steps whose write window is open, by tool id.
    shell_windows: HashSet<String>,
    /// Harness notices already kept for this session.
    said: HashSet<String>,
    context: Option<ContextReport>,
    links: SessionContext,
    /// When the session compacted, kept for a context report that comes later.
    compacted_at: Option<i64>,
    settings: permissions::RuntimeSettings,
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
    origin: ChatSessionOrigin,
    native_session: Option<NativeSessionId>,
    preamble: Option<String>,
    reply: Option<Reply<()>>,
    context_changed: Option<ContextRefreshScope>,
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

struct UserInput {
    command_id: Option<String>,
    text: String,
    attachments: Vec<ChatAttachmentContent>,
    change: Option<ChatInputChange>,
    note: Option<ChatMessageNote>,
}

/// Submissions ticketd itself makes to wake the main agent are named `wake-N`; the
/// person's messages are named by a UUID.
fn is_wake(attempt: &str) -> bool {
    attempt.starts_with("wake-")
}

/// Submissions ticketd itself makes to continue a Chat after a usage limit reset.
fn is_continue_attempt(attempt: &str) -> bool {
    attempt.starts_with("continue-")
}

#[derive(Default)]
struct ContinueState {
    prompt_epoch: Option<u64>,
    origin_pending: bool,
    sent: bool,
    /// A hold began while the prompt was being written.
    held_while_sent: bool,
    count: u32,
}

impl ContinueState {
    /// Gives up a prompt that has not gone out. One being written still starts a
    /// Turn, which is waited for like any other.
    fn cancel_unsent(&mut self) {
        if !self.sent {
            self.cancel();
        }
    }

    fn cancel(&mut self) {
        self.prompt_epoch = None;
        self.origin_pending = false;
        self.sent = false;
        self.held_while_sent = false;
    }

    fn take_origin(&mut self) -> Option<TurnOrigin> {
        if !self.origin_pending {
            return None;
        }
        self.origin_pending = false;
        self.sent = false;
        Some(TurnOrigin {
            by: TurnStarter::TicketdContinue,
            sub_agent: None,
        })
    }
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
/// A stored notice for the person; one place for its shape.
fn notice_observation(text: String, from_harness: bool) -> ChatObservation {
    ChatObservation::Notice {
        notice_id: Uuid::new_v4().to_string(),
        text,
        from_harness,
    }
}

fn notice_excerpt(text: &str) -> String {
    text.trim().chars().take(60).collect()
}

/// Whether the person's words are a harness command (`/compact`), which starts a turn of
/// its own and is never steered into the one running.
fn is_slash_command(text: &str) -> bool {
    text.trim_start().starts_with('/')
}

/// Said in the Chat when a participant's session is replaced.
const FRESH_SESSION: &str = "Started a fresh session for this Agent: a saved memory it had been \
                             given is no longer used.";

const BACKGROUND_WORK: &str = "Background work is still running, and changing who answers would \
                               end it. Stop it or wait for it to finish, then send this again.";

enum PreparedDispatch<T> {
    Ready(T),
    Skipped,
    NeedsNewTurn,
    /// Not sent: the approved context cannot be supplied.
    Held(String),
    /// Another participant's session has to be opened first.
    SwitchParticipant {
        keep_settings: bool,
    },
    /// The participant's session was retired: a new one has to be opened first.
    FreshSession,
}

enum DispatchProgress {
    Finished,
    /// Close the session and open the participant's before this input goes out. The next
    /// one opens with this one's model and effort only when `keep_settings` is set.
    Reopen {
        keep_settings: bool,
    },
    Skipped,
    WorkspaceBusy,
    NeedsNewTurn,
}

/// Why a session could not be chosen for an input.
enum Unaligned {
    Later,
    Held(String),
}

fn section_versions(address: Option<&AddressedInput>) -> Vec<(String, String)> {
    address
        .into_iter()
        .flat_map(|address| &address.sections)
        .map(|section| (section.id.clone(), section.version.clone()))
        .collect()
}

struct ActiveTurn {
    turn_id: String,
    /// Stop can arrive after TurnStarted but before processing evidence ties the input to it.
    start_attempt: Option<String>,
    native: NativeTurnId,
    /// Started by the harness or by ticketd, not by the person's message.
    by_itself: bool,
    /// Open for as long as the Turn is, so every line about it is correlated and its close
    /// records how long it took.
    span: tracing::Span,
}

struct LiveRequest {
    from: questions::RequestSource,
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

pub(crate) struct RoutedCommand {
    stop_epoch: u64,
    command: Command,
}

// Stop and Shutdown must reach the active Harness when ordinary requests are queued.
#[derive(Clone)]
pub(crate) struct CommandSender {
    ordinary: mpsc::Sender<RoutedCommand>,
    control: mpsc::UnboundedSender<RoutedCommand>,
    stop_epoch: Arc<AtomicU64>,
    ordinary_workspace: Option<u64>,
    /// The route of the supervisor that replaces this one. A command this one no longer
    /// takes goes there, so whoever fetched the old route loses nothing.
    successor: Arc<Mutex<Option<CommandSender>>>,
}

pub(crate) struct CommandMailbox {
    pending_control: Option<RoutedCommand>,
    /// What a replaced supervisor had not taken yet, in the order it was sent.
    inherited: VecDeque<RoutedCommand>,
    ordinary: mpsc::Receiver<RoutedCommand>,
    control: mpsc::UnboundedReceiver<RoutedCommand>,
}

impl CommandSender {
    pub(crate) fn channel(capacity: usize) -> (Self, CommandMailbox) {
        let (ordinary, pending) = mpsc::channel(capacity);
        let (control, priority) = mpsc::unbounded_channel();
        (
            Self {
                ordinary,
                control,
                stop_epoch: Arc::new(AtomicU64::new(0)),
                ordinary_workspace: None,
                successor: Arc::default(),
            },
            CommandMailbox {
                pending_control: None,
                inherited: VecDeque::new(),
                ordinary: pending,
                control: priority,
            },
        )
    }

    pub(crate) async fn send(&self, mut command: Command) -> Result<(), ()> {
        let mut route = self.clone();
        loop {
            match route.deliver(command).await {
                Ok(()) => return Ok(()),
                Err(refused) => command = *refused,
            }
            let next = route.successor().clone();
            route = next.ok_or(())?;
        }
    }

    fn successor(&self) -> std::sync::MutexGuard<'_, Option<CommandSender>> {
        self.successor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn same_route(&self, other: &CommandSender) -> bool {
        self.ordinary.same_channel(&other.ordinary)
    }

    /// Takes over again after `next` could not: what waited for it comes back here.
    pub(crate) fn take_back(&self, mut next: CommandMailbox) {
        *self.successor() = None;
        let route = self.clone();
        tokio::spawn(async move {
            for routed in next.drain().await {
                // A supervisor that has gone drops the reply, which answers the caller.
                let _ = route.deliver(routed.command).await;
            }
        });
    }

    /// Delivers to this route's own supervisor only.
    async fn deliver(&self, command: Command) -> Result<(), Box<Command>> {
        // Stamp before waiting for space, so newer Stop also fences old blocked senders.
        let refused = match command {
            Command::Stop(_)
            | Command::StopOrdinary(_)
            | Command::StopForHandover(_)
            | Command::Shutdown(..) => {
                let stop_epoch = self.stop_epoch.fetch_add(1, Ordering::Relaxed) + 1;
                self.control
                    .send(RoutedCommand {
                        stop_epoch,
                        command,
                    })
                    .map_err(|refused| refused.0)
            }
            _ => {
                let stop_epoch = self.stop_epoch.load(Ordering::Relaxed);
                self.ordinary
                    .send(RoutedCommand {
                        stop_epoch,
                        command,
                    })
                    .await
                    .map_err(|refused| refused.0)
            }
        };
        refused.map_err(|routed| Box::new(routed.command))
    }

    /// One count of Stops for both, so a command keeps its place relative to them.
    pub(crate) fn count_stops_with(&mut self, old: &CommandSender) {
        self.stop_epoch = old.stop_epoch.clone();
    }

    /// Makes `next` the route that follows this one, and asks this one's supervisor to
    /// end. What it had not taken is answered to the caller, in order.
    /// `None` when the supervisor stays: it refused, and it keeps its own route.
    pub(crate) async fn retire_into(&self, next: &CommandSender) -> Option<Retired> {
        *self.successor() = Some(next.clone());
        let (reply, retired) = oneshot::channel();
        if self.deliver(Command::Retire(reply)).await.is_err() {
            // It has ended already.
            return Some(Retired::default());
        }
        // A supervisor that goes without answering took nothing with it.
        retired.await.unwrap_or_else(|_| Some(Retired::default()))
    }

    pub(crate) fn with_ordinary_workspace(mut self, generation: Option<u64>) -> Self {
        self.ordinary_workspace = generation;
        self
    }

    pub(crate) fn is_ordinary_at(&self, generation: u64) -> bool {
        self.ordinary_workspace == Some(generation)
    }

    pub(crate) async fn closed(&self) {
        self.ordinary.closed().await;
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.ordinary.is_closed()
    }
}

impl CommandMailbox {
    async fn recv_routed(&mut self) -> Option<RoutedCommand> {
        if let Some(command) = self
            .pending_control
            .take()
            .or_else(|| self.inherited.pop_front())
        {
            return Some(command);
        }
        tokio::select! {
            biased;
            Some(command) = self.control.recv() => Some(command),
            command = self.ordinary.recv() => command,
        }
    }

    #[cfg(test)]
    pub(crate) async fn recv(&mut self) -> Option<Command> {
        self.recv_routed().await.map(|routed| routed.command)
    }

    fn close(&mut self) {
        self.ordinary.close();
        self.control.close();
    }

    /// Closes the mailbox and empties it.
    async fn drain(&mut self) -> Vec<RoutedCommand> {
        self.close();
        let mut left: Vec<_> = self.pending_control.take().into_iter().collect();
        left.extend(self.inherited.drain(..));
        while let Some(command) = self.control.recv().await {
            left.push(command);
        }
        while let Some(command) = self.ordinary.recv().await {
            left.push(command);
        }
        left
    }

    pub(crate) fn inherit(&mut self, commands: Vec<RoutedCommand>) {
        self.inherited.extend(commands);
    }
}

/// What a supervisor leaves to the one that replaces it.
#[derive(Default)]
pub(crate) struct Retired {
    pub(crate) commands: Vec<RoutedCommand>,
    pub(crate) accepted_stop_epoch: u64,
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
    journal: journal::Journal,
    turn_start: Option<ChatTurnReceipt>,
    views: Views,
    live_revisions: LiveRevisions,
    workspace_generation: u64,
    adapter: Option<Arc<dyn HarnessAdapter>>,
    harness_target: Option<crate::HarnessTarget>,
    monitor: Arc<crate::HarnessMonitor>,
    context: Option<ContextSource>,
    addressing: Option<AddressSource>,
    find_cli: crate::host::FindCli,
    chat_admission: Option<Arc<crate::advice::ChatPromptAdmission>>,
    /// The section versions the running turn was started with.
    turn_context: Vec<(String, String)>,
    /// Set for the Chat of an Automation run: every session opens with these settings.
    unattended: Option<Arc<UnattendedChat>>,
    board: Arc<Board>,
    commands: CommandMailbox,
    pending_shutdown: Option<StopReason>,
    pending_shutdown_save: Option<crate::unattended::ShutdownSaveSender>,
    accepted_stop_epoch: u64,
    /// The Chat's Stop epoch when this task last acted on a Stop.
    processed_stop_epoch: u64,
    stop_pause_epoch: u64,
    stop_revision: u64,
    direct_held_after_off: bool,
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
    sub_agents: sub_agents::SubAgents,
    continue_state: ContinueState,
    /// The background tasks running in this runtime, by native ID.
    background_tasks: HashMap<String, background_tasks::LiveTask>,
    /// Task output not written yet: (task, run, text, bytes dropped before it), in order.
    task_output: Vec<(String, Option<String>, background_tasks::BoundedTail, u64)>,
    /// Total live bytes currently held in `task_output`.
    pending_task_output_bytes: usize,
    /// Retained run IDs for rejecting stale frames without reading the Workspace.
    task_runs: HashMap<String, ChatBackgroundTaskRuns>,
    task_ends_before_start: HashMap<String, Option<String>>,
    /// Whether the Chat's queue was paused when `pump` last read it. A paused queue keeps
    /// the wake from being sent, so the results waiting for it are not work in progress.
    queue_paused: bool,
    queue_resume_superseded: Option<Arc<AtomicBool>>,
    /// Input the person sent for immediate dispatch, ahead of the queue.
    direct: VecDeque<(PendingInput, DirectSend)>,
    /// Prepared edits keep their saved rows. The automatic queue waits for the
    /// composer, while an explicit Send now or Resume may still release them.
    prepared_queue_edits: HashSet<String>,
    /// Input the person asked to send again although its delivery is uncertain.
    resend: Option<PendingInput>,
    /// Selected history for a fresh session, sent with the next new turn.
    preamble: Option<String>,
    links: LinkContext,
    text: Vec<TextBuffer>,
    pending_tools: Vec<(String, ChatObservation)>,
    interactions: BTreeMap<String, LiveRequest>,
    stop: Option<StopState>,
    stop_when_turn_known: bool,
    problem: Option<ChatProblem>,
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
    queue_reader: Option<JoinHandle<()>>,
    /// How long queue dispatch waits for one Workspace read. A slow disk delays a
    /// message instead of keeping it; reads that stay quick keep Stop quick.
    queue_read_limit: Duration,
    /// Whether `pump` still needs to probe Workspace for queued input while idle.
    queue_probe_needed: bool,
    /// The runtime is being closed on purpose; its connection ending is not a loss.
    closing: bool,
    permissions: permissions::PermissionSettings,
    lifecycle: Arc<HostLifecycle>,
    handover: handover::Watch,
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
        Refusal::AutomationPromptNotAllowed
            | Refusal::AutomationPromptOwnershipUnavailable
            | Refusal::HandoverDestinationGone
            | Refusal::HandoverContextChanged
            | Refusal::HandoverContextUnavailable
    )
}

/// What the application tells a Chat about the input it is about to send.
pub(crate) struct Sources {
    pub(crate) context: Option<ContextSource>,
    pub(crate) addressing: Option<AddressSource>,
    pub(crate) find_cli: crate::host::FindCli,
}

/// A route made before its supervisor, so commands wait for it in order.
pub(crate) struct Route {
    pub(crate) sender: CommandSender,
    pub(crate) mailbox: CommandMailbox,
    pub(crate) accepted_stop_epoch: u64,
}

impl Route {
    pub(crate) fn new() -> Self {
        let (sender, mailbox) = CommandSender::channel(64);
        Self {
            sender,
            mailbox,
            accepted_stop_epoch: 0,
        }
    }
}

impl Supervisor {
    // Passing the host's core dependencies individually keeps `Supervisor`'s boundary explicit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn(
        chat: &Chat,
        persistence: Arc<Persistence>,
        adapter: Option<Arc<dyn HarnessAdapter>>,
        sources: Sources,
        board: Arc<Board>,
        monitor: Arc<crate::HarnessMonitor>,
        unattended: Option<Arc<UnattendedChat>>,
        lifecycle: Arc<HostLifecycle>,
        route: Route,
    ) -> CommandSender {
        let (mut supervisor, _) = Self::new(
            chat,
            persistence,
            adapter,
            sources.context,
            board,
            monitor,
            unattended,
            lifecycle,
        );
        supervisor.addressing = sources.addressing;
        supervisor.commands = route.mailbox;
        supervisor.accepted_stop_epoch = route.accepted_stop_epoch;
        supervisor.find_cli = sources.find_cli;
        let span = supervisor.span.clone();
        tokio::spawn(supervisor.run().instrument(span));
        route.sender
    }

    // Matches `Supervisor::spawn`; dependencies are already owned by `ChatHost`.
    #[allow(clippy::too_many_arguments)]
    fn new(
        chat: &Chat,
        persistence: Arc<Persistence>,
        adapter: Option<Arc<dyn HarnessAdapter>>,
        context: Option<ContextSource>,
        board: Arc<Board>,
        monitor: Arc<crate::HarnessMonitor>,
        unattended: Option<Arc<UnattendedChat>>,
        lifecycle: Arc<HostLifecycle>,
    ) -> (Self, CommandSender) {
        let (sender, commands) = CommandSender::channel(64);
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
        let harness_target = adapter.as_ref().map(|adapter| crate::HarnessTarget {
            harness_id: adapter.harness().key.as_str(),
            profile_id: chat.codex_account.as_ref().map(|account| account.id),
        });
        let processed_stop_epoch = lifecycle.advice_stops().epoch(&chat.id);
        let supervisor = Self {
            span,
            chat_id: chat.id.clone(),
            number: NEXT_SUPERVISOR.fetch_add(1, Ordering::Relaxed),
            open_workspace: persistence.workspace_opener(lifecycle.workspace_generation()),
            journal: journal::Journal::new(persistence.confirmations()),
            persistence,
            turn_start: None,
            views: Views::new(),
            live_revisions: LiveRevisions::default(),
            workspace_generation: lifecycle.workspace_generation(),
            adapter,
            harness_target,
            monitor,
            context,
            addressing: None,
            find_cli: crate::cli::executable,
            chat_admission: None,
            turn_context: Vec::new(),
            unattended,
            board,
            commands,
            pending_shutdown: None,
            pending_shutdown_save: None,
            accepted_stop_epoch: 0,
            processed_stop_epoch,
            stop_pause_epoch: 0,
            stop_revision: 0,
            direct_held_after_off: false,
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
            links: LinkContext::default(),
            text: Vec::new(),
            pending_tools: Vec::new(),
            interactions: BTreeMap::new(),
            stop: None,
            stop_when_turn_known: false,
            problem: None,
            show_text_at: None,
            checkpoint_at: None,
            stop_deadline: None,
            sub_agents: sub_agents::SubAgents::new(),
            continue_state: ContinueState::default(),
            background_tasks: HashMap::new(),
            task_output: Vec::new(),
            pending_task_output_bytes: 0,
            task_runs: HashMap::new(),
            task_ends_before_start: HashMap::new(),
            queue_paused: false,
            queue_resume_superseded: None,
            shutting_down: false,
            shut_down_for: None,
            queue_start: None,
            saved_reply: None,
            queue_read_retry_at: None,
            queue_reader: None,
            queue_read_limit: QUEUE_READ_TIMEOUT,
            queue_probe_needed: true,
            closing: false,
            permissions: permissions::PermissionSettings::new(chat.effective_settings.clone()),
            lifecycle,
            handover: handover::Watch::default(),
        };
        (supervisor, sender)
    }

    async fn run(mut self) {
        let _sub_agent_replies = self.persistence.sub_agent_reply_lifetime(self.number);
        let stop_changes = self.lifecycle.advice_stops().changed.clone();
        loop {
            let stopped = stop_changes.notified();
            self.expire_stopped_questions();
            let timer = self.next_timer();
            tokio::select! {
                event = self.journal.next_event() => match event {
                    journal::JournalEvent::Confirmed(report) => self.on_confirmation(report),
                    journal::JournalEvent::Retry => self.retry_deferred(),
                    journal::JournalEvent::AdmissionFinished(result) => {
                        let _ = self.receive_admission(result);
                    }
                },
                command = async {
                    if let Some(why) = self.pending_shutdown.take() {
                        return Some(RoutedCommand {
                            stop_epoch: self.accepted_stop_epoch,
                            command: Command::Shutdown(why, oneshot::channel().0),
                        });
                    }
                    self.commands.recv_routed().await
                } => match command {
                    Some(RoutedCommand { stop_epoch, command: Command::Shutdown(why, reply) }) => {
                        self.accepted_stop_epoch = self.accepted_stop_epoch.max(stop_epoch);
                        self.shutting_down = true;
                        // Nothing is sent later by itself, also by a supervisor kept
                        // to finish its saves.
                        self.end_opening(HandoverWait::Reopened, None);
                        self.views.cancel_attaches();
                        let keep_permission_recovery = self.permissions.restart_pending()
                            && self.runtime.is_none()
                            && self.opening.is_none();
                        let mut unconfirmed = if self.shut_down_for == Some(why) {
                            None
                        } else {
                            self.stop_runtime(why).await
                        };
                        // The app may be closing: wait, but not forever.
                        if let Some(saving) = self.keep_design_copies(None) {
                            let _ = timeout(CLOSE_TIMEOUT, saving).await;
                        }
                        if self.saving() {
                            let _ = self.wait_for_save_bounded().await;
                        }
                        let wait_for_timeout_admission = why == StopReason::TimeLimit
                            && self.unattended.is_some()
                            && self.journal.failure().is_none()
                            && self.journal.waiting_for_admission();
                        if (!wait_for_timeout_admission && self.admission_running())
                            || self.journal.rechecking_admission()
                        {
                            let reason = unconfirmed.get_or_insert_with(String::new);
                            if !reason.is_empty() {
                                reason.push_str(". ");
                            }
                            reason.push_str("the Chat journal operation was still running at shutdown");
                        }
                        let pending_save = self.unattended.as_ref().and_then(|unattended| {
                            let finish = self.pending_shutdown_save.take()
                                .unwrap_or_else(|| unattended.begin_shutdown_save());
                            let save = (!wait_for_timeout_admission).then(|| {
                                let failure = self.journal.failure().cloned().or_else(|| {
                                    self.journal.waiting_for_admission().then(|| {
                                        "Chat history is still waiting for the local journal.".into()
                                    })
                                });
                                failure.map_or(Ok(self.journal.accepted_position()), Err)
                            });
                            if save.is_some() {
                                finish.send_replace(save);
                            }
                            wait_for_timeout_admission.then_some(finish)
                        });
                        if why == StopReason::TurnedOff && !self.finish_unattended_shutdown(why).await {
                            let reason = unconfirmed.get_or_insert_with(String::new);
                            if !reason.is_empty() {
                                reason.push_str(". ");
                            }
                            reason.push_str("the Automation Prompt was not confirmed set aside at shutdown");
                        }
                        let keep_automation_recovery = why == StopReason::RunEnded
                            && self.unattended.is_some()
                            && (self.journal.runtime_loss_pending()
                                || self.journal.ending_pending()
                                || self.journal.waiting_for_admission());
                        if keep_automation_recovery {
                            // The run has stopped. Keep its retained observations
                            // available to Retry storage after releasing unattended settings.
                            self.unattended = None;
                        }
                        self.publish();
                        let keep_off_recovery = why == StopReason::TurnedOff
                            && (keep_permission_recovery
                                || self.journal.runtime_loss_pending()
                                || self.journal.stop_pause_pending()
                                || self.journal.ending_pending()
                                || self.saving());
                        if keep_off_recovery {
                            self.views.detach_all();
                        }
                        if keep_automation_recovery || keep_off_recovery {
                            self.persistence.stop_sub_agent_replies(self.number);
                            self.queue_start = None;
                            let _ = reply.send(unconfirmed);
                            continue;
                        }
                        if !self.views.finish_history_read().await {
                            let reason = unconfirmed.get_or_insert_with(String::new);
                            if !reason.is_empty() {
                                reason.push_str(". ");
                            }
                            reason.push_str("the Chat history read was still running at shutdown");
                        }
                        let (reply, admission) = if let Some(finish) = pending_save {
                            // The Harness has closed. The run still needs the real journal position.
                            let _ = reply.send(unconfirmed.take());
                            let result = self.wait_for_admission().await
                                .map(|()| self.journal.accepted_position())
                                .map_err(|error| error.to_string());
                            (None, Some((finish, result)))
                        } else {
                            (Some(reply), None)
                        };
                        self.board.report(&self.chat_id, self.number, None);
                        self.commands.close();
                        drop(self);
                        if let Some((finish, result)) = admission {
                            finish.send_replace(Some(result));
                        } else if let Some(reply) = reply {
                            let _ = reply.send(unconfirmed);
                        }
                        return;
                    }
                    Some(RoutedCommand { command: Command::Retire(reply), .. }) => {
                        // Nobody waits any more: whoever asked has kept this one.
                        if reply.is_closed() {
                            continue;
                        }
                        if self.saving() {
                            let _ = self.wait_for_save_bounded().await;
                        }
                        if self.require_replaceable_now().is_err() {
                            let _ = reply.send(None);
                            continue;
                        }
                        let commands = self.commands.drain().await;
                        let _ = self.views.finish_history_read().await;
                        self.board.report(&self.chat_id, self.number, None);
                        let accepted_stop_epoch = self.accepted_stop_epoch;
                        drop(self);
                        let _ = reply.send(Some(Retired { commands, accepted_stop_epoch }));
                        return;
                    }
                    Some(routed) => {
                        if self.shutting_down {
                            if self.lifecycle.is_off() {
                                // A command may have taken a sender before Chat was switched off.
                                continue;
                            }
                            self.shutting_down = false;
                            self.shut_down_for = None;
                        }
                        if let Some(command) = self.command_after_stop(routed) {
                            let turn = self.turn_span();
                            self.on_command(command).instrument(turn).await;
                        }
                    }
                    None => {
                        self.shutting_down = true;
                        self.stop_runtime(StopReason::Quit).await;
                        let _ = self.views.finish_history_read().await;
                        self.board.report(&self.chat_id, self.number, None);
                        return;
                    }
                },
                Some(opened) = self.finished_open.recv() => {
                    // Dropping the handoff while Off lets the opening worker close
                    // the late runtime. Other completions wait for storage recovery.
                    if !self.shutting_down {
                        let span = self.turn_span();
                        self.on_opened(opened).instrument(span).await;
                    }
                }
                (request, committed, snapshot) = self.views.next_attach() => {
                    self.complete_attach(request, committed, snapshot);
                }
                Some(done) = self.finished.recv(), if !self.shutting_down => {
                    self.turn_span().in_scope(|| self.on_done(done));
                }
                event = next_event(&mut self.runtime), if !self.shutting_down => {
                    if !self.turn_span().in_scope(|| self.on_event(event)) {
                        continue;
                    }
                }
                () = stopped, if self.interactions.values().any(|request| !request.from.is_harness()) => {},
                () = questions::wait_for_withdrawn_question(&mut self.interactions) => {
                    self.expire_stopped_questions();
                }
                () = wait_for_retired_cleanup(&mut self.retired_cleanup) => {}
                () = sleep_until_some(timer), if !self.shutting_down => {
                    if !self.turn_span().in_scope(|| self.on_timer()) {
                        continue;
                    }
                }
            }
            if self.commands.pending_control.is_some() {
                continue;
            }
            self.stop_if_storage_failed().await;
            // A held Chat keeps its program: a reopen waits for the hold to end.
            if !self.journal.waiting_for_admission()
                && !self.held()
                && let Some(value) = self.permissions.take_reopen()
            {
                self.reopen_for_permission(value).await;
                self.bump_settings_revision();
            }
            // Before the queue can start another turn, so held changes apply to it.
            if !self.saving() && self.send_held_settings() {
                self.bump_settings_revision();
            }
            self.pump().await;
            // Dispatch preparation can fail without sending anything that would wake us.
            self.stop_if_storage_failed().await;
            self.publish();
            self.signal_handover();
        }
    }

    async fn stop_if_storage_failed(&mut self) {
        let Some(error) = self.journal.failure() else {
            return;
        };
        let error = error.to_string();
        self.persistence
            .fail_unadmitted_sub_agent_replies(self.number, &error);
        self.fail_opening(&error);
        if self.runtime.is_some() || self.opening.is_some() {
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
            self.views.retry_at(),
            self.sub_agents.grace_deadline(),
            self.sub_agents.wake_deadline(),
            self.stale_tasks_due(),
            self.links.retry_at(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn pause(&mut self, problem: ChatProblem) {
        match &problem {
            ChatProblem::OpenFailed { problem, .. } => self.fail_opening_with(problem),
            ChatProblem::DispatchRefused { detail } | ChatProblem::RuntimeLost { detail } => {
                self.fail_opening(detail);
            }
            _ => {}
        }
        self.hold_queue();
        self.problem = Some(problem);
    }

    fn require_codex_reopen(&mut self) {
        self.pause(ChatProblem::OpenFailed {
            problem: Problem {
                kind: crate::ProblemKind::LoginRequired,
                message: "Check the original Codex account in Settings, then reopen this Chat."
                    .to_owned(),
                detail: None,
                resets_at: None,
            },
            native_resume: true,
        });
    }

    /// Pauses the queue and drops what was to go ahead of it: input stays queued
    /// until the person resumes or sends it.
    fn hold_queue(&mut self) {
        self.fence_queue_dispatch();
        let _ = self.stage_pause();
    }

    fn fence_queue_dispatch(&mut self) {
        self.stop_revision += 1;
        self.supersede_queue_resume();
        self.clear_direct();
        self.resend = None;
    }

    fn clear_direct(&mut self) {
        self.direct_held_after_off = false;
        self.saved_reply = None;
        self.queue_read_retry_at = None;
        self.direct.clear();
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    fn command_after_stop(&mut self, routed: RoutedCommand) -> Option<Command> {
        let RoutedCommand {
            stop_epoch,
            mut command,
        } = routed;
        if matches!(command, Command::Shutdown(..))
            || !self.shutting_down
                && (matches!(command, Command::Stop(_) | Command::StopForHandover(_))
                    || self.unattended.is_none() && matches!(command, Command::StopOrdinary(_)))
        {
            self.accepted_stop_epoch = self.accepted_stop_epoch.max(stop_epoch);
        }
        if stop_epoch >= self.accepted_stop_epoch {
            return Some(command);
        }
        let superseded =
            || HostError::Core(Error::Chat("A newer Stop superseded this request.".into()));
        match command {
            Command::Send { ref mut mode, .. } => {
                // A background-only Stop may have found an empty queue and left
                // the runtime alive. This older input must still wait for Resume.
                if self.stop_pause_epoch < self.accepted_stop_epoch {
                    let _ = self.stage_stop_pause();
                }
                *mode = SendMode::Queue;
                Some(command)
            }
            Command::ResumeQueue(_, reply)
            | Command::SendQueuedNow { reply, .. }
            | Command::Resend { reply, .. }
            | Command::Resume { reply, .. }
            | Command::PrepareFirstSend { reply, .. }
            | Command::SendSubAgent { reply, .. }
            | Command::Respond { reply, .. }
            | Command::SendOpening(_, reply)
            | Command::ContinueInterrupted { reply, .. } => {
                let _ = reply.send(Err(superseded()));
                None
            }
            Command::AskConnectorApproval { reply, .. } => {
                let _ = reply.send(Err(superseded()));
                None
            }
            Command::SendUnattended { reply, .. } => {
                let _ = reply.send(Err(superseded()));
                None
            }
            Command::ScheduleSaved { reply, .. }
            | Command::ScheduleReviewHandoff(reply)
            | Command::ContinueAfterLimit(_, reply)
            | Command::SendReleased { reply, .. } => {
                // Their input was already saved. The newer Stop holds it in the queue.
                let _ = reply.send(Ok(()));
                None
            }
            Command::Stop(reply) | Command::StopForHandover(reply) => {
                let _ = reply.send(Ok(()));
                None
            }
            Command::StopOrdinary(reply) => {
                let _ = reply.send(Ok(self.unattended.is_none()));
                None
            }
            _ => Some(command),
        }
    }

    async fn on_command(&mut self, command: Command) {
        // A command may follow a write made outside this task (links, folder, retention).
        self.views.history_changed();
        let needs_queue_probe = match &command {
            Command::Attach { .. }
            | Command::Stop(_)
            | Command::StopOrdinary(_)
            | Command::StopInput { .. }
            | Command::AskConnectorApproval { .. }
            | Command::StopSubAgent { .. }
            | Command::StopBackgroundTask { .. }
            | Command::StopForHandover(_)
            | Command::StopHandoverWork { .. }
            | Command::SendSubAgent { .. }
            | Command::PrepareQueueEdit { .. }
            | Command::Trash(_)
            | Command::ChangeSetting { .. }
            | Command::HistoryChanged
            | Command::Shutdown(..) => false,
            Command::Send { .. }
            | Command::ScheduleSaved { .. }
            | Command::SendReleased { .. }
            | Command::SendUnattended { .. }
            | Command::RecoverStorage(_)
            | Command::ResumeQueue(..)
            | Command::ScheduleReviewHandoff(_)
            | Command::SendQueuedNow { .. }
            | Command::ReorderQueued { .. }
            | Command::ConfirmQueueEdit { .. }
            | Command::Respond { .. }
            | Command::Resume { .. }
            | Command::ContinueAfterLimit(..)
            | Command::ContinueInterrupted { .. }
            | Command::Resend { .. }
            | Command::StartWith(_)
            | Command::PrepareFirstSend { .. }
            | Command::HandoverChanged(_)
            | Command::Release(_)
            | Command::LookAgain(_)
            | Command::Replaceable(_)
            | Command::SendOpening(..)
            | Command::Retire(_)
            | Command::Changed
            | Command::LinksChanged => true,
            #[cfg(test)]
            Command::StallNextClaimedWrite(_) | Command::BeforeNextNoteWrite(_) => true,
        };
        if needs_queue_probe {
            self.queue_probe_needed = true;
        }
        let Some(command) = self.refuse_while_held(command) else {
            return;
        };
        match command {
            Command::SendOpening(request, reply) => self.start_opening(*request, reply),
            Command::Replaceable(reply) => {
                let _ = reply.send(self.require_replaceable());
            }
            // Taken by the loop itself, which owns the mailbox.
            Command::Retire(reply) => {
                let _ = reply.send(None);
            }
            Command::HandoverChanged(reply) => {
                self.on_handover_changed();
                let _ = reply.send(Ok(()));
            }
            Command::Release(reply) => {
                let release = self.release().await;
                if let Ok(found) = &release {
                    self.handover.outstanding.clone_from(&found.outstanding);
                }
                let _ = reply.send(release);
            }
            Command::StopHandoverWork { work_id, reply } => {
                let _ = reply.send(self.stop_handover_work(&work_id).await);
            }
            Command::LookAgain(reply) => {
                let looked = self.look_again().await;
                if let Ok(found) = &looked {
                    self.handover.outstanding.clone_from(&found.outstanding);
                }
                let _ = reply.send(looked);
            }
            Command::Attach {
                start,
                load_earlier,
                reply,
            } => {
                self.request_attach(AttachRequest {
                    start,
                    load_earlier,
                    reply,
                });
            }
            Command::SendUnattended {
                owner,
                number,
                text,
                reply,
            } => {
                let planning = ticketd_core::today::is_planning_claim(&owner.settings.run_id);
                // A handover opens a planning Chat as an ordinary program, which waits idle
                // after its Turn, and so does a step's Chat the person wrote in. The next
                // planning Turn or numbered Prompt starts its own.
                if (planning || number.is_some())
                    && self.unattended.is_none()
                    && self.runtime.is_some()
                    && self.active.is_none()
                    && self.sub_agents.is_empty()
                {
                    self.stop_runtime(StopReason::ExplicitResume).await;
                }
                if (planning || number.is_some())
                    && self.unattended.is_none()
                    && self.runtime.is_none()
                    && self.opening.is_none()
                {
                    // The Chat may already have an idle history subscriber.
                    self.unattended = Some(owner.clone());
                }
                let Some(unattended) = self
                    .unattended
                    .clone()
                    .filter(|current| Arc::ptr_eq(current, &owner))
                else {
                    // The person's session is still busy, so nothing is quitting.
                    let busy = number.is_some()
                        && self.unattended.is_none()
                        && (self.runtime.is_some() || self.opening.is_some());
                    let _ = reply.send(Err(if busy {
                        HostError::Working
                    } else {
                        HostError::Quitting
                    }));
                    return;
                };
                let stop_revision = self.stop_revision;
                let result = async {
                    self.recover_pending_storage().await?;
                    let chat_id = self.chat_id.clone();
                    let run_id = unattended.settings.run_id.clone();
                    self.write_unattended_command(move |core| {
                        let message = if let Some(number) = number {
                            core.save_run_chat_prompt(&chat_id, &run_id, number, &text)
                        } else if ticketd_core::today::is_planning_claim(&run_id) {
                            core.save_planning_prompt(&chat_id, &run_id, &text)
                        } else {
                            core.save_automation_chat_prompt(&chat_id, &run_id, &text)
                        }?;
                        let saved = if number.is_some()
                            && let Some(end) = replay_prompt_end(core, &chat_id, &message)?
                        {
                            SavedPrompt::PreviouslySent(end)
                        } else {
                            SavedPrompt::Queued(Instant::now())
                        };
                        Ok((message, saved))
                    })
                    .await
                }
                .await;
                if let Ok((message, SavedPrompt::Queued(_))) = &result {
                    let _ = unattended.first_message.set(message.id.clone());
                    // The run cannot drain the ordinary queue, even when older input waits.
                    if self.stop_revision == stop_revision
                        && self.active.is_none()
                        && self.can_schedule_saved(message)
                    {
                        let input = self.pending_input(message);
                        self.direct.push_back((input, DirectSend::Auto));
                    }
                }
                let _ = reply.send(result.map(|(_, started)| started));
            }
            Command::Send {
                command_id,
                text,
                mode,
                attachments,
                change,
                note,
                admission,
                reply,
            } => {
                let input = Arc::new(UserInput {
                    command_id,
                    text,
                    attachments,
                    change,
                    note,
                });
                let result = self.send_with_admission(mode, input, admission).await;
                let _ = reply.send(result);
            }
            Command::ScheduleSaved { message_id, reply } => {
                self.saved_reply = Some(message_id);
                let _ = reply.send(Ok(()));
            }
            Command::SendReleased {
                message_id,
                stop_epoch,
                reply,
            } => {
                let _ = reply.send(self.send_released(message_id, stop_epoch).await);
            }
            Command::Stop(reply) => {
                let stopped = if self.shutting_down {
                    Err(HostError::Quitting)
                } else {
                    self.note_stop_for_handover();
                    self.stop_requested(false).await
                };
                let _ = reply.send(stopped);
            }
            Command::StopOrdinary(reply) => {
                let stopped = if self.shutting_down {
                    Err(HostError::Quitting)
                } else if self.unattended.is_some() {
                    Ok(false)
                } else {
                    self.note_stop_for_handover();
                    self.stop_requested(false).await.map(|()| true)
                };
                let _ = reply.send(stopped);
            }
            Command::StopForHandover(reply) => {
                let _ = reply.send(if self.shutting_down {
                    Err(HostError::Quitting)
                } else {
                    self.stop_for_handover().await
                });
            }
            Command::StopInput { message_id, reply } => {
                let _ = reply.send(self.stop_input(message_id).await);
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
            } => match self.prepare_sub_agent_input(native_id, text).await {
                Ok(sub_agents::PreparedSubAgentInput::Ready {
                    handle,
                    request,
                    admission,
                }) => {
                    let done = self.done.clone();
                    tokio::spawn(async move {
                        let sub_agent = request.sub_agent.clone();
                        let submission = request.submission.clone();
                        let generation = request.generation;
                        let outcome = timeout(
                            HARNESS_CALL_TIMEOUT,
                            handle.send_sub_agent_with_admission(request, Some(admission)),
                        )
                        .await
                        .unwrap_or(DispatchOutcome::Written);
                        let _ = done.send(Done::SubAgentDispatched {
                            generation,
                            sub_agent,
                            submission,
                            outcome,
                            reply,
                        });
                    });
                }
                Ok(sub_agents::PreparedSubAgentInput::Stale { request, error }) => {
                    self.reply_after_sub_agent_settlement(
                        &request.sub_agent,
                        &request.submission,
                        ChatSubAgentInputOutcome::NotSent,
                        error,
                        reply,
                    );
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            Command::RecoverStorage(reply) => {
                if self.journal.failure().is_some() {
                    // A check must not restart a queue that was running before the failure.
                    self.queue_start = None;
                }
                let _ = reply.send(self.recover_pending_storage().await);
            }
            Command::ResumeQueue(admission, reply) => {
                let _ = reply.send(self.resume_queue(admission).await);
            }
            Command::ContinueAfterLimit(now, reply) => {
                let _ = reply.send(self.continue_after_limit(now).await);
            }
            Command::ContinueInterrupted { turn_id, reply } => {
                let _ = reply.send(self.continue_interrupted(turn_id).await);
            }
            Command::ScheduleReviewHandoff(reply) => {
                // Unlike a person's immediate send, a review handoff joins the
                // normal queue, including when it has to open a dormant session.
                self.queue_start.get_or_insert(QueueStart::ReviewHandoff);
                self.views.invalidate_live();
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
                let result = self
                    .write_workspace_command(move |core| {
                        core.reorder_queued_message(&chat_id, &expected_order, &order, &sending)
                    })
                    .await;
                let _ = reply.send(result);
            }
            Command::PrepareQueueEdit { message_id, reply } => {
                let draft = self.prepare_queue_edit(message_id.clone()).await;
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
                let _ = reply.send(self.confirm_queue_edit(message_id, transfer_id).await);
            }
            Command::AskConnectorApproval {
                admission,
                approval,
                reply,
            } => {
                self.ask_connector_approval(admission, *approval, reply)
                    .await;
            }
            Command::Respond {
                interaction_id,
                answer,
                reply,
            } => self.respond(interaction_id, answer, reply).await,
            Command::Resume { mode, reply } => self.resume(mode, reply).await,
            Command::Resend { message_id, reply } => {
                let _ = reply.send(self.request_resend(message_id).await);
            }
            Command::Trash(reply) => {
                self.continue_state.cancel();
                let chat = self.chat_id.clone();
                let result = async {
                    let kept = self.close_destination_before_trash().await?;
                    self.write_workspace_command(move |core| core.set_chat_trashed(&chat, true))
                        .await?;
                    let unconfirmed = kept.or(self.stop_runtime(StopReason::Trashed).await);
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
                let result = self.change_requested_setting(setting, value).await;
                self.bump_settings_revision();
                let _ = reply.send(result);
            }
            Command::StartWith(settings) => {
                self.permissions.start_with(settings);
                self.bump_settings_revision();
            }
            Command::PrepareFirstSend { settings, reply } => {
                self.prepare_first_send(settings, reply).await;
            }
            Command::LinksChanged => self.refresh_context(ContextRefreshScope::NextTurn),
            // Views read the Chat again even when no record changed: what they show
            // can depend on the folder too, such as its branch.
            Command::Changed => self.views.invalidate_live(),
            #[cfg(test)]
            Command::StallNextClaimedWrite(stall) => {
                self.journal.before_claimed_write = Some(stall)
            }
            #[cfg(test)]
            Command::BeforeNextNoteWrite(hook) => self.journal.before_note_write = Some(hook),
            Command::HistoryChanged | Command::Shutdown(..) => {}
        }
    }

    /// Saves what this Chat's working copies of Designs hold into their unfinished
    /// versions, off the async threads. With the turn the person stopped, what the Chat
    /// was writing then ends as stopped. `None` when there is nothing to do.
    fn keep_design_copies(&self, stopped: Option<String>) -> Option<tokio::task::JoinHandle<()>> {
        let folder = crate::scratchpad::with_design_copy(&self.chat_id);
        if folder.is_none() && stopped.is_none() {
            return None;
        }
        let open = self.open_workspace.clone();
        let chat_id = self.chat_id.clone();
        Some(tokio::task::spawn_blocking(move || {
            let kept = open().and_then(|mut core| {
                if let Some(folder) = folder {
                    core.take_over_design_copies(&folder);
                }
                stopped.map_or(Ok(()), |turn| core.stop_chat_attempts(&chat_id, &turn))
            });
            if let Err(error) = kept {
                tracing::warn!(
                    error_kind = error.kind().code(),
                    "could not save the working copies"
                );
            }
        }))
    }

    /// Reads the ticketd context again for the live session. Without one there is nothing
    /// to tell: the next session reads the context when it opens.
    fn refresh_context(&mut self, scope: ContextRefreshScope) {
        self.read_context(scope, false);
    }

    /// An Automation has a scratchpad only when its Agent may edit files.
    fn may_use_scratchpad(&self) -> bool {
        self.unattended
            .as_ref()
            .is_none_or(|run| run.settings.tools.edit_files)
    }

    fn read_context(&mut self, scope: ContextRefreshScope, check_withdrawals: bool) {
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
        let Some(request) = self.links.begin_read(scope) else {
            return;
        };
        let (done, chat_id, open) = (
            self.done.clone(),
            self.chat_id.clone(),
            self.open_workspace.clone(),
        );
        let linked_inputs: Vec<_> = if check_withdrawals {
            self.direct
                .iter()
                .filter(|(input, _)| input.requires_link_context)
                .map(|(input, _)| input.id.clone())
                .collect()
        } else {
            Vec::new()
        };
        let may_use_scratchpad = self.may_use_scratchpad();
        tokio::spawn(async move {
            let (silent_link_seq, context, withdrawn) = tokio::task::spawn_blocking(move || {
                let mut scratchpad = None;
                let (silent_link_seq, withdrawn) = match open() {
                    Ok(core) => {
                        if may_use_scratchpad {
                            scratchpad = crate::scratchpad::ensure(&core, &chat_id);
                        }
                        // Capture the causal sequence before asking the CLI for context.
                        let sequence = core.chat_silent_link_change_seq(&chat_id).ok();
                        let withdrawn = if !linked_inputs.is_empty()
                            && let Ok(queued) = core.chat_queue(&chat_id)
                        {
                            linked_inputs
                                .into_iter()
                                .filter(|id| !queued.iter().any(|message| message.id == *id))
                                .collect()
                        } else {
                            Vec::new()
                        };
                        (sequence, withdrawn)
                    }
                    Err(_) => (None, Vec::new()),
                };
                drop(open);
                (
                    silent_link_seq,
                    source(&chat_id, scratchpad.as_deref()),
                    withdrawn,
                )
            })
            .await
            .unwrap_or_else(|error| (None, Err(error.to_string()), Vec::new()));
            let _ = done.send(Done::Context {
                generation,
                request,
                silent_link_seq,
                context,
                withdrawn,
            });
        });
    }

    fn retry_link_context(&mut self) {
        self.read_context(ContextRefreshScope::LinkedInput, true);
    }

    fn request_attach(&mut self, request: AttachRequest) {
        // Flush streamed text into the new view's snapshot and let the existing
        // views catch up before reading it.
        self.record(Vec::new());
        self.publish();
        self.views
            .request_attach(request, self.commands.ordinary.max_capacity());
        self.read_next_attach();
    }

    fn read_next_attach(&mut self) {
        let progress = JournalProgress::new(
            self.journal.accepted_position(),
            &self.journal.confirmation(),
        );
        self.views.read_for_attach(
            progress,
            &self.chat_id,
            &self.open_workspace,
            &self.persistence,
        );
    }

    fn complete_attach(
        &mut self,
        request: Option<AttachRequest>,
        committed: u64,
        result: Result<AttachSnapshot, HostError>,
    ) {
        if let Some(request) = request.filter(|request| !request.reply.is_closed()) {
            let result = self.lifecycle.serving().and_then(|()| {
                if self
                    .lifecycle
                    .serves_workspace_generation(self.workspace_generation)
                {
                    result
                } else {
                    Err(HostError::Restoring)
                }
            });
            let snapshot = match result {
                Ok(AttachSnapshot::Workspace(snapshot)) => {
                    if !self.views.snapshot_is_current(&snapshot, committed) {
                        self.views.retry_attach(request);
                        self.read_next_attach();
                        return;
                    }
                    self.views.remember_snapshot(&snapshot, committed, |id| {
                        self.interactions.contains_key(id) || self.journal.resolution_pending(id)
                    });
                    Ok(*snapshot)
                }
                Ok(AttachSnapshot::Cached { lock_error }) => {
                    if let Some(error) = lock_error
                        && self.runtime.is_none()
                        && !self.saving()
                    {
                        Err(error.into())
                    } else if let Some(snapshot) = self.views.cached_window(request.start) {
                        Ok(snapshot)
                    } else {
                        // The cache disappeared after this read began. Obtain a fresh window.
                        self.views.retry_attach(request);
                        self.read_next_attach();
                        return;
                    }
                }
                Err(error) => Err(error),
            };
            let result = snapshot.map(|mut snapshot| {
                let preview_tool_ids = self
                    .views
                    .overlay(&mut snapshot, self.journal.deferred_batches());
                if !request.load_earlier {
                    self.restore_streaming_responses(&mut snapshot);
                }
                let live = self.live();
                self.views.attach(
                    ChatView {
                        snapshot,
                        live,
                        preview_tool_ids,
                    },
                    self.journal.accepted_position(),
                    self.live_revisions,
                )
            });
            let _ = request.reply.send(result);
        }
        self.read_next_attach();
    }

    #[cfg(test)]
    async fn attach(
        &mut self,
        start: Option<i64>,
        load_earlier: bool,
    ) -> Result<(ChatView, Subscription), HostError> {
        let (reply, mut received) = oneshot::channel();
        self.request_attach(AttachRequest {
            start,
            load_earlier,
            reply,
        });
        loop {
            tokio::select! {
                result = &mut received => return result.map_err(|_| HostError::Quitting)?,
                (request, committed, snapshot) = self.views.next_attach() => {
                    self.complete_attach(request, committed, snapshot);
                }
            }
        }
    }

    fn restore_streaming_responses(&self, snapshot: &mut ticketd_core::ChatSnapshot) {
        if !snapshot.earlier || self.journal.failure().is_some() {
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

    #[cfg(test)]
    async fn send(
        &mut self,
        mode: SendMode,
        input: Arc<UserInput>,
    ) -> Result<ChatInputReceipt, HostError> {
        self.send_with_admission(mode, input, None).await
    }

    async fn send_with_admission(
        &mut self,
        mode: SendMode,
        input: Arc<UserInput>,
        admission: Option<crate::StartAdmission>,
    ) -> Result<ChatInputReceipt, HostError> {
        self.queue_probe_needed = true;
        let stop_revision = self.stop_revision;
        // An already saved edit must return the original receipt even when
        // recovery would reject a new input.
        if input.change.is_some() && input.command_id.is_some() {
            let chat = self.chat_id.clone();
            let replay = input.clone();
            let saved = self
                .read_user_input(move |core| match replay.command_id.as_deref() {
                    Some(command) => core.replay_chat_input_with_change(
                        command,
                        &chat,
                        &replay.text,
                        &replay.attachments,
                        replay.change.as_ref(),
                    ),
                    None => Ok(None),
                })
                .await?;
            if let Some(saved) = saved {
                return Ok(saved);
            }
        }
        self.recover_pending_storage().await?;
        let has_images = input
            .attachments
            .iter()
            .any(ChatAttachmentContent::is_image);
        if !input.attachments.is_empty() {
            let model_changing = self.pending_setting(SettingKey::Model).is_some();
            let mut refusal = self.attachment_refusal(&input.attachments);
            if refusal.is_none()
                && has_images
                && self.images_refused(false)
                && !model_changing
                && (mode == SendMode::Queue
                    || !self.can_steer_input(has_images)
                    || self.linked_input_waits_for_new_turn(input.clone()).await?)
            {
                refusal = Some(Refusal::ImageInputUnsupported);
            }
            if let Some(refusal) = refusal {
                if input.change.is_none() && input.command_id.is_some() {
                    let chat = self.chat_id.clone();
                    let saved = self
                        .read_user_input(move |core| match input.command_id.as_deref() {
                            Some(command) => core.replay_chat_input_replacing(
                                command,
                                &chat,
                                &input.text,
                                &input.attachments,
                                &[],
                            ),
                            None => Ok(None),
                        })
                        .await?;
                    if let Some(saved) = saved {
                        return Ok(saved);
                    }
                }
                return Err(refusal.attachment_error().into());
            }
        }
        let chat = self.chat_id.clone();
        let runtime = self.runtime.as_ref().map(|runtime| runtime.generation);
        // Saved during a hold, the input waits in the Queue even if the hold ends
        // before this returns.
        let held = self.held();
        let auto = mode != SendMode::Queue;
        let (receipt, linked, older) = self
            .write_user_input(move |core| {
                let (receipt, linked) = if let Some(check) = admission {
                    core.save_chat_input_checked(
                        input.command_id.as_deref(),
                        &chat,
                        &input.text,
                        &input.attachments,
                        input.change.as_ref(),
                        check,
                    )?
                } else {
                    core.save_chat_input_with_change(
                        input.command_id.as_deref(),
                        &chat,
                        &input.text,
                        &input.attachments,
                        input.change.as_ref(),
                    )?
                };
                if let Some(note) = &input.note {
                    core.record_chat_message_note(&chat, &receipt.id, note)?;
                }
                let older = auto
                    && receipt.message.as_ref().is_some_and(|message| {
                        Self::older_input_waits(core, &chat, &message.id).unwrap_or(false)
                    });
                Ok((receipt, linked, older))
            })
            .await?;
        if linked {
            self.refresh_context(ContextRefreshScope::LinkedInput);
        }
        if held || self.held() {
            self.continue_state.cancel_unsent();
        } else {
            self.continue_state.cancel();
        }
        if auto
            && !held
            && !self.held()
            && self.stop_revision == stop_revision
            && runtime == self.runtime.as_ref().map(|runtime| runtime.generation)
            && let Some(message) = &receipt.message
        {
            self.discard_held_direct();
            // Use the turn that is live now. A loss during the write leaves
            // the input saved for explicit recovery.
            let steers = mode == SendMode::Auto
                && self.can_steer_input(has_images)
                && !is_slash_command(&message.text);
            self.schedule_saved(message, self.active.is_none() || steers, older);
        }
        Ok(receipt)
    }

    fn discard_held_direct(&mut self) {
        if self.direct_held_after_off {
            self.clear_direct();
            self.resend = None;
        }
    }

    fn can_steer_input(&self, has_images: bool) -> bool {
        self.active.is_some()
            && self.steering().is_some()
            && !(has_images && self.images_refused(true))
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
        self.links.refresh_pending() || self.links.has_pending_delivery()
    }

    /// A new link schedules a refresh. An existing link or the held input's
    /// context requirement only prevents a steer while that context is pending.
    async fn linked_input_waits_for_new_turn(
        &mut self,
        input: Arc<UserInput>,
    ) -> Result<bool, HostError> {
        if input.change.is_none() || self.context.is_none() {
            return Ok(false);
        }
        let pending = self.context_pending();
        let chat_id = self.chat_id.clone();
        self.read_user_input(move |core| {
            let (links, replaces) = match input.change.as_ref() {
                Some(ChatInputChange::Link(links)) => (links.as_slice(), &[][..]),
                Some(ChatInputChange::Edit(edit)) => {
                    (edit.links.as_slice(), edit.replaces.as_slice())
                }
                None => return Ok(false),
            };
            if !links.is_empty() {
                let chat = core.chat(&chat_id)?;
                if pending || links.iter().any(|link| !chat.links.contains(link)) {
                    return Ok(true);
                }
            }
            if pending {
                for original in replaces {
                    if core.chat_input_requires_link_context(&chat_id, original)? {
                        return Ok(true);
                    }
                }
            }
            Ok(false)
        })
        .await
    }

    fn schedule_saved(&mut self, message: &ChatMessage, immediate: bool, older: bool) {
        if immediate && self.can_schedule_saved(message) {
            if self.active.is_none() && older {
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
    async fn schedule_takeover_reply(&mut self) -> bool {
        let Some(saved) = self.saved_reply.clone() else {
            return true;
        };
        let chat_id = self.chat_id.clone();
        let Some(result) = self
            .read_queue_workspace(move |core| {
                let chat = core.chat(&chat_id)?;
                Ok((chat.trashed, chat.queue_paused, core.chat_queue(&chat_id)?))
            })
            .await
        else {
            return false;
        };
        match result {
            Ok((trashed, paused, queue)) => {
                if !trashed
                    && self.active.is_none()
                    && let Some(message) = queue.iter().find(|message| message.id == saved)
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

    async fn resume_queue(
        &mut self,
        admission: Option<crate::StartAdmission>,
    ) -> Result<(), HostError> {
        self.queue_probe_needed = true;
        let stop_revision = self.stop_revision;
        self.recover_pending_storage().await?;
        self.confirm_permission_restart_cleanup().await?;
        if self.runtime.is_some()
            && let Some(ChatProblem::OpenFailed { problem, .. }) = &self.problem
            && problem.kind == crate::ProblemKind::LoginRequired
        {
            return Err(HostError::Harness(problem.clone()));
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
        if self.journal.waiting_for_admission() {
            return Err(HostError::Working);
        }
        if stop_revision != self.stop_revision {
            return Ok(());
        }
        let chat = self.chat_id.clone();
        let superseded = Arc::new(AtomicBool::new(false));
        self.queue_resume_superseded = Some(superseded.clone());
        let check = superseded.clone();
        let result = self
            .write_workspace_command(move |core| {
                let current = || !check.load(Ordering::SeqCst);
                match admission {
                    Some(admit) => core.resume_chat_queue_checked(&chat, current, admit),
                    None => core.resume_chat_queue_if(&chat, current),
                }
            })
            .await;
        self.queue_resume_superseded = None;
        result?;
        self.prepared_queue_edits.clear();
        if superseded.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.direct_held_after_off = false;
        self.stop_pause_epoch = self.accepted_stop_epoch;
        // The person asked for the queue to run: it opens a session when none is live.
        self.queue_start = Some(QueueStart::Person);
        if matches!(self.problem, Some(ChatProblem::DispatchRefused { .. })) {
            self.problem = None;
        }
        Ok(())
    }

    async fn continue_after_limit(&mut self, now: SystemTime) -> Result<(), HostError> {
        self.queue_probe_needed = true;
        if self.shutting_down || self.unattended.is_some() || self.lifecycle.serving().is_err() {
            return Ok(());
        }
        let epoch = self.lifecycle.advice_stops().epoch(&self.chat_id);
        self.recover_pending_storage().await?;
        if self.journal.stop_pause_pending() || (self.saving() && self.queue_paused) {
            let _ = self.wait_for_save_bounded().await;
        }
        let chat_id = self.chat_id.clone();
        let (chat, queue) = self
            .read_workspace_command(move |core| {
                let chat = core.chat(&chat_id)?;
                let queue = core.chat_queue(&chat_id)?;
                Ok((chat, queue))
            })
            .await?;
        // Taken here and nowhere else, so that what can't run it now still has it.
        let chat_id = self.chat_id.clone();
        let taken = self
            .write_workspace_command(move |core| {
                core.take_due_chat_continue_at(&chat_id, now.into())
            })
            .await?;
        if !taken
            || chat.trashed
            || self.active.is_some()
            || self.dispatching.is_some()
            || self.unconfirmed_start.is_some()
            || self.continue_state.sent
        {
            return Ok(());
        }
        if queue.iter().any(|message| !message.editing) {
            if chat.queue_paused {
                let chat_id = self.chat_id.clone();
                let superseded = Arc::new(AtomicBool::new(false));
                self.queue_resume_superseded = Some(superseded.clone());
                let check = superseded.clone();
                let result = self
                    .write_workspace_command(move |core| {
                        core.resume_chat_queue_if(&chat_id, || !check.load(Ordering::SeqCst))
                    })
                    .await;
                self.queue_resume_superseded = None;
                result?;
                if superseded.load(Ordering::SeqCst) {
                    return Ok(());
                }
            }
            self.continue_state.prompt_epoch = None;
            self.continue_state.origin_pending = true;
            self.queue_start = Some(QueueStart::Person);
        } else {
            self.forget_last_session_failure();
            self.continue_state.prompt_epoch = Some(epoch);
            self.continue_state.origin_pending = true;
        }
        self.direct_held_after_off = false;
        self.stop_pause_epoch = self.accepted_stop_epoch;
        self.views.invalidate_live();
        Ok(())
    }

    async fn continue_interrupted(&mut self, turn_id: String) -> Result<(), HostError> {
        self.lifecycle.serving()?;
        self.queue_probe_needed = true;
        let epoch = self.lifecycle.advice_stops().epoch(&self.chat_id);
        if self.shutting_down || self.unattended.is_some() {
            return Err(HostError::Working);
        }
        self.recover_pending_storage().await?;
        if self.continue_state.prompt_epoch.is_some() || self.continue_state.sent {
            return Ok(());
        }
        if self.active.is_some() || self.dispatching.is_some() || self.unconfirmed_start.is_some() {
            return Err(HostError::Working);
        }
        let chat_id = self.chat_id.clone();
        let can_continue = self
            .read_workspace_command(move |core| {
                let chat = core.chat(&chat_id)?;
                let current = core.chat_latest_turn(&chat_id)?;
                let since = core.chat_program_position(&chat_id)?;
                let Some(turn) = current.filter(|turn| {
                    !chat.archived
                        && !chat.trashed
                        && turn.id == turn_id
                        && turn.position > chat.attention_dismissed_through.max(since)
                }) else {
                    return Ok(false);
                };
                Ok(match TurnEnding::of(&turn) {
                    Some(ending) if ending.can_continue() => true,
                    // A request from a Design is one the person can take up again.
                    Some(TurnEnding::StoppedByPerson) => {
                        core.chat_turn_serves_a_design(&chat_id, &turn.id)?
                    }
                    _ => false,
                })
            })
            .await?;
        if !can_continue {
            return Err(Error::Chat("This turn no longer needs to continue.".into()).into());
        }
        self.forget_last_session_failure();
        self.continue_state.prompt_epoch = Some(epoch);
        self.continue_state.origin_pending = true;
        self.direct_held_after_off = false;
        self.stop_pause_epoch = self.accepted_stop_epoch;
        self.views.invalidate_live();
        Ok(())
    }

    /// A Continue is a new try, so what ended the last session no longer counts.
    fn forget_last_session_failure(&mut self) {
        let session_gone = self.runtime.is_none();
        if match &self.problem {
            Some(ChatProblem::RuntimeLost { .. } | ChatProblem::OpenFailed { .. }) => session_gone,
            Some(ChatProblem::DispatchRefused { .. }) => true,
            Some(ChatProblem::StorageFailed { .. } | ChatProblem::CleanupUnconfirmed { .. })
            | None => false,
        } {
            self.problem = None;
        }
    }

    fn continue_prompt_if_due(&mut self, chat: &Chat) -> bool {
        let Some(epoch) = self.continue_state.prompt_epoch else {
            return false;
        };
        // A hold may be a `begin` that is still being saved and may be refused.
        if chat.trashed
            || self.held()
            || self.unattended.is_some()
            || self.shutting_down
            || self.active.is_some()
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some()
            || self.stop.is_some()
            || !self.direct.is_empty()
            || self.resend.is_some()
            || self.continue_state.sent
            || !self.commands.ordinary.is_empty()
            || !self.commands.control.is_empty()
        {
            return false;
        }
        if self.problem.is_some() {
            self.continue_failed("the session could not open");
            return true;
        }
        let Some(runtime) = &self.runtime else {
            let (session, origin, preamble) = native_session(chat);
            self.open(chat, session, origin, preamble, None);
            return true;
        };
        if runtime.execution_folder != chat.execution_folder {
            return false;
        }
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        let Some(admission) = crate::advice::ChatPromptAdmission::register(
            &self.lifecycle,
            &self.chat_id,
            None,
            true,
            runtime.session.as_ref().map(|session| session.secret),
            Some(epoch),
        ) else {
            self.continue_state.cancel();
            return true;
        };
        self.chat_admission = Some(admission.clone());
        self.continue_state.prompt_epoch = None;
        self.continue_state.sent = true;
        self.continue_state.held_while_sent = false;
        self.continue_state.count += 1;
        let attempt = format!("continue-{}", self.continue_state.count);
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
            text: "Continue where you left off.".to_owned(),
            attachments: Vec::new(),
            context: Vec::new(),
        };
        let done = self.done.clone();
        tokio::spawn(async move {
            let attempt_id = submission.submission.0.clone();
            let outcome = timeout(
                HARNESS_CALL_TIMEOUT,
                handle.submit_with_admission(submission, Some(PromptAdmission::Chat(admission))),
            )
            .await
            .ok();
            let _ = done.send(Done::Dispatched {
                attempt_id,
                outcome,
            });
        });
        true
    }

    fn continue_failed(&mut self, detail: &str) {
        self.continue_state.cancel();
        self.notice(format!("ticketd could not continue this Chat: {detail}"));
    }

    fn on_continue_dispatched(&mut self, attempt: String, current: bool, outcome: DispatchOutcome) {
        match outcome {
            // Nothing went out. A hold that has since begun for good ends the prompt;
            // before that, its `begin` may still be refused.
            DispatchOutcome::NotSent(Refusal::Held) => {
                if self.continue_state.sent && !(self.continue_state.held_while_sent && self.held())
                {
                    self.continue_state.sent = false;
                    self.continue_state.prompt_epoch =
                        Some(self.lifecycle.advice_stops().epoch(&self.chat_id));
                } else {
                    self.continue_state.cancel();
                }
            }
            DispatchOutcome::NotSent(refusal) => self.continue_failed(refusal.reason()),
            DispatchOutcome::Rejected { reason } => self.continue_failed(&reason),
            DispatchOutcome::Written => {
                if current && self.active.is_none() && self.continue_state.sent {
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
            DispatchOutcome::UnknownAfterLoss => self.continue_state.cancel(),
        }
    }

    fn supersede_queue_resume(&self) {
        if let Some(superseded) = &self.queue_resume_superseded {
            superseded.store(true, Ordering::SeqCst);
        }
    }

    /// Sends one queued input now: it steers the turn in progress or starts one. Only
    /// that input goes; a paused queue stays paused. Refused while a turn runs that
    /// cannot be steered, since the input could only wait in the queue where it is.
    async fn send_queued_now(&mut self, message_id: String) -> Result<(), HostError> {
        self.queue_probe_needed = true;
        let stop_revision = self.stop_revision;
        if let Some(detail) = self.journal.failure() {
            return Err(HostError::StorageFailed(detail.clone()));
        }
        if self.active.is_some() && self.steering().is_none() {
            return Err(HostError::Working);
        }
        let chat = self.chat_id.clone();
        let queued = self
            .read_workspace_command(move |core| core.chat_queue(&chat))
            .await?
            .into_iter()
            .find(|message| message.id == message_id && !message.editing)
            .ok_or_else(|| Error::Chat("this input is not in the queue".to_owned()))?;
        if self.stop_revision != stop_revision || self.lifecycle.serving().is_err() {
            return Ok(());
        }
        if self.active.is_some() && self.steering().is_none() {
            return Err(HostError::Working);
        }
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
                self.discard_held_direct();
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
        if self.stop_revision != stop_revision || self.lifecycle.serving().is_err() {
            return Ok(());
        }
        self.discard_held_direct();
        self.prepared_queue_edits.remove(&message_id);
        self.continue_state.cancel();
        self.clear_continue_at_if_set().await;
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

    async fn prepare_queue_edit(
        &mut self,
        message_id: String,
    ) -> Result<(String, Vec<ChatAttachmentContent>), HostError> {
        if self.is_sending(&message_id) {
            return Err(HostError::Working);
        }
        let chat = self.chat_id.clone();
        self.read_workspace_command(move |core| {
            core.read(|core| {
                let message = core
                    .chat_queue(&chat)?
                    .into_iter()
                    .chain(
                        core.chat_held_messages(&chat)?
                            .into_iter()
                            .map(|held| held.message),
                    )
                    .find(|message| message.id == message_id)
                    .ok_or_else(|| Error::Chat("this input is not in the queue".to_owned()))?;
                let attachments = core.chat_message_attachment_contents(&chat, &message_id)?;
                Ok((message.text, attachments))
            })
        })
        .await
    }

    async fn confirm_queue_edit(
        &mut self,
        message_id: String,
        transfer_id: String,
    ) -> Result<bool, HostError> {
        self.queue_probe_needed = true;
        if self.is_sending(&message_id) {
            return Ok(false);
        }
        let chat = self.chat_id.clone();
        let edited = message_id.clone();
        let held = self
            .write_workspace_command(move |core| {
                core.confirm_chat_queue_edit(&chat, &edited, &transfer_id)
            })
            .await?;
        self.prepared_queue_edits.remove(&message_id);
        Ok(held)
    }

    /// Whether the queue, not paused, holds input saved before `message_id`.
    fn older_input_waits(
        core: &ticketd_core::Workspace,
        chat: &str,
        message_id: &str,
    ) -> Result<bool, Error> {
        Ok(!core.chat(chat)?.queue_paused
            && core
                .chat_queue(chat)?
                .iter()
                .find(|message| !message.editing)
                .is_some_and(|first| first.id != message_id))
    }

    /// Whether Stop finds the Chat working at rest: no turn, no input on its way, no
    /// session opening and nothing unsent in its queue. The remaining work is with
    /// sub-agents, a wake, or a previous Stop's cleanup.
    fn may_be_working_at_rest(&self) -> bool {
        (!self.sub_agents.is_empty()
            || !self.background_tasks.is_empty()
            || self.has_pending_sub_agent_start()
            || self.lifecycle.has_retired_permission_runtime(&self.chat_id)
            || self.sub_agents.wake_scheduled()
            || self.sub_agents.grace_deadline().is_some())
            && self.active.is_none()
            && self.unconfirmed_start.is_none()
            && self.dispatching.is_none()
            && self.opening.is_none()
            && self.direct.is_empty()
            && self.resend.is_none()
    }

    async fn stop_finds_it_working_at_rest(&mut self) -> bool {
        if !self.may_be_working_at_rest() {
            return false;
        }
        let chat = self.chat_id.clone();
        let empty = self
            .read_queue_workspace(move |core| Ok(core.chat_queue(&chat)?.is_empty()))
            .await;
        // A changed runtime or an unreadable queue does not justify leaving it unpaused.
        matches!(empty, Some(Ok(true))) && self.may_be_working_at_rest()
    }

    async fn stop_requested(&mut self, write_in_progress: bool) -> Result<(), HostError> {
        self.processed_stop_epoch = self.lifecycle.advice_stops().epoch(&self.chat_id);
        self.expire_part_questions();
        self.continue_state.cancel();
        self.clear_continue_at_if_set().await;
        // A claimed write may add input after an otherwise empty queue is inspected.
        let pause_queue = write_in_progress || !self.stop_finds_it_working_at_rest().await;
        let wait_for_pause = pause_queue && !self.journal.waiting_for_admission();
        let paused = self.request_stop(pause_queue);
        let stopped = self.stop_sub_agents_or_pending_start().await;
        if paused.is_ok()
            && wait_for_pause
            && self.admission_running()
            && let Ok(attempted) = timeout(CLOSE_TIMEOUT, self.wait_for_admission_attempt()).await
        {
            attempted?;
        }
        paused.and(stopped)
    }

    /// Stop pauses the queue first, so nothing unsent is dispatched whatever the
    /// harness then does, and keeps all unsent input. Where only sub-agents work there is
    /// nothing to hold back, and the pause would outlive the Stop: with no turn to end, no
    /// later wake or message would be dispatched, and the Chat would read as working.
    fn request_stop(&mut self, pause_queue: bool) -> Result<(), HostError> {
        self.end_opening(HandoverWait::Stopped, None);
        self.handover.leaves_helpers = false;
        self.fence_queue_dispatch();
        let paused = if pause_queue {
            self.stage_stop_pause()
        } else {
            Ok(())
        };
        // Nothing is to be told to the main agent after a Stop.
        self.sub_agents.drop_finished();
        // Nor what an input on its way carries: it is not told if that input is rejected.
        if let Some(dispatch) = self.dispatching.as_mut() {
            dispatch.finished.clear();
        }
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

    /// The requests a sub-agent asked that nobody answered end with it: the harness says
    /// so when it can, and this covers the one that does not. `None` is every sub-agent's.
    /// Returns what to record.
    fn withdraw_asked_by(&mut self, native: Option<&str>) -> Vec<ChatObservation> {
        let gone: Vec<String> = self
            .interactions
            .iter()
            .filter(|(_, live)| live.from.is_harness())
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

    /// The person decided to send input again although its first delivery is uncertain.
    /// Only that input is dispatched, as a new submission: the queue is paused first, so
    /// nothing else follows it until the person resumes the queue.
    async fn request_resend(&mut self, message_id: String) -> Result<(), HostError> {
        self.queue_probe_needed = true;
        let stop_revision = self.stop_revision;
        if let Some(detail) = self.journal.failure() {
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
        let lookup_chat = chat.clone();
        let lookup_message = message_id.clone();
        let linked_context = self.context.is_some();
        let requires_link_context = self
            .read_workspace_command(move |core| {
                if core.chat(&lookup_chat)?.trashed {
                    return Err(Error::ChatTrashed(lookup_chat));
                }
                core.require_not_held_chat_input(&lookup_message)?;
                Ok(linked_context
                    && core.chat_input_requires_link_context(&lookup_chat, &lookup_message)?)
            })
            .await?;
        self.confirm_permission_restart_cleanup().await?;
        if self.active.is_some() || self.unconfirmed_start.is_some() {
            return Err(HostError::Working);
        }
        if self.stop_revision != stop_revision {
            return Ok(());
        }
        self.write_workspace_command(move |core| core.set_chat_queue_paused(&chat, true))
            .await?;
        if self.stop_revision != stop_revision {
            return Ok(());
        }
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
        if is_continue_attempt(&attempt_id) {
            self.continue_failed("the harness did not confirm receiving it in time");
            return;
        }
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

    // The supervisor serializes withdrawal with dispatch. A repeated discussion
    // Stop can arrive after a sibling has started its own Turn in this Chat.
    async fn stop_input(&mut self, message_id: String) -> Result<(), HostError> {
        let chat = self.chat_id.clone();
        let id = message_id.clone();
        let attempt = self
            .write_workspace_command(move |core| {
                let Some(ChatItem::Message(mut message)) = core.chat_history_item(&chat, &id)?
                else {
                    return Ok(None);
                };
                if message.queued {
                    core.withdraw_chat_input(&chat, &id)?;
                    return Ok(None);
                }
                Ok(message.attempts.pop())
            })
            .await?;
        self.direct.retain(|(input, _)| input.id != message_id);
        self.views.invalidate_live();
        if let Some(attempt) = attempt
            && (self
                .active
                .as_ref()
                .is_some_and(|turn| match &attempt.turn_id {
                    Some(id) => id == &turn.turn_id,
                    None => !turn.by_itself && turn.start_attempt.as_ref() == Some(&attempt.id),
                })
                || self
                    .dispatching
                    .as_ref()
                    .is_some_and(|sending| sending.attempt == attempt.id)
                || self.unconfirmed_start.as_ref() == Some(&attempt.id))
        {
            self.stop_requested(false).await?;
        }
        Ok(())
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
            self.recover_storage().await?;
            self.confirm_permission_restart_cleanup().await?;
            // A start that just failed may still be saving its pause.
            if self.saving() {
                self.wait_for_save_bounded().await?;
            }
            self.chat_for_resume().await
        }
        .await;
        let chat = match ready {
            Ok(chat) => chat,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        // Codex can identify a thread before saving any native history. A
        // first-send retry can start over if no input or turn was recorded.
        let retry_empty_session =
            if chat.native_session_id.is_some() && !self.permissions.restart_pending() {
                let chat_id = chat.id.clone();
                match self
                    .read_workspace_within(QUEUE_READ_TIMEOUT, move |core| {
                        Ok(core.chat_first_input_text(&chat_id)?.is_none()
                            && core.chat_latest_turn(&chat_id)?.is_none())
                    })
                    .await
                {
                    Some(result) => result.unwrap_or(false),
                    None => {
                        let error = self.lifecycle.serving().err().unwrap_or(HostError::Working);
                        let _ = reply.send(Err(error));
                        return;
                    }
                }
            } else {
                false
            };
        self.permissions.start_with(settings);
        let (session, origin, preamble) = if retry_empty_session {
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
        if mode == ResumeMode::NativeIfIdle {
            let live = self.live();
            if live.activity != Activity::Idle || live.background_tasks > 0 {
                let _ = reply.send(Err(HostError::Working));
                return;
            }
        }
        if let Err(error) = self.chat_for_resume().await {
            let error = if matches!(error, HostError::Working)
                && self.lifecycle.has_pending_open_cleanup(&self.chat_id)
            {
                HostError::PermissionRestartCleanupUnconfirmed
            } else {
                error
            };
            let _ = reply.send(Err(error));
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
        if let Err(error) = self.recover_storage().await {
            let _ = reply.send(Err(error));
            return;
        }
        if let Err(error) = self.confirm_permission_restart_cleanup().await {
            let _ = reply.send(Err(error));
            return;
        }
        // The hold can have landed during the waits above: keep the program.
        if let Err(error) = self.require_unheld() {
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
        if let Some(error) = self.journal.failure() {
            let _ = reply.send(Err(HostError::StorageFailed(error.clone())));
            return;
        }
        // Another Workspace connection can change or trash the Chat during cleanup.
        let chat = match self.chat_for_resume().await {
            Ok(chat) => chat,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        let (session, origin, preamble) = match mode {
            ResumeMode::FreshSession { history } => (
                SessionStart::New,
                ChatSessionOrigin::FreshSession,
                Some(history).filter(|history| !history.trim().is_empty()),
            ),
            ResumeMode::Native | ResumeMode::NativeIfIdle => native_session(&chat),
        };
        self.open(&chat, session, origin, preamble, Some(reply));
    }

    async fn chat_for_resume(&mut self) -> Result<Chat, HostError> {
        let chat_id = self.chat_id.clone();
        let result = self
            .read_workspace_command(move |core| core.chat(&chat_id))
            .await;
        self.lifecycle.serving()?;
        if self.workspace_generation != self.lifecycle.workspace_generation() {
            return Err(HostError::Working);
        }
        let chat = result?;
        if chat.trashed {
            return Err(Error::ChatTrashed(chat.id).into());
        }
        Ok(chat)
    }

    fn native_history_only(&self) -> bool {
        self.adapter.as_ref().is_some_and(|adapter| {
            adapter.harness().resume == ticketd_core::harnesses::ResumePolicy::NativeOnly
        })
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
        self.queue_probe_needed = true;
        let readiness = self.lifecycle.serving().and_then(|()| {
            if !self.opening_waits() {
                self.require_unheld()?;
            }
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
        if self.permissions.restart_pending()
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
        if self.journal.waiting_for_admission() {
            if let Some(reply) = reply {
                let _ = reply.send(Err(HostError::Working));
            } else if self.permissions.restart_pending() {
                self.permissions.retry_reopen();
            }
            return;
        }
        // A supervisor only ever opens the Harness it was made for.
        let Some(adapter) = self
            .adapter
            .clone()
            .filter(|adapter| adapter.harness().key.as_str() == chat.harness)
        else {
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
        let source = self.context.clone();
        let find_cli = self.find_cli;
        let generation = RuntimeGeneration(NEXT_RUNTIME_GENERATION.fetch_add(1, Ordering::Relaxed));
        let native_session = match &session {
            SessionStart::Resume(id) => Some(id.clone()),
            SessionStart::New | SessionStart::Branch { .. } => None,
        };
        let mut request = OpenRequest {
            secret: None,
            generation,
            chat_id: chat.id.clone(),
            codex_account: chat.codex_account.clone(),
            working_directory: PathBuf::from(&chat.execution_folder),
            // The person's picks for this session, new or resumed; what the Chat ran
            // with before is in `recorded_settings`.
            settings: self.permissions.start_picks(),
            session,
            recorded_settings: self.permissions.recorded().cloned(),
            unattended: self.unattended.as_ref().map(|run| run.settings.clone()),
            ticketd_cli: None,
            taken_over: false,
            isolate_memory: false,
            scratchpad: None,
            design_tool: false,
            draft_only: false,
        };
        let handover_opening = self.handover.opening.is_some();
        let approved_account = self
            .handover
            .opening
            .as_ref()
            .and_then(|opening| opening.approved_account.clone());
        let may_use_scratchpad = self.may_use_scratchpad();
        let start_claimed = Arc::new(AtomicBool::new(false));
        let worker_start = start_claimed.clone();
        let (done, chat_id) = (self.done.clone(), chat.id.clone());
        let open_done = self.open_done.clone();
        let chat_span = self.span.clone();
        let lifecycle = self.lifecycle.clone();
        let workspace_generation = self.workspace_generation;
        let open_workspace = self.open_workspace.clone();
        let admission_chat = chat.clone();
        let request_harness = chat.harness.clone();
        let worker = tokio::spawn(
            async move {
                let ordinary_chat = request.unattended.is_none();
                let admission_fut = tokio::task::spawn_blocking(move || {
                    let mut workspace = open_workspace()?;
                    let planning = workspace.is_today_planning_chat(&admission_chat.id)?;
                    // The opening of a handover is a planning Turn the person asked for.
                    if planning
                        && ordinary_chat
                        && workspace
                            .handover_planning_turn(&admission_chat.id)?
                            .is_none()
                        && (admission_chat.harness != "antigravity"
                            || workspace
                                .working_planning_turn(&admission_chat.id)?
                                .is_none())
                    {
                        return Err(Error::InvalidToday(
                            "Send a planning message from Today".into(),
                        ));
                    }
                    workspace.prepare_chat_execution_folder(&admission_chat)?;
                    let (folder, worktree_use) = workspace.admit_managed_worktree_runtime(
                        Path::new(&admission_chat.execution_folder),
                    )?;
                    // Compare the saved sequence when a native session resumes.
                    let silent_link_seq = workspace
                        .chat_silent_link_change_seq(&admission_chat.id)
                        .ok();
                    // If a person took over a run, the next session uses their own settings.
                    let taken_over = ordinary_chat
                        && workspace
                            .chat_ran_an_automation_agent(&admission_chat.id)
                            .unwrap_or(true);
                    // A template builder's Chat gets the ticketd command line and
                    // nothing else (ADR 0119): no Design tool and no scratchpad.
                    let draft_only = workspace.is_template_builder_chat(&admission_chat.id)?;
                    // An adviser may look at a Design and never saves one.
                    let design_tool = ordinary_chat
                        && !draft_only
                        && workspace.advice_lead_chat(&admission_chat.id)?.is_none();
                    let participant = workspace.chat_participant(&admission_chat.id)?;
                    let saved_agent =
                        workspace.chat_session_agent(&admission_chat.id, participant.as_deref())?;
                    // A participant's session is told the records again: the latest
                    // context record may belong to another session of this Chat.
                    let previous_context = (origin == ChatSessionOrigin::NativeResume)
                        .then(|| {
                            workspace
                                .chat_session_context_record(
                                    &admission_chat.id,
                                    participant.as_deref(),
                                    CONTEXT_RECORD_NAME,
                                )
                                .ok()
                                .flatten()
                        })
                        .flatten();
                    let task_runs = workspace
                        .chat_background_task_runs(&admission_chat.id)
                        .unwrap_or_default();
                    let marks = workspace.chat_program_marks(&admission_chat.id)?;
                    // A failed first start keeps its picks, but a handoff opens with the destination's.
                    let unused = if handover_opening {
                        Default::default()
                    } else {
                        workspace
                            .chat_unused_start_picks(&admission_chat.id)
                            .unwrap_or_default()
                    };
                    // After a restart the folder may hold work nobody saved yet.
                    crate::scratchpad::keep_work(&mut workspace, &admission_chat.id);
                    crate::scratchpad::sweep(&workspace);
                    let scratchpad = (may_use_scratchpad && !draft_only)
                        .then(|| crate::scratchpad::ensure(&workspace, &admission_chat.id))
                        .flatten();
                    Ok((
                        marks,
                        folder,
                        worktree_use,
                        silent_link_seq,
                        taken_over,
                        planning,
                        previous_context,
                        participant,
                        saved_agent,
                        task_runs,
                        scratchpad,
                        unused,
                        design_tool,
                        draft_only,
                    ))
                });
                let cli_fut = tokio::task::spawn_blocking(find_cli);
                let (admission, ticketd_cli) = tokio::join!(admission_fut, cli_fut);
                let admission = admission
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map_err(|error| error.to_string()));
                let (
                    marks,
                    folder,
                    worker_use,
                    silent_link_seq,
                    taken_over,
                    planning,
                    previous_context,
                    participant,
                    saved_agent,
                    task_runs,
                    scratchpad,
                    unused,
                    design_tool,
                    draft_only,
                ) = match admission {
                    Ok(admission) => admission,
                    Err(message) => {
                        let (accepted, _) = oneshot::channel();
                        let _ = open_done.send(FinishedOpen {
                            generation,
                            session: None,
                            result: Err(Problem {
                                kind: crate::ProblemKind::Other,
                                message,
                                detail: None,
                                resets_at: None,
                            }),
                            accepted,
                            context: Ok(None),
                            previous_context: None,
                            participant: None,
                            task_runs: HashMap::new(),
                            worktree_use: None,
                            silent_link_seq: None,
                        });
                        return;
                    }
                };
                // Reading the context runs the CLI and can take seconds: off the async threads,
                // after admission locks in the execution folder and before claiming the harness start.
                request.scratchpad = scratchpad.clone();
                if ordinary_chat {
                    let settings = &mut request.settings;
                    if settings.model.is_none() && !settings.forget_recorded_model {
                        settings.model = unused.model;
                        settings.effort = settings.effort.take().or(unused.effort);
                    }
                    // A permission chosen since creation is in the Chat's record.
                    if request.recorded_settings.is_none() {
                        settings.permission = settings.permission.take().or(unused.permission);
                    }
                }
                request.design_tool = design_tool;
                request.draft_only = draft_only;
                let context = match source {
                    Some(source) => {
                        tokio::task::spawn_blocking(move || source(&chat_id, scratchpad.as_deref()))
                            .await
                            .unwrap_or_else(|error| Err(error.to_string()))
                    }
                    None => Ok(None),
                };
                request.working_directory = folder;
                request.taken_over = taken_over;
                if planning && ordinary_chat {
                    request.settings.permission =
                        ticketd_core::harnesses::descriptor(request_harness.as_str())
                            .and_then(ticketd_core::harnesses::HarnessDescriptor::asking_permission)
                            .map(str::to_owned);
                    request.recorded_settings = None;
                }
                request.ticketd_cli = ticketd_cli.ok().flatten();
                // A participant keeps its own saved facts, so its session stays out
                // of the memory the Harness shares across sessions.
                request.isolate_memory = participant.is_some();
                if !lifecycle.serves_workspace_generation(workspace_generation)
                    || worker_start.swap(true, Ordering::SeqCst)
                {
                    return;
                }
                let open_chat_id = request.chat_id.clone();
                let unattended = request.unattended.as_ref();
                let session = lifecycle.sessions.register(
                    &lifecycle,
                    workspace_generation,
                    crate::CallerIdentity {
                        chat_id: open_chat_id.clone(),
                        participant_id: participant.clone(),
                        run_id: unattended.map(|run| run.run_id.clone()),
                        agent_id: unattended.map_or(saved_agent, |run| run.agent.clone()),
                    },
                );
                request.secret = session.as_ref().map(|session| session.secret);
                let opening = crate::handover::account::OPENING_ACCOUNT
                    .scope(approved_account, adapter.open(request));
                let opening = crate::stdio::OPENING_WORKTREE.scope(worker_use.clone(), opening);
                let result = crate::stdio::OPENING_CHAT_MARKS.scope(marks, opening).await;
                let session = if result.is_ok() { session } else { None };
                let context = if result.is_ok() { context } else { Ok(None) };
                let (accepted, received) = oneshot::channel();
                let runtime = result.as_ref().ok().map(|opened| opened.runtime.clone());
                let _ = open_done.send(FinishedOpen {
                    generation,
                    session,
                    result,
                    accepted,
                    context,
                    previous_context,
                    participant,
                    task_runs,
                    worktree_use: worker_use.clone(),
                    silent_link_seq,
                });
                // The old worker may have timed out waiting for this open. Close a
                // late process before allowing a replacement worker to start.
                if received.await.is_err() {
                    if let Some(runtime) = runtime
                        && bounded_close(runtime.as_ref()).await.is_some()
                    {
                        lifecycle.retire_runtime(&open_chat_id, runtime, true, worker_use);
                    }
                    lifecycle.release_pending_open_cleanup(&open_chat_id);
                    let _ = done.send(Done::OpenCleanupComplete);
                }
            }
            .instrument(chat_span),
        );
        self.opening = Some(Opening {
            deadline: Instant::now() + HARNESS_CALL_TIMEOUT,
            generation,
            execution_folder: chat.execution_folder.clone(),
            origin,
            native_session,
            preamble,
            reply,
            context_changed: None,
            start_claimed,
            worker,
        });
    }

    async fn finish_unattended_shutdown(&mut self, why: StopReason) -> bool {
        let Some(unattended) = self.unattended.take() else {
            return true;
        };
        // On can open a replacement as soon as Off returns. Set the run's input
        // aside before handing the Chat back, and tell the waiter why it stopped.
        let settled = if let Some(message_id) = unattended.first_message.get().cloned() {
            self.views.history_changed();
            let chat_id = self.chat_id.clone();
            let open = self.open_workspace.clone();
            let deadline = Instant::now() + CLOSE_TIMEOUT;
            let mut worker = tokio::task::spawn_blocking(move || {
                let mut workspace = open().map_err(HostError::Core)?;
                if Instant::now() >= deadline {
                    return Err(HostError::Working);
                }
                workspace
                    .try_chat_write(|workspace| {
                        set_aside_first_message(workspace, &chat_id, &message_id, why)
                    })
                    .map_err(HostError::Core)
            });
            match timeout_at(deadline, &mut worker).await {
                Ok(result) => matches!(result, Ok(Ok(()))),
                Err(_) => {
                    // A started checkout may return later. It checks the deadline
                    // before mutating, and the Prompt cannot enter ordinary dispatch.
                    worker.abort();
                    false
                }
            }
        } else {
            true
        };
        unattended.turned_off.send_replace(true);
        settled
    }

    /// Stops the owned runtime with bounded cleanup and records that contact ended.
    /// Returns why cleanup could not be confirmed, if it could not.
    async fn stop_runtime(&mut self, why: StopReason) -> Option<String> {
        if matches!(
            why,
            StopReason::Quit | StopReason::Trashed | StopReason::TurnedOff | StopReason::Restore
        ) {
            self.expire_part_questions();
        }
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
                Some(opened) = self.finished_open.recv() => self.on_opened(opened).await,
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
        let Some(runtime) = &mut self.runtime else {
            let _ = self.settle_runtime_loss();
            return None;
        };
        drop(runtime.session.take());
        let (handle, generation, worktree_use) = (
            runtime.handle.clone(),
            runtime.generation,
            runtime.worktree_use.clone(),
        );
        if self.sub_agents.person_stopping().is_some() {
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
            let by = if self.sub_agents.person_stopping().is_some() {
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
            // Trash requests Stop before its Workspace write. Whether the write
            // succeeded or failed, let that interrupt finish instead of sending two.
            let interrupted = matches!(why, StopReason::Trashed | StopReason::StorageFailed)
                && matches!(
                    self.stop,
                    Some(StopState::Requested | StopState::Acknowledged)
                );
            if interrupted
                || self
                    .drive(timeout(CLOSE_TIMEOUT, handle.interrupt(request)))
                    .await
                    == Ok(InterruptOutcome::Acknowledged)
            {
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
            let by = if self.sub_agents.person_stopping().is_some() {
                background_tasks::TaskStop::Person
            } else {
                background_tasks::TaskStop::Ticketd(why.marker())
            };
            let tasks = self.stop_requests_for(None, by);
            self.send_task_stops(tasks).await;
        }
        let permission_restart =
            why == StopReason::ExplicitResume && self.permissions.restart_pending();
        // Losing the event stream, even while this waited for the interrupt, does not
        // prove that the process exited: the retained handle is always closed.
        let unconfirmed = self.drive(bounded_close(handle.as_ref())).await;
        self.keep_unanswered_permission();
        self.runtime = None;
        self.bump_all_live_revisions();
        // Recorded as stopped only when the harness is known to have exited. Otherwise
        // what still ran is left for the loss below to record as lost contact: nothing
        // says whether it runs.
        let ending = match (self.sub_agents.person_stopping(), &unconfirmed) {
            (Some(_), None) => TurnEnding::StoppedByPerson,
            (Some(_), Some(reason)) => TurnEnding::ContactLost(Some(reason.clone())),
            (None, _) => TurnEnding::StoppedByTicketd(why),
        };
        if unconfirmed.is_none() {
            self.end_tasks_by_ticketd(why, self.sub_agents.person_stopping().is_some());
            self.end_sub_agents_by_ticketd(why);
        }
        self.runtime_gone(ending, false);
        if let Some(reason) = &unconfirmed {
            let retired = retain_on_unconfirmed
                || permission_restart
                || why == StopReason::Restore
                || self.pending_shutdown.is_some()
                || self.sub_agents.person_stopping().is_some()
                || self.unattended.is_some()
                || worktree_use.is_some();
            if retired {
                self.lifecycle.retire_runtime(
                    &self.chat_id,
                    handle,
                    why == StopReason::Restore
                        || self.unattended.is_some()
                        || worktree_use.is_some(),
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

    /// An unanswered individual request must give way to whole-Chat controls.
    async fn drive_individual_stop<T>(&mut self, call: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(call);
        loop {
            tokio::select! {
                biased;
                Some(command) = self.commands.control.recv() => {
                    if self.unattended.is_some()
                        && let Command::StopOrdinary(reply) = command.command
                    {
                        let _ = reply.send(Ok(false));
                    } else {
                        self.commands.pending_control = Some(command);
                        return None;
                    }
                }
                output = &mut call => return Some(output),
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
        self.chat_admission = None;
        let active = self.active.take();
        if let Some(turn) = &active {
            self.observe_ending(&turn.turn_id, &ending, Instant::now());
        }
        self.remember_runtime_loss(ending, active.map(|turn| turn.turn_id), pause_queue);
        let _ = self.settle_runtime_loss();
        self.unconfirmed_start = None;
        self.settle_unconfirmed_steers("contact with the harness was lost", None);
        self.turn_evidence = None;
        self.unconfirmed_deadline = None;
        self.links.runtime_gone();
        self.interactions.retain(|_, live| !live.from.is_harness());
        self.sub_agents.reset();
        self.text.clear();
        self.pending_tools.clear();
        self.clear_direct();
        self.resend = None;
        self.stop = None;
        self.stop_deadline = None;
        self.stop_when_turn_known = false;
    }

    fn on_loss(&mut self, detail: String) {
        self.fail_opening(&detail);
        self.queue_probe_needed = true;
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
        drop(self.keep_design_copies(None));
        let taken_runtime = self.runtime.take();
        if taken_runtime.is_some() {
            self.bump_all_live_revisions();
        }
        if let Some(runtime) = taken_runtime
            && !self.closing
        {
            // Losing the protocol does not prove the process has exited.
            if self.unattended.is_some() || runtime.worktree_use.is_some() {
                self.lifecycle.retire_runtime(
                    &self.chat_id,
                    runtime.handle,
                    true,
                    runtime.worktree_use,
                );
            } else {
                self.lifecycle
                    .keep_lost_runtime(&self.chat_id, runtime.handle);
            }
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

    /// Read for queue dispatch while checking that its inputs still apply.
    async fn read_queue_workspace<T: Send + 'static>(
        &mut self,
        read: impl FnOnce(&ticketd_core::Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Option<Result<T, Error>> {
        let runtime = self.runtime.as_ref().map(|runtime| runtime.generation);
        let turn = self.active.as_ref().map(|turn| turn.turn_id.clone());
        let saving_at_start = self.saving();
        let started = Instant::now();
        let result = self
            .read_workspace_within(self.queue_read_limit, read)
            .await;
        self.queue_read_limit = if result.is_some() {
            started.elapsed() * 2
        } else {
            self.queue_read_limit * 2
        }
        .clamp(QUEUE_READ_TIMEOUT, CLOSE_TIMEOUT);
        if result.is_some()
            && runtime == self.runtime.as_ref().map(|runtime| runtime.generation)
            && turn.as_ref() == self.active.as_ref().map(|turn| &turn.turn_id)
            && self.journal.failure().is_none()
            && (saving_at_start || !self.saving())
        {
            return result;
        }
        self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
        None
    }

    /// A timed-out checkout occupies the reader slot until the worker exits.
    async fn read_workspace_within<T: Send + 'static>(
        &mut self,
        limit: Duration,
        read: impl FnOnce(&ticketd_core::Workspace) -> Result<T, Error> + Send + 'static,
    ) -> Option<Result<T, Error>> {
        if self
            .queue_reader
            .as_ref()
            .is_some_and(|reader| !reader.is_finished())
        {
            return None;
        }
        let open = self.open_workspace.clone();
        let (reply, answer) = oneshot::channel();
        self.queue_reader = Some(tokio::task::spawn_blocking(move || {
            let result = open().and_then(|workspace| read(&workspace));
            let _ = reply.send(result);
        }));
        let result = self.drive(timeout(limit, answer)).await;
        if result.is_ok() {
            self.queue_reader = None;
        }
        if let Ok(Ok(result)) = result
            && self.workspace_generation == self.lifecycle.workspace_generation()
            && self.lifecycle.serving().is_ok()
        {
            return Some(result);
        }
        None
    }

    /// Dispatches the next input when nothing else is in flight. Input the person just
    /// sent goes first; queued input follows only while a runtime is live and the queue
    /// is not paused, so viewing or restoring a Chat never starts work.
    async fn pump(&mut self) {
        let now = Instant::now();
        let wake_just_due = self.sub_agents.wake_deadline().is_some_and(|at| at <= now);
        self.sub_agents.mark_polled();
        self.links.arm_retry(false);
        if self.queue_read_retry_at.is_some_and(|at| at > now) {
            return;
        }
        if self.queue_read_retry_at.take().is_some()
            || wake_just_due
            || self.workspace_generation != self.lifecycle.workspace_generation()
        {
            self.queue_probe_needed = true;
        }
        if self.shutting_down
            || self.direct_held_after_off
            || self.held() && !self.opening_waits()
            || self.lifecycle.serving().is_err()
            || self.lifecycle.has_runtime_cleanup(&self.chat_id)
            || self.journal.failure().is_some()
            || self.saving()
            || {
                let report = self.journal.confirmation();
                report.waiting_for_workspace
                    || report.failure.is_some()
                    || report.admission_failure.is_some()
            }
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some()
            || self.setting_on_its_way()
        {
            return;
        }
        if self.opening_waits() {
            self.pump_opening().await;
            return;
        }
        if !self.schedule_takeover_reply().await {
            return;
        }
        let idle = self.active.is_none();
        if idle && self.links.blocks_automatic_turn() {
            return;
        }
        if idle
            && !self.queue_probe_needed
            && self.direct.is_empty()
            && self.resend.is_none()
            && self.queue_start.is_none()
            && self.continue_state.prompt_epoch.is_none()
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
        type QueuedBatch = (Vec<ChatMessage>, Option<(String, bool)>);
        struct PumpSnapshot {
            chat: Chat,
            queue: Option<QueuedBatch>,
            automation_harness_present: Option<bool>,
        }
        let chat_id = self.chat_id.clone();
        let lookup = chat_id.clone();
        let wants_queue =
            idle && self.unattended.is_none()
                && (self.runtime.is_some() || self.queue_start.is_some())
                && self.resend.is_none()
                && !self.direct.iter().any(|(input, _)| {
                    !self.links.refresh_pending() || !input.requires_link_context
                });
        let check_review_handoff = wants_queue
            && (!self.sub_agents.is_empty()
                || !self.interactions.is_empty()
                || (self.runtime.is_none() && self.queue_start != Some(QueueStart::ReviewHandoff)));
        let wants_automation_harness = self.runtime.is_none() && self.unattended.is_some();
        let prepared_edits = if wants_queue {
            self.prepared_queue_edits.clone()
        } else {
            HashSet::new()
        };
        let Some(result) = self
            .read_queue_workspace(move |core| {
                core.read(|core| {
                    let chat = core.chat(&lookup)?;
                    let active_or_trashed = chat.trashed || (idle && chat.active_turn.is_some());
                    let queue = if wants_queue && !active_or_trashed && !chat.queue_paused {
                        let queue = core.chat_queue(&lookup)?;
                        let first_is_review_handoff = if check_review_handoff {
                            match queue.iter().find(|message| !message.editing) {
                                Some(message) if !prepared_edits.contains(&message.id) => {
                                    Some((message.id.clone(), core.is_review_handoff(&message.id)?))
                                }
                                _ => None,
                            }
                        } else {
                            None
                        };
                        Some((queue, first_is_review_handoff))
                    } else {
                        None
                    };
                    let automation_harness_present =
                        if wants_automation_harness && !active_or_trashed {
                            Some(core.automation_chat_harness(&lookup)?.is_some())
                        } else {
                            None
                        };
                    Ok(PumpSnapshot {
                        chat,
                        queue,
                        automation_harness_present,
                    })
                })
            })
            .await
        else {
            return;
        };
        let PumpSnapshot {
            chat,
            queue: mut prefetched_queue,
            automation_harness_present: mut prefetched_automation_harness,
        } = match result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                if !is_refusal(&error)
                    && (!self.direct.is_empty()
                        || self.queue_start.is_some()
                        || self.continue_state.prompt_epoch.is_some()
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
            self.continue_state.cancel();
            self.queue_probe_needed = false;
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
        let mut first_is_review_handoff: Option<(String, bool)> = None;
        loop {
            let resend = self.resend.clone().filter(|_| idle);
            if idle
                && self
                    .direct
                    .iter()
                    .any(|(input, _)| input.requires_link_context)
            {
                self.links.arm_retry(true);
            }
            let direct_index = self.direct.iter().position(|(input, intent)| {
                if idle {
                    !self.links.refresh_pending() || !input.requires_link_context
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
                let (queue, prefetched_handoff) = match prefetched_queue.take() {
                    Some(found) => found,
                    None => {
                        let lookup = chat_id.clone();
                        let check_review_handoff = !self.sub_agents.is_empty()
                            || !self.interactions.is_empty()
                            || (self.runtime.is_none()
                                && self.queue_start != Some(QueueStart::ReviewHandoff));
                        let prepared_edits = self.prepared_queue_edits.clone();
                        let Some(result) = self
                            .read_queue_workspace(move |core| {
                                core.read(|core| {
                                    let queue = core.chat_queue(&lookup)?;
                                    let first_is_review_handoff = if check_review_handoff {
                                        match queue.iter().find(|message| !message.editing) {
                                            Some(message)
                                                if !prepared_edits.contains(&message.id) =>
                                            {
                                                Some((
                                                    message.id.clone(),
                                                    core.is_review_handoff(&message.id)?,
                                                ))
                                            }
                                            _ => None,
                                        }
                                    } else {
                                        None
                                    };
                                    Ok((queue, first_is_review_handoff))
                                })
                            })
                            .await
                        else {
                            return;
                        };
                        match result {
                            Ok(found) => found,
                            Err(error) => {
                                if !is_refusal(&error) {
                                    self.queue_read_retry_at =
                                        Some(Instant::now() + QUEUE_READ_RETRY);
                                }
                                return;
                            }
                        }
                    }
                };
                first_is_review_handoff = prefetched_handoff;
                self.prepared_queue_edits
                    .retain(|id| queue.iter().any(|message| &message.id == id));
                let Some(message) = queue.into_iter().find(|message| !message.editing) else {
                    self.queue_start = None;
                    // Nothing of the person's to send: continue after a limit reset or wake for sub-agents.
                    if !self.continue_prompt_if_due(&chat) {
                        self.wake_if_due(&chat);
                    }
                    if self.direct.is_empty()
                        && self.resend.is_none()
                        && self.queue_start.is_none()
                        && self.continue_state.prompt_epoch.is_none()
                        && self.dispatching.is_none()
                        && self.opening.is_none()
                        && self.commands.ordinary.is_empty()
                        && self.commands.control.is_empty()
                    {
                        self.queue_probe_needed = false;
                    }
                    return;
                };
                if self.prepared_queue_edits.contains(&message.id) {
                    return;
                }
                if !self.sub_agents.is_empty() || !self.interactions.is_empty() {
                    let is_handoff = match &first_is_review_handoff {
                        Some((id, value)) if id == &message.id => *value,
                        _ => {
                            let message_id = message.id.clone();
                            let Some(result) = self
                                .read_queue_workspace(move |core| {
                                    core.is_review_handoff(&message_id)
                                })
                                .await
                            else {
                                return;
                            };
                            match result {
                                Ok(value) => value,
                                Err(_) => {
                                    self.queue_read_retry_at =
                                        Some(Instant::now() + QUEUE_READ_RETRY);
                                    return;
                                }
                            }
                        }
                    };
                    if is_handoff {
                        return;
                    }
                }
                self.pending_input(&message)
            } else {
                if chat.queue_paused {
                    self.queue_start = None;
                }
                if !self.continue_prompt_if_due(&chat) {
                    self.wake_if_due(&chat);
                }
                if idle
                    && self.direct.is_empty()
                    && self.resend.is_none()
                    && self.queue_start.is_none()
                    && self.continue_state.prompt_epoch.is_none()
                    && self.dispatching.is_none()
                    && self.opening.is_none()
                    && self.commands.ordinary.is_empty()
                    && self.commands.control.is_empty()
                {
                    self.queue_probe_needed = false;
                }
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
                // A run's Chat says which Harness it may start. A planning Chat belongs
                // to no run: its Turn's claim is what allows it.
                if self.unattended.as_ref().is_some_and(|run| {
                    !ticketd_core::today::is_planning_claim(&run.settings.run_id)
                }) {
                    let has_harness = match prefetched_automation_harness.take() {
                        Some(present) => present,
                        None => {
                            let lookup = chat_id.clone();
                            let Some(result) = self
                                .read_queue_workspace(move |core| {
                                    core.automation_chat_harness(&lookup)
                                })
                                .await
                            else {
                                return;
                            };
                            match result {
                                Ok(harness) => harness.is_some(),
                                Err(error) => {
                                    if !is_refusal(&error) {
                                        self.queue_read_retry_at =
                                            Some(Instant::now() + QUEUE_READ_RETRY);
                                    }
                                    return;
                                }
                            }
                        }
                    };
                    if !has_harness {
                        return;
                    }
                }
                let review_started_queue = self.queue_start == Some(QueueStart::ReviewHandoff)
                    && direct_index.is_none()
                    && resend.is_none();
                let require_native_history = if review_started_queue {
                    true
                } else if let Some((_, value)) =
                    first_is_review_handoff.take_if(|(id, _)| id == &input.id)
                {
                    value
                } else {
                    let message = input.id.clone();
                    match self
                        .read_queue_workspace(move |core| core.is_review_handoff(&message))
                        .await
                    {
                        Some(Ok(value)) => value,
                        Some(Err(_)) => {
                            self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                            return;
                        }
                        None => return,
                    }
                };
                let chat = match self.align_participant(&input.id).await {
                    Ok(None) => chat,
                    Ok(Some(aligned)) => aligned,
                    Err(Unaligned::Later) => {
                        self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                        return;
                    }
                    Err(Unaligned::Held(reason)) => {
                        if resend.is_some() {
                            self.resend = None;
                        } else if let Some(index) = direct_index {
                            self.direct.remove(index);
                        }
                        self.hold_addressed(&reason);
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
            if self.links.refresh_pending() && input.requires_link_context {
                self.links.arm_retry(true);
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
            let stop_revision = self.stop_revision;
            let progress = self
                .defer_image_steer_or_dispatch(&input.id, resend.is_some(), from_queue)
                .await;
            if self.stop_revision != stop_revision
                || self.lifecycle.serving().is_err()
                || self.held()
            {
                return;
            }
            match progress {
                DispatchProgress::Finished => return,
                DispatchProgress::Skipped => {}
                DispatchProgress::Reopen { keep_settings } => {
                    let resend = resend.or_else(|| self.resend.take());
                    if keep_settings {
                        self.preserve_model_and_effort_for_reopen();
                    }
                    if let Some((index, input)) = direct {
                        self.direct.insert(index.min(self.direct.len()), input);
                    }
                    let direct = std::mem::take(&mut self.direct);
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
                DispatchProgress::WorkspaceBusy => {
                    self.resend = resend;
                    if let Some((index, input)) = direct {
                        self.direct.insert(index.min(self.direct.len()), input);
                    }
                    self.queue_read_retry_at = Some(Instant::now() + QUEUE_READ_RETRY);
                    return;
                }
                DispatchProgress::NeedsNewTurn => {
                    if let Some((index, (input, DirectSend::SendNow))) = direct {
                        self.direct
                            .insert(index.min(self.direct.len()), (input, DirectSend::AfterTurn));
                    }
                }
            }
        }
    }

    /// Before a session is opened for `message_id`, choose the participant it is
    /// addressed to. Returns the Chat again when that changed which session resumes.
    async fn align_participant(&mut self, message_id: &str) -> Result<Option<Chat>, Unaligned> {
        let Some(source) = self
            .addressing
            .clone()
            .filter(|_| self.unattended.is_none())
        else {
            return Ok(None);
        };
        let (chat, message) = (self.chat_id.clone(), message_id.to_owned());
        let aligned = self
            .write_input_off_task(Duration::ZERO, move |core| {
                let (participant, retire, model) = match source(core, &chat, &message) {
                    Ok(Addressing::Ordinary) => (None, false, SessionModel::Chat),
                    Ok(Addressing::Addressed(address)) => {
                        (address.participant, address.retire_session, address.model)
                    }
                    Ok(Addressing::Held { reason }) | Err(reason) => return Ok(Err(reason)),
                };
                let switched = core.set_chat_participant(&chat, participant.as_deref())?;
                let mut changed = switched;
                if retire && let Some(participant) = &participant {
                    core.retire_chat_participant_session(&chat, participant)?;
                    changed = true;
                }
                let aligned = if changed {
                    Some(core.chat(&chat)?)
                } else {
                    None
                };
                let own = match model {
                    SessionModel::Own(model)
                        if switched || core.chat(&chat)?.native_session_id.is_none() =>
                    {
                        Some(model)
                    }
                    _ => None,
                };
                Ok(Ok((aligned, retire, own)))
            })
            .await;
        match aligned {
            Ok(Ok((chat, retired, own))) => {
                if let Some(model) = own {
                    self.permissions.start_own_model(model);
                }
                if retired {
                    self.notice(FRESH_SESSION.to_owned());
                }
                Ok(chat)
            }
            Ok(Err(reason)) => Err(Unaligned::Held(reason)),
            Err(_) => Err(Unaligned::Later),
        }
    }

    /// The input stays saved and unsent, and the queue waits for the person.
    fn hold_addressed(&mut self, reason: &str) {
        self.fail_opening(reason);
        self.notice(format!("A message was not sent: {reason}"));
        let _ = self.stage_pause();
    }

    /// The preparation worker records the attempt before hand-off. Recheck its
    /// runtime and turn after the write, and again at the adapter's write.
    ///
    /// `resend` is set only for input the person asked to send again; it alone may
    /// follow an uncertain attempt. `from_queue` input had no row on screen until now.
    async fn defer_image_steer_or_dispatch(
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
        // A handover's own message carries what was reviewed and nothing ticketd would
        // otherwise add.
        let handover = self
            .handover
            .opening
            .as_ref()
            .filter(|opening| opening.attempt.is_none() && opening.message_id == message_id)
            .map(|opening| (opening.handover_id.clone(), opening.stop_epoch));
        let reviewed = handover.is_some();
        let carries_context = starts_turn
            && !reviewed
            && !self.links.refresh_pending()
            && self.links.has_pending_delivery();
        // The frozen guide can go on its own while link context is refreshing.
        let needs_guide =
            starts_turn && !reviewed && (carries_context || !runtime.links.guide_given());
        let native_session = runtime.native_session.clone();
        let runtime_participant = runtime.participant.clone();
        let session = runtime.session.as_ref().map(|session| session.secret);
        let attempt = Uuid::new_v4().to_string();
        let chat = self.chat_id.clone();
        let unattended = self.unattended.clone();
        let unattended_run = unattended.is_some();
        let prepare_chat = chat.clone();
        let prepare_id = message_id.to_owned();
        let prepare_attempt = attempt.clone();
        let opener = self.open_workspace.clone();
        let allows_images = handle.supports_steer_image_input() != Some(false);
        let stop_revision = self.stop_revision;
        let addressing = if reviewed {
            let saved: AddressSource = Arc::new(|core, chat, message| {
                core.address_chat_input(chat, message)
                    .map_err(|error| error.to_string())
            });
            Some(saved)
        } else {
            self.addressing.clone().filter(|_| unattended.is_none())
        };
        let lifecycle = self.lifecycle.clone();
        // Opening another session closes this one, which ends whatever it still runs.
        let background_work = !self.background_tasks.is_empty()
            || !self.sub_agents.is_empty()
            || self.has_pending_sub_agent_start();
        let turn_context = self.turn_context.clone();
        let resume = self
            .adapter
            .as_ref()
            .is_some_and(|adapter| adapter.harness().sub_agents.resume);
        #[cfg(test)]
        let before_note_write = self.journal.before_note_write.take();
        let keeps_scratchpad = starts_turn && self.may_use_scratchpad();
        let recorded = self
            .write_input_off_task(Duration::ZERO, move |core| {
                let chat = &prepare_chat;
                let message_id = prepare_id.as_str();
                let attempt = prepare_attempt.as_str();
                // The system may have cleared it since the session opened.
                if keeps_scratchpad {
                    crate::scratchpad::ensure(core, chat);
                }
                core.require_review_handoff_runtime(
                    message_id,
                    native_session.as_ref().map(|id| id.0.as_str()),
                )?;
                let mut attachments = core.chat_message_attachment_contents(chat, message_id)?;
                let shared = core.chat_input_note_context(chat, message_id)?;
                let shared = shared.map(|(text, pictures)| {
                    attachments.extend(pictures);
                    text
                });
                // A message sent from a Design says which comments it carries.
                let shared = [shared, core.design_message_context(chat, message_id)?]
                    .into_iter()
                    .flatten()
                    .reduce(|told, more| format!("{told}\n\n{more}"));
                if !starts_turn
                    && !allows_images
                    && attachments.iter().any(ChatAttachmentContent::is_image)
                {
                    return Ok(PreparedDispatch::NeedsNewTurn);
                }
                let mut address = None;
                // Capture the Stop marks for the exact Advice input before asking the
                // addressing source, which can wait while the lead is stopped and restarted.
                let lead = core.advice_lead_of(chat, message_id)?;
                let advice_input = lead.is_some();
                if advice_input && addressing.is_none() {
                    return Ok(PreparedDispatch::Held(
                        "this advice input has no addressing source".into(),
                    ));
                }
                let chat_admission = crate::advice::ChatPromptAdmission::register(
                    &lifecycle,
                    chat,
                    lead,
                    starts_turn,
                    session,
                    handover.as_ref().map(|(_, stop_epoch)| *stop_epoch),
                );
                let chat_admission = match &handover {
                    Some((handover, _)) => chat_admission.map(|input| {
                        input
                            .for_handover(handover)
                            .with_handover_context(opener, prepare_id.clone())
                    }),
                    None => chat_admission,
                };
                if chat_admission.is_none() {
                    return Ok(PreparedDispatch::Held("you stopped this request".into()));
                }
                if let Some(source) = addressing {
                    address = match source(core, chat, message_id) {
                        Ok(Addressing::Ordinary) if advice_input => {
                            return Ok(PreparedDispatch::Held(
                                "this advice input has no current recipient".into(),
                            ));
                        }
                        Ok(Addressing::Ordinary) => None,
                        Ok(Addressing::Addressed(address)) => Some(address),
                        Ok(Addressing::Held { reason }) | Err(reason) => {
                            if reviewed {
                                core.require_chat_handover_context(chat, message_id)?;
                            }
                            return Ok(PreparedDispatch::Held(reason));
                        }
                    };
                    let participant = address.as_ref().and_then(|to| to.participant.as_deref());
                    if participant != runtime_participant.as_deref() {
                        if !starts_turn {
                            return Ok(PreparedDispatch::NeedsNewTurn);
                        }
                        if background_work {
                            return Ok(PreparedDispatch::Held(BACKGROUND_WORK.to_owned()));
                        }
                        // `align_participant` makes the choice once this session is closed.
                        return Ok(PreparedDispatch::SwitchParticipant {
                            keep_settings: address
                                .as_ref()
                                .is_none_or(|to| to.model == SessionModel::Chat),
                        });
                    }
                    let retired = address.as_ref().filter(|to| to.retire_session);
                    if let Some(participant) = retired.and_then(|to| to.participant.as_deref()) {
                        if !starts_turn {
                            return Ok(PreparedDispatch::NeedsNewTurn);
                        }
                        if background_work {
                            return Ok(PreparedDispatch::Held(BACKGROUND_WORK.to_owned()));
                        }
                        core.retire_chat_participant_session(chat, participant)?;
                        return Ok(PreparedDispatch::FreshSession);
                    }
                    // A Steer is the person's correction only: any change of context
                    // needs a turn of its own.
                    if !starts_turn && section_versions(address.as_ref()) != turn_context {
                        return Ok(PreparedDispatch::NeedsNewTurn);
                    }
                }
                // Before the submission: a Workspace busy between the two writes must not
                // leave an attempt that reads as sent. Without one, the receipt counts for
                // nothing.
                if starts_turn && let Some(address) = &address {
                    core.record_chat_context_receipt(
                        chat,
                        attempt,
                        native_session.as_ref().map(|id| id.0.as_str()),
                        address,
                    )?;
                }
                let (dispatch, note) = if let Some(agent) = &unattended {
                    (ChatDispatch::Automation(&agent.settings.run_id), None)
                } else {
                    let dispatch = if resend {
                        ChatDispatch::Resend
                    } else if from_queue {
                        ChatDispatch::Queued(intent)
                    } else {
                        ChatDispatch::Direct(intent)
                    };
                    let note = if reviewed {
                        None
                    } else {
                        lost_work_note(core, chat, resume)?
                    };
                    (dispatch, note)
                };
                #[cfg(test)]
                if note.is_some()
                    && let Some(before_write) = before_note_write
                {
                    before_write();
                }
                let Some(receipt) = core.record_chat_dispatch_with_connector_outcomes(
                    chat,
                    message_id,
                    attempt,
                    dispatch,
                    note.as_ref(),
                    (!unattended_run).then_some(runtime_participant.as_deref()),
                )?
                else {
                    return Ok(PreparedDispatch::Skipped);
                };
                let guide = if needs_guide {
                    core.chat_workflow_guide(chat)
                } else {
                    Ok(None)
                };
                // Only a Home Chat has Agent defaults, sent with each new Turn. An input
                // that carries its recipient's own is never given the Home's as well.
                let has_defaults = address.as_ref().is_some_and(|address| {
                    address
                        .sections
                        .iter()
                        .any(|section| section.kind == ContextSectionKind::AgentDefaults)
                });
                let agent = if starts_turn && !unattended_run && !has_defaults && !reviewed {
                    core.agent_turn_context(chat)
                } else {
                    Ok(None)
                };
                Ok(PreparedDispatch::Ready((
                    receipt.message,
                    attachments,
                    shared,
                    receipt.note.and(guide),
                    agent,
                    address,
                    chat_admission,
                    receipt.connector_outcomes,
                )))
            })
            .await;
        let prepared = match recorded {
            Ok(PreparedDispatch::Ready(recorded)) => recorded,
            Ok(PreparedDispatch::NeedsNewTurn) if self.stop_revision == stop_revision => {
                return DispatchProgress::NeedsNewTurn;
            }
            Ok(PreparedDispatch::NeedsNewTurn) => return DispatchProgress::Finished,
            Ok(PreparedDispatch::SwitchParticipant { keep_settings }) => {
                return DispatchProgress::Reopen { keep_settings };
            }
            Ok(PreparedDispatch::FreshSession) => {
                self.notice(FRESH_SESSION.to_owned());
                return DispatchProgress::Reopen {
                    keep_settings: true,
                };
            }
            Ok(PreparedDispatch::Held(reason)) => {
                self.hold_addressed(&reason);
                return DispatchProgress::Finished;
            }
            Ok(PreparedDispatch::Skipped) => return DispatchProgress::Skipped,
            Err(HostError::Core(error)) if error.kind() == FailureKind::WorkspaceLocked => {
                return DispatchProgress::WorkspaceBusy;
            }
            // The hold landed during preparation: the input stays queued.
            Err(HostError::Core(Error::ChatHandoverPending(_))) => {
                return DispatchProgress::Finished;
            }
            Err(HostError::Core(Error::HandoverWaits { why, message })) => {
                self.end_opening(why, Some(message));
                return DispatchProgress::Finished;
            }
            Err(HostError::Core(error)) => {
                // A storage failure is already reported; a refusal is said here.
                // The queue is paused so the same refusal is not met again unasked.
                if is_refusal(&error) {
                    let message = message_id.to_owned();
                    if matches!(
                        self.read_queue_workspace(move |core| core.is_review_handoff(&message))
                            .await,
                        Some(Ok(true))
                    ) {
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
            Err(HostError::Working) => return DispatchProgress::WorkspaceBusy,
            Err(_) => return DispatchProgress::Finished,
        };
        let (message, attachments, shared, guide, agent, address, chat_admission, outcomes) =
            prepared;
        // Settle a recorded attempt as unsent if its context cannot be prepared.
        // Anything this input would have used stays for the next one.
        let (guide, agent) = match guide.and_then(|guide| Ok((guide, agent?))) {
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
        let note = message.note.clone();
        if note.is_some() {
            self.views.history_changed();
        }
        let expected_turn = match &kind {
            SubmissionKind::StartTurn => None,
            SubmissionKind::Steer { expected_turn } => Some(expected_turn),
        };
        if !self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.generation == generation)
            || expected_turn != self.active.as_ref().map(|turn| &turn.native)
            || self.stop_revision != stop_revision
            || self.lifecycle.serving().is_err()
            || self.journal.failure().is_some()
            || self.held() && !reviewed
        {
            self.record(vec![ChatObservation::SubmissionNotDelivered {
                attempt_id: attempt,
                detail: Some("The Chat changed before the input was sent.".to_owned()),
            }]);
            return DispatchProgress::Finished;
        }
        if starts_turn {
            // An earlier Stop was about an earlier submission.
            self.stop_when_turn_known = false;
        }
        let preamble = if starts_turn {
            self.preamble.take()
        } else {
            None
        };
        let link_context = carries_context
            .then(|| self.links.take_for_dispatch())
            .flatten();
        let (guide_title, guide_text) = match guide {
            Some(guide) => {
                let title = guide.title.escape_debug();
                let text = format!(
                    "Agent guide for this Workspace: {title}\n\n\
                     Follow this guide for ticketd work. The person's request comes first.\n\n\
                     {}\n\nEnd of agent guide.",
                    guide.markdown
                );
                (Some(format!("Agent guide: {title}")), Some(text))
            }
            None => (None, None),
        };
        // What finished since their last message goes ahead of this one, in place of the
        // message ticketd would have sent.
        let finished = if self.unattended.is_none() && !reviewed {
            self.sub_agents.take_finished()
        } else {
            Vec::new()
        };
        let finished_note = self.finished_note(&finished);
        let connector_outcomes = (!outcomes.is_empty()).then(|| {
            let mut text = String::from("From ticketd: Pending connector outcomes.");
            for (id, outcome) in outcomes {
                text.push_str(&format!("\n- {outcome} Call ID: {id}."));
            }
            text
        });
        // Context, selected history and ticketd's notes go to the harness with the input;
        // the stored message stays the person's own words.
        let ticketd_block = [
            link_context
                .as_ref()
                .map(|links| links.text.as_ref())
                .filter(|context| !context.is_empty()),
            guide_text.as_deref(),
            agent.as_deref(),
            preamble.as_deref(),
            note.as_ref().map(|note| note.text.as_str()),
            finished_note.as_deref(),
            shared.as_deref(),
            connector_outcomes.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");
        let (context, text) = match &address {
            Some(address) if starts_turn => {
                self.turn_context = section_versions(Some(address));
                (
                    addressed::parts(
                        (!ticketd_block.is_empty()).then_some(ticketd_block),
                        &address.sections,
                    ),
                    message.text.clone(),
                )
            }
            _ => {
                if starts_turn {
                    self.turn_context.clear();
                }
                let text = [ticketd_block.as_str(), message.text.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                (Vec::new(), text)
            }
        };
        let submission = Submission {
            submission: SubmissionId(attempt.clone()),
            generation,
            kind,
            text,
            context,
            attachments,
        };
        self.links.sent(attempt.clone(), link_context, guide_title);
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
        if reviewed && let Some(opening) = &mut self.handover.opening {
            opening.attempt = Some(attempt.clone());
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
        if starts_turn {
            self.chat_admission = chat_admission;
        }
        let admission = self
            .unattended
            .as_ref()
            .map(|agent| {
                PromptAdmission::Automation(crate::AutomationPromptAdmission {
                    fence: agent.prompt_fence.clone(),
                    open_workspace: open_workspace.clone(),
                    lifecycle: lifecycle.clone(),
                    workspace_generation,
                    chat_id: chat.clone(),
                    run_id: agent.settings.run_id.clone(),
                    chat: self.chat_admission.clone(),
                })
            })
            .or_else(|| self.chat_admission.clone().map(PromptAdmission::Chat));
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

    // ------------------------------------------------------------------
    // Completed adapter calls
    // ------------------------------------------------------------------

    fn on_done(&mut self, done: Done) {
        let needs_queue_probe = match &done {
            Done::HistoryRead { .. }
            | Done::Interrupted { .. }
            | Done::TaskStopsRefused { .. }
            | Done::SubAgentDispatched { .. } => false,
            Done::OpenCleanupComplete
            | Done::Dispatched { .. }
            | Done::Context { .. }
            | Done::Responded { .. }
            | Done::SettingChanged { .. } => true,
        };
        if needs_queue_probe {
            self.queue_probe_needed = true;
        }
        match done {
            // A late start is gone: nothing was saved for it, so the handoff is told.
            Done::OpenCleanupComplete => self.handover.seen = None,
            Done::HistoryRead {
                cursor,
                committed,
                result,
            } => self
                .views
                .on_history_read(cursor, committed, result, &self.text, |id| {
                    self.interactions.contains_key(id) || self.journal.resolution_pending(id)
                }),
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
                generation,
                sub_agent,
                submission,
                outcome,
                reply,
            } => {
                if matches!(
                    outcome,
                    DispatchOutcome::NotSent(Refusal::CodexAccountUnavailable)
                ) && self
                    .runtime
                    .as_ref()
                    .is_some_and(|runtime| runtime.generation == generation)
                {
                    self.require_codex_reopen();
                }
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
                        HostError::SubAgentInputUnconfirmed,
                    ),
                    DispatchOutcome::NotSent(reason) => (
                        ChatSubAgentInputOutcome::NotSent,
                        HostError::SubAgentInputRefused(reason),
                    ),
                    DispatchOutcome::Rejected { reason } => (
                        ChatSubAgentInputOutcome::NotSent,
                        HostError::SubAgentInputRejected(reason),
                    ),
                    DispatchOutcome::Written | DispatchOutcome::UnknownAfterLoss => (
                        ChatSubAgentInputOutcome::Uncertain,
                        HostError::SubAgentInputUnconfirmed,
                    ),
                };
                self.reply_after_sub_agent_settlement(
                    &sub_agent,
                    &submission,
                    evidence,
                    error,
                    reply,
                );
            }
            Done::Context {
                generation,
                request,
                silent_link_seq,
                context,
                withdrawn,
            } => {
                if let Some(runtime) = &mut self.runtime
                    && runtime.generation == generation
                    && self.links.is_current_read(request)
                {
                    // Only remove inputs captured at this read's start. New arrivals
                    // and results from earlier refreshes cannot alter the queue.
                    self.direct
                        .retain(|(input, _)| !withdrawn.contains(&input.id));
                    if let Some((error, false)) = self.links.read_finished(
                        &mut runtime.links,
                        request,
                        silent_link_seq,
                        context,
                    ) {
                        self.notice(format!(
                            "ticketd could not read this Chat's changed links, so the session was not told about them: {error}"
                        ));
                    }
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
                self.on_setting_changed(generation, setting, value, outcome);
                self.bump_settings_revision();
            }
        }
    }

    async fn on_opened(&mut self, opened: FinishedOpen) {
        self.queue_probe_needed = true;
        let FinishedOpen {
            generation,
            session,
            result,
            accepted,
            context,
            previous_context,
            participant,
            task_runs,
            worktree_use,
            silent_link_seq,
        } = opened;
        let Some(opening) = self
            .opening
            .take_if(|opening| opening.generation == generation)
        else {
            return;
        };
        let _ = accepted.send(());
        let handover = self
            .handover
            .opening
            .as_ref()
            .filter(|_| self.opening_waits())
            .map(|opening| opening.handover_id.clone());
        let mut told = None;
        let result = match result {
            Ok(opened) => {
                self.permissions.opened();
                self.task_runs = task_runs;
                let silent_changed_since_context = match (&previous_context, silent_link_seq) {
                    (Some(previous), Some(seq)) => {
                        let baseline = previous.silent_link_seq.unwrap_or(previous.position);
                        seq > baseline
                    }
                    (Some(_), None) => true,
                    _ => false,
                };
                self.runtime = Some(Runtime {
                    session: if self.closing { None } else { session },
                    generation,
                    participant,
                    execution_folder: opening.execution_folder,
                    worktree_use,
                    run: Uuid::new_v4().to_string(),
                    handle: opened.runtime,
                    events: opened.events,
                    capabilities: opened.capabilities,
                    origin: opening.origin,
                    native_session: opening.native_session,
                    turns: HashSet::new(),
                    sub_agent_input: sub_agents::RuntimeSubAgents::default(),
                    tools: HashSet::new(),
                    shell_windows: HashSet::new(),
                    said: HashSet::new(),
                    context: None,
                    links: SessionContext::new(
                        previous_context.map(|previous| previous.input),
                        silent_link_seq,
                    ),
                    compacted_at: None,
                    settings: permissions::RuntimeSettings::default(),
                    commands: Vec::new(),
                });
                self.bump_all_live_revisions();
                if opening.preamble.is_some() {
                    self.preamble = opening.preamble;
                }
                if let Some(runtime) = &mut self.runtime {
                    match context {
                        // The reviewed message carries what the person chose to say of
                        // the Chat's records.
                        Ok(context) if handover.is_some() => {
                            runtime.links.told(context.clone(), silent_link_seq);
                            told = context;
                        }
                        Ok(Some(context))
                            if opening.origin == ChatSessionOrigin::NativeResume
                                && !silent_changed_since_context
                                && self.links.given(&runtime.links) == Some(context.as_str()) => {}
                        Ok(Some(context)) => self.links.set(context, silent_link_seq),
                        Ok(None) => self.links.clear(&mut runtime.links),
                        Err(error) => {
                            if silent_changed_since_context {
                                runtime.links.forget_sequence();
                            }
                            self.notice(format!(
                                "ticketd could not prepare this Chat's context: {error}"
                            ));
                            self.links.schedule_retry(ContextRefreshScope::LinkedInput);
                        }
                    }
                }
                if let Some(scope) = opening.context_changed
                    && !self.closing
                {
                    self.refresh_context(scope);
                }
                self.problem = None;
                self.queue_probe_needed = true;
                Ok(())
            }
            Err(problem) => {
                let native_only = self.native_history_only();
                if problem.kind == crate::ProblemKind::NativeHistoryUnavailable
                    && opening.origin == ChatSessionOrigin::NativeResume
                    && !self.permissions.restart_pending()
                    && !self.closing
                    && let Some(chat) = self.fresh_fallback_chat(native_only).await
                {
                    let preamble = if native_only { None } else { opening.preamble };
                    self.open(
                        &chat,
                        SessionStart::New,
                        ChatSessionOrigin::New,
                        preamble,
                        opening.reply,
                    );
                    // Schedule the replacement before staging the notice. The
                    // supervisor observes the notice before processing the new runtime.
                    if native_only {
                        self.notice(
                            "The harness could not resume its history. The Chat will continue in a new session.".to_owned(),
                        );
                    }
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
        if let (Some(handover), Some(links)) = (handover, told) {
            let saved = self
                .write_user_input(move |core| {
                    core.record_chat_handover_links(&handover, &links, silent_link_seq)
                })
                .await;
            if saved.is_err() {
                tracing::warn!("could not save what a handoff's destination was told");
            }
        }
    }

    async fn fresh_fallback_chat(&mut self, native_only: bool) -> Option<Chat> {
        if !native_only && self.unattended.is_some() {
            return None;
        }
        let chat_id = self.chat_id.clone();
        let resend = self.resend.as_ref().map(|input| input.id.clone());
        self.read_queue_workspace(move |core| {
            core.read(|core| {
                // A queued or resent review handoff must keep its native history.
                if let Some(resend) = &resend
                    && core.is_review_handoff(resend)?
                {
                    return Ok(None);
                }
                if core.has_queued_review_handoff(&chat_id)? {
                    return Ok(None);
                }
                if !native_only {
                    // Codex can identify a session before it saves a first turn.
                    // After an early Automation takeover, there may be no history to resume.
                    // A handover's session holds what was handed over: never replace it.
                    if !core.chat_ran_an_automation_agent(&chat_id)?
                        || core.chat_program_position(&chat_id)? > 0
                    {
                        return Ok(None);
                    }
                    const COMPLETED_TURN_SEARCH_WINDOW: usize = 200;
                    let snapshot = core.chat_snapshot(&chat_id, COMPLETED_TURN_SEARCH_WINDOW)?;
                    if snapshot.earlier
                        || snapshot.items.iter().any(|item| {
                            matches!(item, ChatItem::Turn(turn) if turn.state == ChatTurnState::Completed)
                        })
                    {
                        return Ok(None);
                    }
                }
                Ok(Some(core.chat(&chat_id)?))
            })
        })
        .await
        .and_then(Result::ok)
        .flatten()
    }

    /// Maps what the adapter observed about one submission to core observations. An
    /// outcome that arrives after its runtime was lost still settles the same attempt,
    /// but can no longer start a turn.
    fn on_dispatched(&mut self, outcome: DispatchOutcome) {
        let Some(mut dispatch) = self.dispatching.take() else {
            return;
        };
        let attempt_id = dispatch.attempt.clone();
        // Its evidence is recorded below; dropping it then has the host look.
        let opening = self
            .handover
            .opening
            .take_if(|opening| opening.attempt.as_ref() == Some(&attempt_id));
        let stopped = opening.is_some() && self.lifecycle.advice_stops().stopped(&self.chat_id);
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
        let codex_unavailable = matches!(
            outcome,
            DispatchOutcome::NotSent(Refusal::CodexAccountUnavailable)
        );
        if current && codex_unavailable {
            self.require_codex_reopen();
        }
        if is_continue_attempt(&attempt_id) {
            self.on_continue_dispatched(attempt_id, current, outcome);
            return;
        }
        if is_wake(&attempt_id) {
            self.on_wake_dispatched(attempt_id, current, outcome, dispatch.finished);
            return;
        }
        // Only a written steer with no answer stays open; every other outcome settles it.
        // A lost-contact result is the exception: it is settled below, where it can name
        // the steer, so the entry must still be there when it gets there.
        let stays_open = (current && matches!(outcome, DispatchOutcome::Written))
            || matches!(outcome, DispatchOutcome::UnknownAfterLoss);
        if !stays_open {
            self.steers.remove(&attempt_id);
        }
        match outcome {
            DispatchOutcome::NotSent(refusal) => {
                let detail = if stopped {
                    "You stopped it before it was sent.".to_owned()
                } else if refusal == Refusal::SystemCodexAccountChanged {
                    crate::handover::account::ACCOUNT_CHANGED.to_owned()
                } else {
                    refusal.reason().to_owned()
                };
                self.record(vec![ChatObservation::SubmissionNotDelivered {
                    attempt_id,
                    detail: Some(detail.clone()),
                }]);
                let admission_refused = prompt_admission_refused(&refusal);
                // A held input goes back to the Queue with no problem card.
                let held = refusal == Refusal::Held;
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
                self.not_accepted(
                    dispatch,
                    current && !admission_refused && !codex_unavailable && !held,
                    detail,
                );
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
                if dispatch.starts_turn {
                    self.record(vec![ChatObservation::SubmissionUncertain {
                        attempt_id,
                        detail: Some(detail.clone()),
                    }]);
                } else if self.steers.contains_key(&attempt_id) {
                    // One outcome and one notice for this steer, whichever loss signal
                    // came first. While a Turn is active every dispatch that does not
                    // start one has a `steers` entry; no entry means the loss event, a
                    // receipt or a stop already settled it, so it is not settled again
                    // and there is deliberately no `else`.
                    self.settle_unconfirmed_steers(
                        "contact with the harness was lost",
                        Some(&attempt_id),
                    );
                }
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
        self.sub_agents.restore_finished(dispatch.finished);
        self.links.rejected(&dispatch.attempt);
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
            let words = notice_excerpt(&steer.text);
            // The outcome and the notice naming it are one journal entry.
            self.record(vec![
                ChatObservation::SubmissionUncertain {
                    attempt_id,
                    detail: Some(detail),
                },
                notice_observation(
                    format!(
                        "The steer \"{words}\" may not have reached the harness when {cause}. \
                         It was not sent again; send it again if you still want it."
                    ),
                    false,
                ),
            ]);
        }
    }

    // ------------------------------------------------------------------
    // Runtime events
    // ------------------------------------------------------------------

    /// The Harness of the runtime's adapter, which an observation keeps with it: it may
    /// be saved long after the Chat moved to another.
    fn harness_id(&self) -> Option<String> {
        self.harness_target
            .map(|target| target.harness_id.to_owned())
    }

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
        if self.journal.runtime_loss_pending() {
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
        // The first turn after ticketd's continuation or wake message is the one that message started.
        let origin = origin
            .or_else(|| self.continue_state.take_origin())
            .or_else(|| {
                self.sub_agents
                    .take_wake_origin()
                    .map(|sub_agent| TurnOrigin {
                        by: TurnStarter::Ticketd,
                        sub_agent,
                    })
            });
        runtime.turns.insert(native.0.clone());
        let native_session_id = runtime.native_session.as_ref().map(|id| id.0.clone());
        if let Some(session) = &runtime.session {
            self.lifecycle
                .sessions
                .turn_started(session.secret, turn_id.clone());
        }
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
                    TurnStarter::TicketdContinue => ChatTurnStarter::TicketdContinue,
                },
                sub_agent: origin.sub_agent.as_ref().map(|agent| agent.0.clone()),
            }),
            harness: self.harness_id(),
            native_session_id,
        });
        // The main agent resumed: the grace for it to do so is over.
        self.sub_agents.clear_grace();
        self.active = Some(ActiveTurn {
            turn_id: turn_id.clone(),
            start_attempt: self.unconfirmed_start.take().or_else(|| {
                self.dispatching
                    .as_ref()
                    .filter(|dispatch| dispatch.starts_turn)
                    .map(|dispatch| dispatch.attempt.clone())
            }),
            native: native.clone(),
            by_itself: origin.is_some(),
            span: tracing::info_span!("chat_turn"),
        });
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
        if is_wake(&attempt_id) || is_continue_attempt(&attempt_id) {
            // ticketd's own message has no stored message to settle.
            return;
        }
        if let Some(runtime) = &mut self.runtime {
            self.links
                .confirmed(&mut runtime.links, &attempt_id, &turn_id, observations);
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

    /// Returns `false` only on pure-buffered fast-paths (`TextDelta`, running tool progress,
    /// or background task output below flush threshold) where no observation, error, or
    /// checkpoint occurred, letting `run` skip `pump`/`publish`.
    fn on_event(&mut self, event: Option<RuntimeEvent>) -> bool {
        let Some(runtime) = &self.runtime else {
            return true;
        };
        let Some(event) = event else {
            self.on_loss("the connection to the harness ended".to_owned());
            return true;
        };
        if event.generation != runtime.generation {
            return true;
        }
        let (run, origin, generation) = (runtime.run.clone(), runtime.origin, runtime.generation);
        let mut observations = Vec::new();
        match event.kind {
            EventKind::SessionIdentified { native_session } => {
                // A Turn that began before its session was known gets it now.
                let turns = self.runtime.as_ref().map_or_else(Vec::new, |runtime| {
                    runtime
                        .turns
                        .iter()
                        .map(|native| format!("{run}:{native}"))
                        .collect()
                });
                self.record(vec![ChatObservation::SessionIdentified {
                    native_session_id: native_session.0.clone(),
                    origin,
                    harness: self.harness_id(),
                    turns,
                }]);
                if let Some(runtime) = &mut self.runtime {
                    runtime.native_session = Some(native_session);
                }
            }
            EventKind::SubmissionEvidence {
                submission,
                evidence,
            } => {
                self.queue_probe_needed = true;
                let attempt_id = submission.0;
                self.steers.remove(&attempt_id);
                let unconfirmed = self.unconfirmed_start.as_ref() == Some(&attempt_id);
                if unconfirmed {
                    self.unconfirmed_start = None;
                }
                if is_wake(&attempt_id) || is_continue_attempt(&attempt_id) {
                    let is_continue = is_continue_attempt(&attempt_id);
                    // ticketd's own message: no stored message to settle, only its turn.
                    match evidence {
                        DeliveryEvidence::Acknowledged { turn }
                        | DeliveryEvidence::Processing { turn } => {
                            self.turn(&turn, &mut observations);
                            self.record_if_any(observations);
                        }
                        DeliveryEvidence::Rejected { reason } => {
                            if self.active.is_none() {
                                if is_continue {
                                    self.continue_failed(&reason);
                                } else {
                                    self.wake_failed(&reason);
                                }
                            }
                        }
                    }
                    return true;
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
                        self.links.rejected(&attempt_id);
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
            EventKind::TurnBranchPoint { turn, branch_point } => {
                if let Some(turn_id) = self.turn(&turn, &mut observations) {
                    observations.push(ChatObservation::TurnBranchPoint {
                        turn_id,
                        branch_point_id: branch_point,
                    });
                    self.record(observations);
                }
            }
            EventKind::TextDelta { turn, item, text } => {
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return true;
                };
                let had_observations = !observations.is_empty();
                self.record_if_any(observations);
                let message_id = format!("{run}:{}", item.0);
                let buffered: usize = self.text.iter().map(|buffer| buffer.text.len()).sum();
                if text.len() > TEXT_BUFFER_BYTES.saturating_sub(buffered) {
                    self.lose_stop_checkpoint_prefix();
                    self.journal
                        .fail("The Harness response exceeded the Chat history limit.".into());
                    return true;
                }
                match self.text.iter_mut().find(|b| b.message_id == message_id) {
                    Some(buffer) => buffer.text.push_str(&text),
                    None => self.text.push(TextBuffer {
                        message_id,
                        turn_id,
                        text,
                        follows: self.journal.accepted_position(),
                        shown: 0,
                        saved: 0,
                    }),
                }
                let now = Instant::now();
                self.show_text_at.get_or_insert(now + TEXT_UPDATE_INTERVAL);
                self.checkpoint_at
                    .get_or_insert(now + TEXT_CHECKPOINT_INTERVAL);
                let checkpointed = self
                    .text
                    .iter()
                    .map(|buffer| buffer.text.len() - buffer.saved)
                    .sum::<usize>()
                    >= TEXT_CHECKPOINT_BYTES;
                if checkpointed {
                    self.record(Vec::new());
                }
                return had_observations || checkpointed;
            }
            EventKind::MessageCompleted { turn, item, text } => {
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return true;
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
                    return true;
                };
                return self.on_tool(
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
            EventKind::BackgroundTaskStarted(start) => self.task_started(start, &run),
            EventKind::BackgroundTaskUpdated(update) => self.task_updated(update, &run),
            EventKind::BackgroundTaskProgress(progress) => self.task_progress(progress),
            EventKind::BackgroundTaskOutputDelta(delta) => return self.task_output(delta),
            EventKind::BackgroundTaskEnded(end) => self.task_ended(end),
            EventKind::BackgroundTasksSnapshot(snapshot) => self.task_snapshot(snapshot, &run),
            event @ (EventKind::SubAgentToolUpdated { .. }
            | EventKind::SubAgentMessage { .. }
            | EventKind::SubAgentReasoningUpdated { .. }
            | EventKind::SubAgentFilesChanged { .. }
            | EventKind::SubAgentDirectInput { .. }
            | EventKind::SubAgentStartInvalidated { .. }
            | EventKind::SubAgentInputAccepted { .. }
            | EventKind::SubAgentInputEnded { .. }
            | EventKind::SubAgentInputRejected { .. }
            | EventKind::SubAgentDirectInputRefreshNeeded(..)
            | EventKind::SubAgentStarted(..)
            | EventKind::SubAgentUpdated { .. }
            | EventKind::SubAgentEnded { .. }) => {
                if matches!(event, EventKind::SubAgentEnded { .. }) {
                    self.queue_probe_needed = true;
                }
                if matches!(event, EventKind::SubAgentDirectInput { .. }) {
                    self.live_revisions.sub_agent_direct_input =
                        self.live_revisions.sub_agent_direct_input.wrapping_add(1);
                }
                return self.on_sub_agent_event(event, &run, observations);
            }
            EventKind::InteractionRequested(request) => {
                self.on_interaction(&run, generation, request, observations);
            }
            EventKind::InteractionResolved {
                request,
                resolution,
            } => {
                self.queue_probe_needed = true;
                let interaction_id = format!("{run}:request:{}", request.0);
                // The harness may confirm an answer before writing it returns: the
                // answer being written is what was chosen.
                let Some(live) = self.interactions.remove(&interaction_id) else {
                    // The harness can confirm a refusal for a request never admitted.
                    return true;
                };
                let (state, response) = match resolution {
                    InteractionResolution::Answered => {
                        (ChatInteractionState::Answered, live.answering)
                    }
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
                self.queue_probe_needed = true;
                let observed_at = Instant::now();
                let evidence = match self.turn_evidence.take() {
                    Some((evidenced, evidence)) if evidenced == turn => evidence,
                    _ => TurnEvidence::default(),
                };
                let outcome = settle(outcome, &evidence);
                let Some(turn_id) = self.turn(&turn, &mut observations) else {
                    return true;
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
                    TurnOutcome::Interrupted if self.sub_agents.person_stopping().is_some() => {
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
                let model = self
                    .answering_model()
                    .map(|model| ChatObservation::TurnModel {
                        turn_id: turn_id.clone(),
                        model,
                    });
                if let Some(receipt) = receipt {
                    self.observe_ending(&turn_id, &ending, observed_at);
                    let mut preceding = self.observation_batch(observations);
                    preceding.extend(model);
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
                    observations.extend(model);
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
                // Completed, stopped, failed or at a limit: the folder is saved.
                let by_person = (ending == TurnEnding::StoppedByPerson).then(|| turn_id.clone());
                drop(self.keep_design_copies(by_person));
                if is_active {
                    // A sub-agent in the foreground ended with its turn. When the person
                    // stopped the turn, every sub-agent still running was stopped with it.
                    self.sub_agents.keep_background();
                    // Takeover also shows Stop in the dock. Its remaining background
                    // sub-agents are attributed to ticketd once closing is confirmed.
                    let alone = std::mem::take(&mut self.handover.leaves_helpers);
                    if stopped && !alone && self.shut_down_for != Some(StopReason::TakenOver) {
                        self.end_sub_agents_stopped(&mut Vec::new(), None);
                    }
                    self.chat_admission = None;
                    self.active = None;
                    self.stop = None;
                    self.stop_deadline = None;
                    if pause_queue {
                        self.queue_paused = true;
                        self.fence_queue_dispatch();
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
                    self.live_revisions.context = self.live_revisions.context.wrapping_add(1);
                }
            }
            EventKind::RateLimitsUpdated(update) => {
                if let Some(target) = self.harness_target {
                    self.monitor.ingest_live_rate_limits(target, update);
                }
            }
            EventKind::Compacted => {
                if let Some(runtime) = &mut self.runtime {
                    let at = Some(now_millis());
                    runtime.compacted_at = at;
                    if let Some(context) = &mut runtime.context {
                        context.compacted_at = at;
                        self.live_revisions.context = self.live_revisions.context.wrapping_add(1);
                    }
                }
            }
            EventKind::SettingsState(settings) => {
                if let Some(runtime) = &mut self.runtime {
                    runtime.settings.report(settings);
                    self.bump_settings_revision();
                }
            }
            EventKind::CommandsListed(commands) => {
                if let Some(runtime) = &mut self.runtime {
                    runtime.commands = commands;
                    self.live_revisions.commands = self.live_revisions.commands.wrapping_add(1);
                }
            }
            EventKind::Unknown { summary, .. } => self.harness_notice(summary),
        }
        true
    }

    /// A tool item's latest state: recorded at once when it is new or finished, and with
    /// the next checkpoint while it only reports progress. Returns `false` when purely
    /// buffered without any immediate observation or shell window.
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
    ) -> bool {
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
        if first || state != ChatToolState::Running {
            if self
                .pending_tools
                .last()
                .is_some_and(|(id, _)| *id == tool_id)
            {
                self.pending_tools.pop();
            } else {
                self.pending_tools.retain(|(id, _)| *id != tool_id);
            }
            observations.push(tool);
            if let Some(writes) = window {
                observations.push(ChatObservation::ShellStep {
                    tool_id: tool_id.clone(),
                    writes,
                });
            }
            self.record(observations);
            true
        } else {
            // Progress of a running tool is saved with the next checkpoint; its window,
            // when this update opens one, goes now (the Step itself was saved when first seen).
            if let Some(writes) = window {
                observations.push(ChatObservation::ShellStep {
                    tool_id: tool_id.clone(),
                    writes,
                });
            }
            if !observations.is_empty() {
                self.pending_tools.retain(|(id, _)| *id != tool_id);
                self.record(observations);
                self.pending_tools.push((tool_id, tool));
                self.checkpoint_at
                    .get_or_insert(Instant::now() + TEXT_CHECKPOINT_INTERVAL);
                true
            } else {
                if let Some((_, existing)) = self
                    .pending_tools
                    .last_mut()
                    .filter(|(id, _)| *id == tool_id)
                {
                    *existing = tool;
                } else {
                    self.pending_tools.retain(|(id, _)| *id != tool_id);
                    self.pending_tools.push((tool_id, tool));
                }
                self.checkpoint_at
                    .get_or_insert(Instant::now() + TEXT_CHECKPOINT_INTERVAL);
                false
            }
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

    fn record_if_any(&mut self, observations: Vec<ChatObservation>) {
        if !observations.is_empty() {
            self.record(observations);
        }
    }

    // ------------------------------------------------------------------
    // Timers and views
    // ------------------------------------------------------------------

    /// Returns `false` when only the 100 ms text flush timer fired and live state
    /// has already been published, letting `run` skip redundant `pump`/`publish` work.
    fn on_timer(&mut self) -> bool {
        let now = Instant::now();
        let mut needs_work = self.views.clear_expired_retry(now)
            || self.queue_read_retry_at.is_some_and(|at| at <= now)
            || self.sub_agents.wake_deadline().is_some_and(|at| at <= now);
        if let Some(opening) = self.opening.take_if(|opening| opening.deadline <= now) {
            needs_work = true;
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
        if self.links.retry_at().is_some_and(|at| at <= now) {
            needs_work = true;
            self.queue_probe_needed = true;
            self.retry_link_context();
        }
        if self.show_text_at.is_some_and(|at| at <= now) {
            self.show_text();
        }
        if self.checkpoint_at.is_some_and(|at| at <= now) {
            needs_work = true;
            self.record(Vec::new());
        }
        if self.stale_tasks_due().is_some_and(|at| at <= now) {
            needs_work = true;
            self.settle_stale_tasks(now);
        }
        if self.sub_agents.expire_grace(now) {
            needs_work = true;
            self.queue_probe_needed = true;
            // The main agent did not resume: the Chat is quiet.
            self.views.history_changed();
        }
        if self.stop_deadline.is_some_and(|at| at <= now) {
            needs_work = true;
            self.stop_deadline = None;
            if self.stop.is_some() {
                self.stop = Some(StopState::Unconfirmed);
            }
        }
        if self.unconfirmed_deadline.is_some_and(|at| at <= now) {
            needs_work = true;
            self.queue_probe_needed = true;
            self.unconfirmed_deadline = None;
            if let Some(attempt_id) = self.unconfirmed_start.take() {
                self.delivery_unconfirmed(attempt_id);
            }
        }
        needs_work || self.views.last_live().is_none()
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
                self.views.publish_before_text(buffer.follows);
            }
            let buffer = &mut self.text[index];
            let update = ChatUpdate::Text {
                message_id: buffer.message_id.clone(),
                turn_id: buffer.turn_id.clone(),
                delta: buffer.text[buffer.shown..].to_owned(),
            };
            buffer.shown = buffer.text.len();
            self.views.broadcast(update);
        }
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
        self.record(vec![notice_observation(text, from_harness)]);
    }

    fn live(&mut self) -> ChatLive {
        let shared_failure = {
            let report = self.journal.confirmation();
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
            || self.sub_agents.grace_deadline().is_some()
            || self.wake_waiting()
            || self.sub_agents.sending_wake()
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
                runtime.sub_agent_input.direct_input()
            }),
            waking: self.sub_agents.grace_deadline().is_some()
                || self.wake_waiting()
                || self.sub_agents.sending_wake(),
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
            held: self.held(),
            held_idle: self.held_idle(),
            outstanding: self.outstanding(),
            // A failed drain blocks every Chat behind it, including one with
            // nothing of its own waiting to be saved.
            problem: match self.journal.failure().or(shared_failure.as_ref()) {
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
                Some(runtime) => runtime.settings.live(),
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

    fn bump_settings_revision(&mut self) {
        self.live_revisions.settings = self.live_revisions.settings.wrapping_add(1);
    }

    fn bump_all_live_revisions(&mut self) {
        self.live_revisions.settings = self.live_revisions.settings.wrapping_add(1);
        self.live_revisions.commands = self.live_revisions.commands.wrapping_add(1);
        self.live_revisions.context = self.live_revisions.context.wrapping_add(1);
        self.live_revisions.sub_agent_direct_input =
            self.live_revisions.sub_agent_direct_input.wrapping_add(1);
    }

    /// Zero-allocation pre-check against the last published `ChatLive` and cached revisions
    /// for heavy fields (`settings`, `commands`, `context`, `sub_agent_direct_input`).
    fn live_matches(&mut self) -> bool {
        self.retired_cleanup = self.lifecycle.watch_retired_runtime_cleanup(&self.chat_id);
        let can_retry_stop = self.retired_cleanup.is_some();
        let Some(runtime) = &self.runtime else {
            return false;
        };
        let Some((prev, prev_revs)) = self.views.last_live_with_revisions() else {
            return false;
        };
        if prev_revs != self.live_revisions || !prev.running {
            return false;
        }
        let sub_agent_starting = self.has_pending_sub_agent_start();
        if prev.sub_agent_starting != sub_agent_starting {
            return false;
        }
        let waking = self.sub_agents.grace_deadline().is_some()
            || self.wake_waiting()
            || self.sub_agents.sending_wake();
        if prev.waking != waking {
            return false;
        }
        let working = self.active.is_some()
            || !self.sub_agents.is_empty()
            || sub_agent_starting
            || waking
            || self.dispatching.is_some()
            || self.opening.is_some()
            || self.unconfirmed_start.is_some();
        let activity = if !self.interactions.is_empty() {
            Activity::WaitingForYou
        } else if working {
            Activity::Working
        } else {
            Activity::Idle
        };
        if prev.activity != activity
            || prev.sub_agents != self.sub_agents.len()
            || prev.background_tasks != self.background_tasks.len()
            || prev.delivery_unconfirmed != self.unconfirmed_start.is_some()
            || prev.saving != self.saving()
            || prev.stop != self.stop
            || prev.can_retry_stop != can_retry_stop
            || prev.held != self.held()
            || prev.held_idle != self.held_idle()
            || prev.outstanding != self.outstanding()
        {
            return false;
        }
        let opening = match (&self.opening, runtime) {
            _ if !working => None,
            (Some(opening), _) => Some(opening.origin),
            (None, runtime) if runtime.turns.is_empty() => Some(runtime.origin),
            _ => None,
        };
        if prev.opening != opening {
            return false;
        }
        let steering = self.active.as_ref().and_then(|_| self.steering());
        let steering_interrupts_tools = self.active.is_some()
            && runtime
                .capabilities
                .steering
                .behavior()
                .is_some_and(|steering| steering.interrupts_tools);
        let steering_images_refused = self.active.is_some() && self.images_refused(true);
        if prev.steering != steering
            || prev.steering_interrupts_tools != steering_interrupts_tools
            || prev.steering_images_refused != steering_images_refused
        {
            return false;
        }
        if prev.sending.len() != self.direct.len()
            || !prev
                .sending
                .iter()
                .zip(self.direct.iter())
                .all(|(id, (input, _))| id == &input.id)
        {
            return false;
        }
        if prev.prepared_queue_edits != self.prepared_queue_edits {
            return false;
        }
        let mut live_interactions = self
            .interactions
            .iter()
            .filter(|(_, live)| live.answering.is_none());
        for existing in &prev.interactions {
            let Some((id, live)) = live_interactions.next() else {
                return false;
            };
            if existing.interaction_id != *id || existing.kind != live.kind {
                return false;
            }
        }
        if live_interactions.next().is_some() {
            return false;
        }
        let report = self.journal.confirmation();
        let shared_failure = report
            .admission_failure
            .as_deref()
            .or(report.failure.as_deref());
        let failure = self
            .journal
            .failure()
            .map(String::as_str)
            .or(shared_failure);
        match failure {
            Some(detail) => match (&prev.problem, &self.problem) {
                (
                    Some(ChatProblem::StorageFailed {
                        detail: prev_detail,
                    }),
                    Some(ChatProblem::CleanupUnconfirmed { reason }),
                ) => {
                    const MIDDLE: &str = " Stopping the harness was not confirmed. Tools it started may still be running. ";
                    prev_detail.len() == detail.len() + MIDDLE.len() + reason.len()
                        && prev_detail.starts_with(detail)
                        && prev_detail[detail.len()..].starts_with(MIDDLE)
                        && prev_detail.ends_with(reason.as_str())
                }
                (
                    Some(ChatProblem::StorageFailed {
                        detail: prev_detail,
                    }),
                    _,
                ) => prev_detail == detail,
                _ => false,
            },
            None if self.unattended.is_none() && can_retry_stop => matches!(
                &prev.problem,
                Some(ChatProblem::CleanupUnconfirmed { reason })
                    if *reason == HostError::PermissionRestartCleanupUnconfirmed.to_string()
            ),
            None => prev.problem == self.problem,
        }
    }

    /// Stop must be visible and reach the Harness even when a history read would wait.
    fn publish_takeover_stop(&mut self, state: StopState) {
        self.stop = Some(state);
        let live = self.live();
        self.board
            .report(&self.chat_id, self.number, Some(live.clone()));
        self.views.publish_live(live, self.live_revisions);
    }

    /// Publishes history and changes to live state since the last call.
    fn publish(&mut self) {
        // Fast path: when nothing in `ChatLive` changed, skip building and deep-cloning it.
        let updated_live = if self.live_matches() {
            None
        } else {
            let live = self.live();
            let revs = self.live_revisions;
            let live_changed = self.views.last_live() != Some(&live);
            if live_changed {
                self.board
                    .report(&self.chat_id, self.number, Some(live.clone()));
                Some((live, revs))
            } else {
                self.views.sync_live_revisions(revs);
                None
            }
        };
        let progress = JournalProgress::new(
            self.journal.accepted_position(),
            &self.journal.confirmation(),
        );
        let history = HistorySource {
            chat_id: &self.chat_id,
            open: &self.open_workspace,
            done: &self.done,
        };
        self.views
            .publish(updated_live, progress, history, self.shutting_down, |id| {
                self.interactions.contains_key(id) || self.journal.resolution_pending(id)
            });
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
    use crate::persistence::{
        Confirmation, MAX_PENDING_BYTES, MemoryStore, PendingObservation, PendingStore,
    };
    use crate::testing::{FakeAdapter, Written};
    use std::path::Path;
    use ticketd_core::{ChatLink, ChatLinkKind, NewChat, WorkspaceSession};
    use ticketd_core::{ChatRuntimeLoss, Workspace};

    mod background;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn workspace_readback_does_not_starve_the_framed_harness_event_stream() {
        a_storage_stall_does_not_starve_the_framed_harness(StalledStorage::HistoryRead).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn journal_admission_does_not_starve_the_framed_harness_event_stream() {
        a_storage_stall_does_not_starve_the_framed_harness(StalledStorage::JournalAdmission).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn queue_checkout_does_not_starve_the_framed_harness_event_stream() {
        a_storage_stall_does_not_starve_the_framed_harness(StalledStorage::QueueCheckout).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_cold_attach_does_not_starve_the_framed_harness_event_stream() {
        a_storage_stall_does_not_starve_the_framed_harness(StalledStorage::Attach).await;
    }

    #[tokio::test]
    async fn stop_interrupts_while_a_claimed_send_is_stalled() {
        control_while_a_claimed_send_is_stalled(None).await;
    }

    #[tokio::test]
    async fn quit_and_off_close_the_harness_while_a_claimed_send_is_stalled() {
        for why in [StopReason::Quit, StopReason::TurnedOff] {
            control_while_a_claimed_send_is_stalled(Some(why)).await;
        }
    }

    async fn control_while_a_claimed_send_is_stalled(shutdown: Option<StopReason>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        let turn = NativeTurnId::new("active");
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

        let (entered, claimed) = oneshot::channel();
        let (release, stalled) = std::sync::mpsc::channel();
        let stalled = std::sync::Mutex::new(stalled);
        supervisor.journal.before_claimed_write = Some(Box::new(move || {
            entered.send(()).unwrap();
            stalled
                .into_inner()
                .unwrap()
                .recv_timeout(Duration::from_secs(12))
                .unwrap();
        }));
        let (commands, receiver) = CommandSender::channel(if shutdown.is_some() { 1 } else { 3 });
        supervisor.commands = receiver;
        let actor = tokio::spawn(supervisor.run());
        let (reply, mut receipt) = oneshot::channel();
        let command_id = Uuid::new_v4().to_string();
        let text = "Saved after the stop";
        commands
            .send(Command::Send {
                command_id: Some(command_id.clone()),
                text: text.into(),
                mode: SendMode::Auto,
                attachments: Vec::new(),
                change: None,
                note: None,
                admission: None,
                reply,
            })
            .await
            .unwrap();
        timeout(Duration::from_secs(3), claimed)
            .await
            .unwrap()
            .unwrap();
        let buffered = if shutdown.is_some() {
            commands.send(Command::Changed).await.unwrap();
            None
        } else {
            // These commands have reached the ordinary mailbox before the person presses Stop.
            let mut workspace = Workspace::open(&path).unwrap();
            let queued = workspace
                .save_chat_input(None, &chat.id, "Previously queued")
                .unwrap();
            let (reply, old_resume) = oneshot::channel();
            commands
                .send(Command::ResumeQueue(None, reply))
                .await
                .unwrap();
            let (reply, old_send_now) = oneshot::channel();
            commands
                .send(Command::SendQueuedNow {
                    message_id: queued.id,
                    reply,
                })
                .await
                .unwrap();
            let (reply, old_send) = oneshot::channel();
            commands
                .send(Command::Send {
                    command_id: Some("older-buffered-auto".into()),
                    text: "Buffered before Stop".into(),
                    mode: SendMode::Auto,
                    attachments: Vec::new(),
                    change: None,
                    note: None,
                    admission: None,
                    reply,
                })
                .await
                .unwrap();
            Some((old_resume, old_send_now, old_send))
        };
        assert_eq!(commands.ordinary.capacity(), 0);
        if let Some(why) = shutdown {
            fake.script_interrupt(InterruptOutcome::Unconfirmed);
            let (reply, finished) = oneshot::channel();
            commands.send(Command::Shutdown(why, reply)).await.unwrap();
            let warning = timeout(Duration::from_secs(3), finished)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(warning.contains("Workspace operation"), "{warning}");
            assert!(fake.written().contains(&Written::Close(generation)));
        } else {
            let (reply, finished) = oneshot::channel();
            commands.send(Command::StopOrdinary(reply)).await.unwrap();
            assert!(
                timeout(Duration::from_secs(3), finished)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap()
            );
            timeout(Duration::from_secs(3), async {
                while !fake.written().iter().any(|command| matches!(command, Written::Interrupt(request) if request.expected_turn == turn)) {
                    tokio::task::yield_now().await;
                }
            }).await.unwrap();
            assert!(
                fake.emit(EventKind::TurnEnded {
                    turn,
                    outcome: TurnOutcome::Interrupted,
                    submissions: Vec::new()
                })
                .await
            );
        }

        assert!(matches!(
            receipt.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        release.send(()).unwrap();
        let first = timeout(Duration::from_secs(3), receipt)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let workspace = Workspace::open(&path).unwrap();
        let replay = workspace
            .replay_chat_input_replacing(&command_id, &chat.id, text, &[], &[])
            .unwrap()
            .unwrap();
        assert_eq!(first, replay);
        assert!(
            workspace
                .chat_queue(&chat.id)
                .unwrap()
                .iter()
                .any(|item| item.text == text)
        );
        if let Some((old_resume, old_send_now, old_send)) = buffered {
            for answer in [old_resume, old_send_now] {
                let result = timeout(Duration::from_secs(5), answer)
                    .await
                    .unwrap()
                    .unwrap();
                assert!(
                    matches!(result, Err(HostError::Core(Error::Chat(reason))) if reason.contains("newer Stop"))
                );
            }
            let buffered = timeout(Duration::from_secs(5), old_send)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let replay = workspace
                .replay_chat_input_replacing(
                    "older-buffered-auto",
                    &chat.id,
                    "Buffered before Stop",
                    &[],
                    &[],
                )
                .unwrap()
                .unwrap();
            assert_eq!(buffered, replay);
            timeout(Duration::from_secs(5), async {
                while !workspace.chat(&chat.id).unwrap().queue_paused {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            assert!(
                workspace
                    .chat_queue(&chat.id)
                    .unwrap()
                    .iter()
                    .any(|item| item.text == "Buffered before Stop")
            );
            assert!(
                !fake
                    .written()
                    .iter()
                    .any(|command| matches!(command, Written::Submit(_)))
            );

            // A later explicit Resume can release the saved input after the Stop settles.
            timeout(Duration::from_secs(5), async {
                loop {
                    let (reply, fresh_resume) = oneshot::channel();
                    commands
                        .send(Command::ResumeQueue(None, reply))
                        .await
                        .unwrap();
                    match fresh_resume.await.unwrap() {
                        Ok(()) => break,
                        Err(HostError::Working) => {
                            tokio::time::sleep(Duration::from_millis(10)).await
                        }
                        Err(error) => panic!("fresh Resume failed: {error}"),
                    }
                }
            })
            .await
            .unwrap();
            timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
                .await
                .unwrap();
            fake.script_interrupt(InterruptOutcome::Unconfirmed);
        } else {
            assert!(
                !fake
                    .written()
                    .iter()
                    .any(|command| matches!(command, Written::Submit(_)))
            );
        }
        drop(commands);
        timeout(Duration::from_secs(8), actor)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_permission_lookup_preserves_the_choice_without_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        let (mut supervisor, chat) = supervisor_with(path, fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        supervisor
            .record_effective_settings(serde_json::json!({ "permission": "full" }).to_string())
            .unwrap();
        supervisor.wait_for_save().await.unwrap();

        let open_workspace = supervisor.open_workspace.clone();
        let (entered, mut checkout) = oneshot::channel();
        let (release, stalled) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(Some((entered, stalled)));
        supervisor.open_workspace = Arc::new(move || {
            if let Some((entered, stalled)) = gate.lock().unwrap().take() {
                entered.send(()).unwrap();
                stalled.recv_timeout(Duration::from_secs(12)).unwrap();
            }
            open_workspace()
        });
        let reopening = tokio::spawn(async move {
            supervisor.reopen_for_permission("ask".into()).await;
            supervisor
        });
        let wall_deadline = std::time::Instant::now() + Duration::from_secs(5);
        while matches!(
            checkout.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ) {
            assert!(
                std::time::Instant::now() < wall_deadline,
                "checkout did not start"
            );
            tokio::task::yield_now().await;
        }
        assert!(fake.written().contains(&Written::Close(generation)));
        tokio::time::advance(CLOSE_TIMEOUT).await;
        let finished = timeout(Duration::from_secs(1), reopening).await;
        release.send(()).unwrap();
        let mut supervisor = finished.unwrap().unwrap();
        assert_eq!(fake.opens().len(), 1);
        assert!(supervisor.permissions.restart_pending());
        assert_eq!(
            supervisor.permissions.start_picks().permission.as_deref(),
            Some("ask")
        );
        supervisor.wait_for_save().await.unwrap();
        let settings = supervisor
            .core(|workspace| workspace.chat(&chat.id))
            .unwrap()
            .effective_settings
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&settings).unwrap()["permission"],
            "ask"
        );
    }

    #[tokio::test]
    async fn an_attach_refreshes_a_snapshot_older_than_the_adopted_history() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let first = supervisor
            .core(|core| {
                core.record_chat_observations(
                    &chat.id,
                    vec![observed_tool("previous", ChatToolState::Completed)],
                )?;
                core.chat_history_window(&chat.id, 1, None, false)
            })
            .unwrap();
        let start = first.items.first().unwrap().position();
        let latest = supervisor
            .core(|core| {
                core.record_chat_observations(
                    &chat.id,
                    vec![observed_tool("current", ChatToolState::Completed)],
                )?;
                core.chat_history_window(&chat.id, 1, Some(start), true)
            })
            .unwrap();
        supervisor.views.remember_snapshot(&latest, 0, |_| false);

        let (reply, mut result) = oneshot::channel();
        supervisor.complete_attach(
            Some(AttachRequest {
                start: Some(start),
                load_earlier: true,
                reply,
            }),
            0,
            Ok(AttachSnapshot::Workspace(Box::new(first))),
        );
        assert!(matches!(
            result.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        let (request, committed, snapshot) = supervisor.views.next_attach().await;
        supervisor.complete_attach(request, committed, snapshot);
        let (view, _) = result.await.unwrap().unwrap();
        assert_eq!(view.snapshot.sequence, latest.sequence);
        assert_eq!(view.snapshot.items, latest.items);
    }

    #[derive(PartialEq, Eq)]
    enum StalledStorage {
        HistoryRead,
        JournalAdmission,
        QueueCheckout,
        Attach,
    }

    async fn a_storage_stall_does_not_starve_the_framed_harness(storage: StalledStorage) {
        use crate::json_rpc::{CallOutcome, Connection, Incoming, Options, Peer, Response};

        struct StreamingHarness;
        impl Peer for StreamingHarness {
            type Call = ();

            fn replied(&mut self, (): (), _: &crate::json_rpc::Reply, _: bool) -> Vec<EventKind> {
                Vec::new()
            }

            fn received(&mut self, frame: Incoming) -> (Vec<EventKind>, Option<Response>) {
                let events = match frame {
                    Incoming::Notification { method, .. } if method.starts_with("checkpoint-") => {
                        vec![EventKind::MessageCompleted {
                            turn: NativeTurnId::new("turn"),
                            item: NativeItemId::new(method.clone()),
                            text: method,
                        }]
                    }
                    Incoming::Notification { method, .. } if method == "queue-checkout" => {
                        vec![EventKind::CommandsListed(Vec::new())]
                    }
                    Incoming::Notification { .. } => vec![EventKind::TextDelta {
                        turn: NativeTurnId::new("turn"),
                        item: NativeItemId::new("item"),
                        text: ".".to_owned(),
                    }],
                    _ => Vec::new(),
                };
                (events, None)
            }

            fn disconnected(&mut self) {}
        }

        let dir = tempfile::tempdir().unwrap();
        let store = AdmissionGate::default();
        let (stall, batches) = (store.stall.clone(), store.committed_batches.clone());
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) =
            supervisor_with_store(path, FakeAdapter::codex(), Box::new(store));
        let generation = open(&mut supervisor, &chat).await;
        if storage != StalledStorage::QueueCheckout {
            supervisor.on_event(Some(RuntimeEvent {
                generation,
                kind: EventKind::TurnStarted {
                    turn: NativeTurnId::new("turn"),
                    origin: None,
                },
            }));
        }
        supervisor.wait_for_save().await.unwrap();
        let _history_view = if storage == StalledStorage::HistoryRead {
            let view = supervisor.attach(None, false).await.unwrap();
            supervisor.views.history_changed();
            Some(view)
        } else {
            None
        };

        if storage == StalledStorage::Attach {
            // Hold the Attach checkout specifically. Queue reads have their own seam.
            supervisor.queue_read_retry_at = Some(Instant::now() + Duration::from_secs(60));
        }

        let open = supervisor.open_workspace.clone();
        let (entered, waiting) = oneshot::channel();
        let (release, gate) = std::sync::mpsc::channel();
        if storage == StalledStorage::JournalAdmission {
            *stall.lock().unwrap() = Some((entered, gate));
        } else {
            let gate = std::sync::Mutex::new(Some((entered, gate)));
            supervisor.open_workspace = Arc::new(move || {
                let stall = gate.lock().unwrap().take();
                if let Some((entered, gate)) = stall {
                    let _ = entered.send(());
                    let _ = gate.recv_timeout(Duration::from_secs(8));
                }
                open()
            });
        }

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
        let (commands, receiver) = CommandSender::channel(1);
        supervisor.commands = receiver;
        let actor = tokio::spawn(supervisor.run());

        let progress = "{\"method\":\"progress\"}\n";
        let mut attach_result = None;
        if storage == StalledStorage::Attach {
            let (reply, result) = oneshot::channel();
            commands
                .send(Command::Attach {
                    start: None,
                    load_earlier: false,
                    reply,
                })
                .await
                .unwrap();
            attach_result = Some(result);
        } else if storage == StalledStorage::JournalAdmission {
            harness.send("{\"method\":\"checkpoint-first\"}\n").await;
        } else if storage == StalledStorage::QueueCheckout {
            harness.send("{\"method\":\"queue-checkout\"}\n").await;
        } else {
            harness.send(progress).await;
        }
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
        if storage == StalledStorage::JournalAdmission {
            harness.send("{\"method\":\"checkpoint-second\"}\n").await;
        }
        harness
            .send(&format!("{{\"id\":{id},\"result\":true}}\n"))
            .await;

        let reply = timeout(Duration::from_secs(2), request).await;
        let _ = release.send(());
        assert!(matches!(
            reply,
            Ok(Ok(CallOutcome::Reply(serde_json::Value::Bool(true))))
        ));
        if let Some(result) = attach_result {
            let (view, _) = timeout(Duration::from_secs(2), result)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(view.snapshot.chat.id, chat.id);
        }
        if storage == StalledStorage::JournalAdmission {
            // While the head was held, neither checkpoint could pass it. The
            // real framed transport kept processing events all the way to the reply.
            let accepted = || {
                batches
                    .lock()
                    .unwrap()
                    .iter()
                    .flat_map(|batch| &batch.observations)
                    .filter_map(|observation| match observation {
                        ChatObservation::AssistantText { text, .. }
                            if text.starts_with("checkpoint-") =>
                        {
                            Some(text.clone())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            timeout(Duration::from_secs(3), async {
                while accepted().len() < 2 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(accepted(), ["checkpoint-first", "checkpoint-second"]);
        }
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
        let (_view, _updates) = supervisor.attach(None, false).await.unwrap();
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
        supervisor.publish();
        timeout(Duration::from_secs(2), started)
            .await
            .unwrap()
            .unwrap();

        let (commands, receiver) = CommandSender::channel(1);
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

    #[tokio::test(start_paused = true)]
    async fn a_turn_failure_pauses_the_queue_during_an_earlier_resume_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        let turn = NativeTurnId::new("turn-1");
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::TurnStarted {
                turn: turn.clone(),
                origin: None,
            },
        }));
        supervisor.wait_for_save().await.unwrap();

        let workspace = Workspace::open(&path).unwrap();
        let open_workspace = supervisor.open_workspace.clone();
        let (entered, mut waiting) = oneshot::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(Some((entered, gate)));
        supervisor.open_workspace = Arc::new(move || {
            if let Some((entered, gate)) = gate.lock().unwrap().take() {
                entered.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            open_workspace()
        });

        let (resumed, ()) = tokio::join!(supervisor.resume_queue(None), async {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while matches!(waiting.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "Resume never checked out"
                );
                tokio::task::yield_now().await;
            }
            assert!(
                fake.emit(EventKind::TurnEnded {
                    turn,
                    outcome: TurnOutcome::Failed(Problem {
                        kind: crate::ProblemKind::Other,
                        message: "the turn failed".into(),
                        detail: None,
                        resets_at: None,
                    }),
                    submissions: Vec::new(),
                })
                .await
            );
            while !workspace.chat(&chat.id).unwrap().queue_paused {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the pause never committed"
                );
                tokio::task::yield_now().await;
            }
            release.send(()).unwrap();
        });

        resumed.unwrap();
        assert!(workspace.chat(&chat.id).unwrap().queue_paused);
        assert!(supervisor.queue_start.is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_slow_input_checkout_cannot_write_after_its_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let open = supervisor.open_workspace.clone();
        let (entered, waiting) = oneshot::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let stall = std::sync::Mutex::new(Some((entered, gate)));
        supervisor.open_workspace = Arc::new(move || {
            let gate = stall.lock().unwrap().take();
            if let Some((entered, release)) = gate {
                let _ = entered.send(());
                let _ = release.recv_timeout(Duration::from_secs(5));
            }
            open()
        });
        let input = Arc::new(UserInput {
            command_id: Some("queue-request".into()),
            text: "one queued input".into(),
            attachments: Vec::new(),
            change: None,
            note: None,
        });
        let first = input.clone();
        let pending = tokio::spawn(async move {
            let result = supervisor.send(SendMode::Queue, first).await;
            (supervisor, result)
        });
        timeout(Duration::from_secs(1), waiting)
            .await
            .unwrap()
            .unwrap();
        let (mut supervisor, failure) = timeout(Duration::from_secs(1), pending)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(failure, Err(HostError::Working)));
        release.send(()).unwrap();
        timeout(Duration::from_secs(2), async {
            while supervisor.journal.input_checkout_running() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(
            supervisor
                .core(|core| core.chat_queue(&chat.id))
                .unwrap()
                .is_empty()
        );
        let receipt = supervisor
            .send(SendMode::Queue, input.clone())
            .await
            .unwrap();
        assert_eq!(
            supervisor.send(SendMode::Queue, input).await.unwrap(),
            receipt
        );
        let queue = supervisor.core(|core| core.chat_queue(&chat.id)).unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].id, receipt.id);
    }

    async fn send_text(
        supervisor: &mut Supervisor,
        text: &str,
        mode: SendMode,
    ) -> ChatInputReceipt {
        supervisor
            .send(
                mode,
                Arc::new(UserInput {
                    command_id: None,
                    text: text.to_owned(),
                    attachments: Vec::new(),
                    change: None,
                    note: None,
                }),
            )
            .await
            .unwrap()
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
            crate::test_hooks::warm_opener(&path),
            lifecycle.clone(),
            reader,
            store,
        );
        let monitor = Arc::new(crate::HarnessMonitor::new(
            Vec::new(),
            crate::cli::Locator::shared(),
        ));
        let (supervisor, _) = Supervisor::new(
            &chat,
            persistence,
            Some(Arc::new(fake)),
            None,
            Arc::new(Board::new()),
            monitor,
            None,
            lifecycle,
        );
        (supervisor, chat)
    }

    type StorageStall = (oneshot::Sender<()>, std::sync::mpsc::Receiver<()>);

    #[derive(Default)]
    struct AdmissionGate {
        stall: Arc<std::sync::Mutex<Option<StorageStall>>>,
        blocked: Arc<AtomicBool>,
        store: MemoryStore,
        committed_batches: Arc<std::sync::Mutex<Vec<Arc<ChatObservationBatch>>>>,
    }

    impl PendingStore for AdmissionGate {
        fn accept(&mut self, generation: u64, batch: &ChatObservationBatch) -> Result<u64, Error> {
            self.check_writable()?;
            let stall = self.stall.lock().unwrap().take();
            if let Some((entered, release)) = stall {
                let _ = entered.send(());
                let _ = release.recv_timeout(Duration::from_secs(8));
                self.check_writable()?;
            }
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

    #[tokio::test]
    async fn a_start_asked_while_a_failed_one_is_still_saving_waits_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = AdmissionGate::default();
        let stall = store.stall.clone();
        let (mut supervisor, _) = supervisor_with_store(
            dir.path().join("workspace.sqlite3"),
            FakeAdapter::codex(),
            Box::new(store),
        );
        let (entered, waiting) = oneshot::channel();
        let (release, resume) = std::sync::mpsc::channel();
        *stall.lock().unwrap() = Some((entered, resume));
        supervisor.require_codex_reopen();
        waiting.await.unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            release.send(()).unwrap();
        });

        let (reply, answer) = oneshot::channel();
        supervisor
            .prepare_first_send(StartSettings::default(), reply)
            .await;
        let opened = supervisor.finished_open.recv().await.unwrap();
        supervisor.on_opened(opened).await;

        answer.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn continue_after_a_lost_process_opens_a_new_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) =
            supervisor_with(dir.path().join("workspace.sqlite3"), FakeAdapter::codex());
        let generation = open(&mut supervisor, &chat).await;
        for kind in [
            EventKind::TurnStarted {
                turn: NativeTurnId::new("turn"),
                origin: None,
            },
            EventKind::RuntimeLost {
                exit_code: None,
                diagnostics: "the process is gone".into(),
            },
        ] {
            supervisor.on_event(Some(RuntimeEvent { generation, kind }));
            supervisor.wait_for_save().await.unwrap();
        }
        let turn = supervisor
            .core(|core| core.chat_latest_turn(&chat.id))
            .unwrap()
            .unwrap();

        supervisor.continue_interrupted(turn.id).await.unwrap();
        let chat = supervisor.core(|core| core.chat(&chat.id)).unwrap();

        assert!(supervisor.continue_prompt_if_due(&chat));
        assert!(supervisor.opening.is_some());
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
        let position = supervisor.journal.accepted_position() + 1;
        supervisor.journal.set_accepted_position(position);
        supervisor.views.admitted(position, &batch);
    }

    #[tokio::test]
    async fn a_first_streamed_fragment_stays_between_its_earlier_and_later_steps() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _) = supervisor(dir.path().join("workspace.sqlite3"));
        let (_, mut updates) = supervisor.attach(None, false).await.unwrap();
        queue_preview(
            &mut supervisor,
            vec![observed_tool("first", ChatToolState::Completed)],
        );
        let (_confirmation, receiver) = watch::channel(Confirmation {
            waiting_for_workspace: true,
            ..Confirmation::default()
        });
        supervisor.journal.set_confirmations(receiver);
        supervisor.text.push(TextBuffer {
            message_id: "message".into(),
            turn_id: "turn".into(),
            text: "response".into(),
            follows: supervisor.journal.accepted_position(),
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
        let (_, _earlier) = supervisor.attach(None, false).await.unwrap();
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
        let (late, mut updates) = supervisor.attach(None, false).await.unwrap();
        assert!(late.snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Tool(tool) if tool.id == "step" && tool.state == ChatToolState::Completed
        )));
        supervisor.views.publish_previews_through(2);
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
        supervisor.journal.set_confirmations(receiver);
        supervisor.on_confirmation(report);
        supervisor.publish();
        if supervisor.views.reading_history() {
            let saved = supervisor.finished.recv().await.unwrap();
            supervisor.on_done(saved);
        }
        supervisor.views.broadcast(ChatUpdate::Resync);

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
        let (view, _updates) = supervisor.attach(None, false).await.unwrap();
        let mut snapshot = view.snapshot;
        snapshot.earlier = true;
        supervisor.views.remember_snapshot(&snapshot, 0, |_| false);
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
        supervisor.journal.set_confirmations(receiver);
        let checkout_attempted = Arc::new(AtomicBool::new(false));
        let checkout = checkout_attempted.clone();
        supervisor.open_workspace = Arc::new(move || {
            checkout.store(true, Ordering::SeqCst);
            Err(Error::NoDataDirectory)
        });
        supervisor.views.history_changed();
        supervisor.pump().await;
        let (late, _) = supervisor.attach(None, false).await.unwrap();
        let start = late.snapshot.items.first().unwrap().position();
        let (resynced, _) = supervisor.attach(Some(start), false).await.unwrap();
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
                        harness: None,
                        native_session_id: None,
                    }],
                )
            })
            .unwrap();
        let (_, mut updates) = supervisor.attach(None, false).await.unwrap();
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
            supervisor.views.admitted(position, &batch);
        }
        supervisor.journal.set_accepted_position(2);
        supervisor
            .core(|core| core.record_chat_observations(&chat.id, first))
            .unwrap();
        let report = Confirmation {
            committed: 1,
            waiting_for_workspace: true,
            ..Confirmation::default()
        };
        let (confirmation, receiver) = watch::channel(report.clone());
        supervisor.journal.set_confirmations(receiver);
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

        assert_eq!(supervisor.views.retired_through(), 1);
        let cursor = supervisor.views.cursor();
        let (late, _) = supervisor.attach(None, false).await.unwrap();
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
                            harness: None,
                            native_session_id: None,
                        }],
                    )
                })
                .unwrap();
            let (attached, _earlier) = supervisor.attach(None, false).await.unwrap();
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
            supervisor.journal.set_accepted_position(1);
            supervisor.views.admitted(1, &batch);
            queue_preview(
                &mut supervisor,
                vec![observed_tool("later", ChatToolState::Completed)],
            );

            let (pending, _updates) = supervisor.attach(None, false).await.unwrap();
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
            supervisor.journal.set_confirmations(receiver);
            supervisor.on_confirmation(report);
            supervisor.open_workspace = Arc::new(|| Err(Error::NoDataDirectory));
            supervisor.publish();
            assert_eq!(supervisor.views.retired_through(), 1);
            let (late, _) = supervisor.attach(None, false).await.unwrap();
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
        let (_, updates) = supervisor.attach(None, false).await.unwrap();
        drop(updates);
        for (position, id, state, output) in [
            (1, "first", ChatToolState::Completed, "saved"),
            (2, "first", ChatToolState::Running, "partial"),
            (3, "first", ChatToolState::Completed, "saved"),
            (4, "second", ChatToolState::Completed, "pending"),
        ] {
            let batch = ChatObservationBatch::new(
                chat.id.clone(),
                vec![ChatObservation::Tool {
                    tool_id: id.into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    name: id.into(),
                    input: String::new(),
                    state,
                    output: Some(output.into()),
                }],
            );
            supervisor.views.admitted(position, &batch);
        }
        supervisor.journal.set_accepted_position(4);
        let (_confirmation, receiver) = watch::channel(Confirmation {
            committed: 1,
            ..Confirmation::default()
        });
        supervisor.journal.set_confirmations(receiver);
        let cursor = supervisor.views.cursor();
        supervisor.publish();
        assert_eq!(supervisor.views.retired_through(), 1);
        let mut snapshot = supervisor.views.cached_window(None).unwrap();
        let tools = |snapshot: &ticketd_core::ChatSnapshot| {
            snapshot
                .items
                .iter()
                .filter_map(|item| match item {
                    ChatItem::Tool(tool) => Some((tool.id.clone(), tool.output.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(snapshot.sequence, cursor);
        assert_eq!(
            tools(&snapshot),
            [("first".to_owned(), Some("saved".to_owned()))]
        );
        let preview_tool_ids = supervisor.views.overlay(&mut snapshot, std::iter::empty());
        assert_eq!(
            tools(&snapshot),
            [
                ("first".to_owned(), Some("saved".to_owned())),
                ("second".to_owned(), Some("pending".to_owned())),
            ]
        );
        assert_eq!(preview_tool_ids, HashSet::from(["second".to_owned()]));
    }

    #[tokio::test]
    async fn storage_recovery_clears_an_admission_failure_after_reads_return() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, _) = supervisor(dir.path().join("workspace.sqlite3"));
        supervisor.unattended = Some(UnattendedChat::new(
            crate::Unattended {
                agent: Some("fixture-agent".into()),
                run_id: "run-1".to_owned(),
                model: None,
                tools: ticketd_core::AutomationAgentTools::default(),
                turn_limit: 1,
                for_step: false,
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
            supervisor.recover_storage().await,
            Err(HostError::StorageFailed(_))
        ));
        assert!(matches!(
            supervisor.live().problem,
            Some(ChatProblem::StorageFailed { .. })
        ));
        assert!(supervisor.journal.failure().is_none());

        supervisor.open_workspace = opener;
        supervisor.recover_storage().await.unwrap();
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

        logs.with_default(|| supervisor.mark_storage_failed(&error));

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
        supervisor.on_opened(opened).await;
        generation
    }

    #[tokio::test(start_paused = true)]
    async fn a_sub_agent_run_that_changes_during_checkout_never_receives_the_saved_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let fake = FakeAdapter::codex();
        let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
        let generation = open(&mut supervisor, &chat).await;
        let started = |run: &str| {
            EventKind::SubAgentStarted(crate::SubAgentStart {
                sub_agent: NativeSubAgentId::new("child"),
                run: Some(run.into()),
                parent: None,
                tool: None,
                started_by_person: false,
                background: true,
                native: serde_json::json!({"description": "Worker"}),
            })
        };
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: started("run-1"),
        }));
        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::SubAgentDirectInput {
                sub_agent: NativeSubAgentId::new("child"),
                available: true,
            },
        }));
        supervisor.wait_for_save().await.unwrap();

        let workspace = Workspace::open(&path).unwrap();
        let open_workspace = supervisor.open_workspace.clone();
        let (entered, mut waiting) = oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(Some((entered, blocked)));
        supervisor.open_workspace = Arc::new(move || {
            let gate = gate.lock().unwrap().take();
            if let Some((entered, blocked)) = gate {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            open_workspace()
        });
        let (reply, mut answered) = oneshot::channel();
        let sending = supervisor.on_command(Command::SendSubAgent {
            native_id: "child".into(),
            text: "Only for the first run".into(),
            reply,
        });
        let changed = async {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while matches!(waiting.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the input checkout never began"
                );
                tokio::task::yield_now().await;
            }
            assert!(fake.emit(started("run-2")).await);
            while !workspace
                .chat_snapshot(&chat.id, 50)
                .unwrap()
                .sub_agents
                .iter()
                .any(|agent| {
                    agent.latest().and_then(|run| run.native_run_id.as_deref()) == Some("run-2")
                })
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the new run did not pass the held checkout"
                );
                tokio::task::yield_now().await;
            }
            release.send(()).unwrap();
        };
        tokio::join!(sending, changed);
        // The test invoked the command directly. Service admission as the
        // supervisor loop would before it can send the committed reply.
        supervisor.wait_for_save().await.unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let refused = loop {
            match answered.try_recv() {
                Ok(reply) => break reply,
                Err(oneshot::error::TryRecvError::Empty) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "the stale input was never settled"
                    );
                    tokio::task::yield_now().await;
                }
                Err(error) => panic!("the stale input lost its caller reply: {error}"),
            }
        };
        assert!(matches!(
            refused,
            Err(HostError::SubAgentInputRefused(Refusal::TurnMismatch { active: Some(run) }))
                if run == NativeTurnId::new("run-2")
        ));
        assert!(!workspace.chat_snapshot(&chat.id, 50).unwrap().items.iter().any(|item| {
            matches!(item, ChatItem::Message(message) if message.text == "Only for the first run")
        }));
    }

    #[tokio::test]
    async fn close_cancels_initial_open_while_its_workspace_checkout_waits() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let open_workspace = supervisor.open_workspace.clone();
        let (entered, waiting) = oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let gate = std::sync::Mutex::new(Some((entered, blocked)));
        supervisor.open_workspace = Arc::new(move || {
            let gate = gate.lock().unwrap().take();
            if let Some((entered, blocked)) = gate {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(10)).map_err(|_| {
                    Error::ChatJournal("initial open did not yield during checkout".into())
                })?;
                return Err(Error::ChatJournal(
                    "test released the cancelled checkout".into(),
                ));
            }
            open_workspace()
        });
        let (reply, result) = oneshot::channel();

        supervisor.open(
            &chat,
            SessionStart::New,
            ChatSessionOrigin::New,
            None,
            Some(reply),
        );
        waiting.await.unwrap();
        assert_eq!(supervisor.stop_runtime(StopReason::TurnedOff).await, None);
        assert!(matches!(result.await.unwrap(), Err(HostError::Quitting)));
        release.send(()).unwrap();
        assert!(supervisor.opening.is_none());
        assert!(supervisor.runtime.is_none());
    }

    #[tokio::test]
    async fn stale_context_completion_cannot_release_pending_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        send_text(&mut supervisor, "queued reply", SendMode::Auto).await;
        let latest = supervisor
            .links
            .begin_read(ContextRefreshScope::NextTurn)
            .unwrap();

        supervisor.on_done(Done::Context {
            generation,
            request: Uuid::new_v4(),
            silent_link_seq: Some(0),
            context: Ok(Some("old links".to_owned())),
            withdrawn: Vec::new(),
        });
        supervisor.pump().await;
        assert!(supervisor.dispatching.is_none());
        assert_eq!(supervisor.links.current_read(), Some(latest));

        supervisor.on_done(Done::Context {
            generation,
            request: latest,
            silent_link_seq: Some(0),
            context: Ok(Some("new links".to_owned())),
            withdrawn: Vec::new(),
        });
        supervisor.pump().await;
        assert_eq!(supervisor.links.pending_text(), Some("new links"));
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
        supervisor.context = Some(Arc::new(|_, _| Ok(Some("linked: T-1".to_owned()))));
        supervisor
            .runtime
            .as_mut()
            .unwrap()
            .links
            .set_delivered("linked: T-1");
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().links.seen_silent_seq(),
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
        assert_eq!(supervisor.links.next_text(), Some("linked: T-1"));
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().links.seen_silent_seq(),
            Some(first_seq)
        );

        // Next LinksChanged sees seen (first_seq) != refresh (second_seq), so even unchanged text re-injects
        // once and then catches up to second_seq.
        let _ = supervisor.links.take_for_dispatch();
        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let next = supervisor.finished.recv().await.unwrap();
        supervisor.on_done(next);
        assert_eq!(supervisor.links.next_text(), Some("linked: T-1"));
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().links.seen_silent_seq(),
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
        supervisor.context = Some(Arc::new(|_, _| Ok(None)));
        supervisor
            .runtime
            .as_mut()
            .unwrap()
            .links
            .set_delivered("linked: T-1");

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
        let first_req = supervisor.links.current_read().expect("a context read");
        supervisor.on_done(Done::Context {
            generation,
            request: first_req,
            silent_link_seq: Some(silent_seq),
            context: Err("transient storage error".to_owned()),
            withdrawn: Vec::new(),
        });
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().links.seen_silent_seq(),
            Some(0)
        );
        assert_eq!(supervisor.links.next_text(), None);

        // Clear retry backoff for immediate retry and verify the pending silent change still triggers injection.
        supervisor.links.clear_retry();
        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let retry_req = supervisor.links.current_read().expect("a context read");
        supervisor.on_done(Done::Context {
            generation,
            request: retry_req,
            silent_link_seq: Some(silent_seq),
            context: Ok(Some("linked: T-1".to_owned())),
            withdrawn: Vec::new(),
        });
        assert_eq!(supervisor.links.next_text(), Some("linked: T-1"));
        assert_eq!(
            supervisor.runtime.as_ref().unwrap().links.seen_silent_seq(),
            Some(silent_seq)
        );
    }

    #[tokio::test]
    async fn links_changed_without_silent_link_change_skips_unchanged_context_even_after_command_changed()
     {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor.context = Some(Arc::new(|_, _| Ok(None)));
        supervisor
            .runtime
            .as_mut()
            .unwrap()
            .links
            .set_delivered("linked: T-1");

        // Unrelated Command::Changed (e.g., rename/mute/branch/sub-agent link) must not force re-injection.
        supervisor.on_command(Command::Changed).await;
        supervisor.refresh_context(ContextRefreshScope::NextTurn);
        let req = supervisor.links.current_read().expect("a context read");
        supervisor.on_done(Done::Context {
            generation,
            request: req,
            silent_link_seq: Some(0),
            context: Ok(Some("linked: T-1".to_owned())),
            withdrawn: Vec::new(),
        });
        assert_eq!(supervisor.links.next_text(), None);
    }

    #[tokio::test]
    async fn rejected_submission_keeps_newer_link_context_for_the_next_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor.links.set("old links".to_owned(), None);
        send_text(&mut supervisor, "reply", SendMode::Auto).await;
        supervisor.pump().await;
        supervisor.dispatching.as_mut().unwrap().early_rejection =
            Some("harness rejected the request".to_owned());
        let latest = supervisor
            .links
            .begin_read(ContextRefreshScope::NextTurn)
            .unwrap();
        supervisor.on_done(Done::Context {
            generation,
            request: latest,
            silent_link_seq: Some(0),
            context: Ok(Some("new links".to_owned())),
            withdrawn: Vec::new(),
        });
        supervisor.on_dispatched(DispatchOutcome::Written);

        supervisor.wait_for_save().await.unwrap();
        supervisor.resume_queue(None).await.unwrap();
        supervisor.pump().await;
        assert_eq!(supervisor.links.pending_text(), Some("new links"));
    }

    #[tokio::test(start_paused = true)]
    async fn closing_while_initial_context_is_blocked_cancels_the_open() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let fake = FakeAdapter::codex();
        supervisor.adapter = Some(Arc::new(fake.clone()));
        let (entered, mut reading) = mpsc::unbounded_channel();
        let (released, mut finished) = mpsc::unbounded_channel();
        supervisor.context = Some(Arc::new(move |_, _| {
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
                agent: Some("fixture-agent".into()),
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
                for_step: false,
            },
            Arc::new(tokio::sync::Mutex::new(())),
            automation.workspace_generation,
        ));
        let generation = open(&mut automation, &chat).await;
        sub_agent_finishes_at_rest(&mut automation, generation).await;
        assert!(automation.dispatching.is_none());
        assert!(!automation.sub_agents.finished_waiting());
        assert!(!automation.sub_agents.sending_wake());
    }

    #[tokio::test(start_paused = true)]
    async fn a_harness_that_resumes_the_main_agent_itself_is_not_woken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor_with(path, FakeAdapter::claude());
        let generation = open(&mut supervisor, &chat).await;
        sub_agent_finishes_at_rest(&mut supervisor, generation).await;
        assert!(supervisor.dispatching.is_none());
        assert!(!supervisor.sub_agents.finished_waiting());
        // Claude Code's own wake is waited for instead.
        assert!(supervisor.sub_agents.grace_deadline().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_revoked_codex_profile_keeps_queued_input_and_requires_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor(path.clone());
        let _generation = open(&mut supervisor, &chat).await;
        let input = supervisor
            .send(
                SendMode::Auto,
                Arc::new(UserInput {
                    command_id: None,
                    text: "keep this".into(),
                    attachments: Vec::new(),
                    change: None,
                    note: None,
                }),
            )
            .await
            .unwrap();
        supervisor.pump().await;
        assert!(supervisor.dispatching.is_some());
        supervisor.on_dispatched(DispatchOutcome::NotSent(Refusal::CodexAccountUnavailable));
        supervisor.wait_for_save().await.unwrap();
        let workspace = Workspace::open(&path).unwrap();
        assert!(workspace.chat(&chat.id).unwrap().queue_paused);
        assert_eq!(workspace.chat_queue(&chat.id).unwrap()[0].id, input.id);
        assert!(matches!(
            supervisor.problem,
            Some(ChatProblem::OpenFailed {
                native_resume: true,
                ..
            })
        ));
        assert!(matches!(
            supervisor.resume_queue(None).await,
            Err(HostError::Harness(Problem {
                kind: crate::ProblemKind::LoginRequired,
                ..
            }))
        ));
        assert!(workspace.chat(&chat.id).unwrap().queue_paused);
    }

    #[tokio::test(start_paused = true)]
    async fn timed_out_resends_share_a_bounded_context_and_evicted_evidence_still_settles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let (mut supervisor, chat) = supervisor(path.clone());
        let generation = open(&mut supervisor, &chat).await;
        supervisor.links.set("original links".to_owned(), None);
        let original_context = supervisor.links.next_link_text().unwrap();
        let input = send_text(&mut supervisor, "first", SendMode::Auto).await;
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
        assert_eq!(
            supervisor.links.pending_attempts().len(),
            MAX_PENDING_CONTEXTS
        );
        assert!(
            supervisor
                .links
                .pending_attempts()
                .all(|attempt| attempt != first_attempt)
        );
        assert!(supervisor.links.pending_links_share(&original_context));

        supervisor.on_dispatched(DispatchOutcome::Written);
        tokio::time::advance(DELIVERY_CONFIRMATION_TIMEOUT).await;
        supervisor.on_timer();
        supervisor.wait_for_save().await.unwrap();
        supervisor.links.set("edited links".to_owned(), None);
        send_text(&mut supervisor, "second", SendMode::Auto).await;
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
        assert_eq!(supervisor.links.pending_text(), Some("edited links"));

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
        assert_eq!(supervisor.links.pending_attempts().len(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn late_evidence_only_records_its_own_context_before_or_after_a_newer_confirmation() {
        for newer_first in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("workspace.sqlite3");
            let (mut supervisor, chat) = supervisor(path.clone());
            let generation = open(&mut supervisor, &chat).await;
            supervisor.links.set("original links".to_owned(), None);
            let original = send_text(&mut supervisor, "first", SendMode::Auto).await;
            supervisor.pump().await;
            let first_attempt = supervisor.dispatching.as_ref().unwrap().attempt.clone();
            supervisor.on_dispatched(DispatchOutcome::Written);
            tokio::time::advance(DELIVERY_CONFIRMATION_TIMEOUT).await;
            supervisor.on_timer();
            assert!(supervisor.unconfirmed_start.is_none());

            supervisor.wait_for_save().await.unwrap();
            supervisor.links.set("edited links".to_owned(), None);
            send_text(&mut supervisor, "second", SendMode::Auto).await;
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
                    supervisor.links.pending_attempts().next_back().unwrap(),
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
        supervisor
            .sub_agents
            .schedule_wake(Instant::now() + WAKE_SETTLE);
        supervisor.pump().await;
        // The deadline passes between the pump's look and the next wait.
        tokio::time::advance(WAKE_SETTLE).await;
        assert_eq!(
            supervisor.next_timer(),
            supervisor.sub_agents.scheduled_wake()
        );
        // Once looked at again and still blocked, it does not keep waking the loop.
        supervisor.pump().await;
        assert_ne!(
            supervisor.next_timer(),
            supervisor.sub_agents.scheduled_wake()
        );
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

        supervisor.stop_requested(false).await.unwrap();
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

    #[tokio::test]
    async fn storage_retry_preserves_a_stop_queued_behind_a_rejected_observation() {
        let dir = tempfile::tempdir().unwrap();
        let store = AdmissionGate::default();
        let blocked = store.blocked.clone();
        let stall = store.stall.clone();
        let (mut supervisor, chat) = supervisor_with_store(
            dir.path().join("workspace.sqlite3"),
            FakeAdapter::codex(),
            Box::new(store),
        );
        send_text(&mut supervisor, "keep queued", SendMode::Queue).await;

        let (entered, waiting) = oneshot::channel();
        let (release, resume) = std::sync::mpsc::channel();
        *stall.lock().unwrap() = Some((entered, resume));
        supervisor
            .stage_observations(vec![observed_tool("rejected", ChatToolState::Completed)])
            .unwrap();
        waiting.await.unwrap();
        supervisor.stop_requested(false).await.unwrap();

        blocked.store(true, Ordering::SeqCst);
        release.send(()).unwrap();
        assert!(matches!(
            supervisor.wait_for_admission_attempt().await,
            Err(HostError::StorageFailed(_))
        ));
        assert!(
            !supervisor
                .core(|core| core.chat(&chat.id))
                .unwrap()
                .queue_paused
        );

        blocked.store(false, Ordering::SeqCst);
        supervisor.recover_pending_storage().await.unwrap();
        let snapshot = supervisor
            .core(|core| core.chat_snapshot(&chat.id, 500))
            .unwrap();
        assert!(snapshot.chat.queue_paused);
        assert!(!snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Tool(tool) if tool.name == "rejected"
        )));
        assert_eq!(
            supervisor.core(|core| core.chat_queue(&chat.id)).unwrap()[0].text,
            "keep queued"
        );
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
        send_text(&mut supervisor, "keep queued", SendMode::Queue).await;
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
            supervisor.stop_requested(false).await,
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
            timeout(Duration::from_secs(2), async {
                while !fake
                    .written()
                    .iter()
                    .any(|written| matches!(written, Written::Interrupt(_)))
                {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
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
        supervisor.on_opened(opened).await;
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
        supervisor
            .sub_agents
            .set_finished(vec![finished("b", false), finished("a", true)]);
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
        let mut kept = supervisor.sub_agents.finished().to_vec();
        kept.sort_by(|one, other| one.native.cmp(&other.native));
        assert_eq!(
            kept,
            [
                finished("a", true),
                finished("b", false),
                finished("c", false)
            ]
        );
        assert!(supervisor.sub_agents.wake_scheduled());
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
                from: questions::RequestSource::Harness {
                    generation,
                    request: NativeRequestId::new("ask"),
                },
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "child".to_owned(),
                },
                kind: InteractionKind::Approval {
                    proposed_edits: None,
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

    /// The order a busy computer produces: the person answers, a history read finishes,
    /// and only then is the answer admitted to the journal.
    #[tokio::test]
    async fn a_history_read_before_the_answer_is_admitted_keeps_its_preview() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        let asked = EventKind::InteractionRequested(InteractionRequest {
            request: NativeRequestId::new("ask"),
            turn: Some(NativeTurnId::new("turn")),
            owner: None,
            item: None,
            kind: InteractionKind::Approval {
                proposed_edits: None,
                description: "cargo test".to_owned(),
                reason: None,
                decisions: vec![ApprovalDecision::Allow],
            },
            detail: None,
        });
        let started = EventKind::TurnStarted {
            turn: NativeTurnId::new("turn"),
            origin: None,
        };
        for kind in [started, asked] {
            supervisor.on_event(Some(RuntimeEvent { generation, kind }));
        }
        supervisor.wait_for_save().await.unwrap();
        while supervisor.awaiting_confirmation() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        supervisor.publish();
        let mut stored = supervisor
            .core(|core| core.chat_snapshot(&chat.id, 100))
            .unwrap();

        supervisor.on_event(Some(RuntimeEvent {
            generation,
            kind: EventKind::InteractionResolved {
                request: NativeRequestId::new("ask"),
                resolution: InteractionResolution::Answered,
            },
        }));
        let cursor = supervisor.views.cursor();
        let committed = supervisor.journal.confirmation().committed;
        supervisor.on_done(Done::HistoryRead {
            cursor,
            committed,
            result: Ok(ticketd_core::ChatCatchUp::Changes {
                changes: Vec::new(),
                sequence: cursor,
                more: false,
            }),
        });
        supervisor.wait_for_save().await.unwrap();

        supervisor.views.overlay(&mut stored, std::iter::empty());
        let states: Vec<_> = stored
            .items
            .iter()
            .filter_map(|item| match item {
                ChatItem::Interaction(request) => Some(request.state),
                _ => None,
            })
            .collect();
        assert_eq!(states, [ChatInteractionState::Answered]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_wake_the_paused_queue_blocks_is_not_work_in_progress() {
        let dir = tempfile::tempdir().unwrap();
        let (mut supervisor, chat) = supervisor(dir.path().join("workspace.sqlite3"));
        let generation = open(&mut supervisor, &chat).await;
        supervisor
            .write_user_input(move |core| core.set_chat_queue_paused(&chat.id, true))
            .await
            .unwrap();

        sub_agent_finishes_at_rest(&mut supervisor, generation).await;

        // The result is kept for the next input that can go, and the Chat is quiet.
        assert!(supervisor.sub_agents.finished_waiting());
        assert!(supervisor.dispatching.is_none());
        let live = supervisor.live();
        assert_eq!(live.activity, Activity::Idle);
        assert!(!live.waking);

        supervisor.resume_queue(None).await.unwrap();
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

        supervisor.stop_requested(false).await.unwrap();
        let dispatch = supervisor.dispatching.take().unwrap();
        supervisor.not_accepted(dispatch, false, "rejected".to_owned());

        // Nothing is told to the main agent after a Stop, not even by the next message.
        assert!(!supervisor.sub_agents.finished_waiting());
        assert!(!supervisor.sub_agents.wake_scheduled());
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
                    from: questions::RequestSource::Harness {
                        generation,
                        request: NativeRequestId::new(id),
                    },
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "child".to_owned(),
                    },
                    kind: InteractionKind::Approval {
                        proposed_edits: None,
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
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(fake.clone())],
            2048,
        )
        .unwrap();
        let settings = crate::Unattended {
            agent: Some("fixture-agent".into()),
            run_id: run.id.clone(),
            model: None,
            tools: agent.settings.tools,
            turn_limit: 1,
            for_step: false,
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
                || host
                    .live()
                    .get(&start.chat_id)
                    .is_some_and(|live| live.problem.is_some())
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn continuing_an_interrupted_turn_sends_one_prompt_and_marks_its_origin() {
        let dir = tempfile::tempdir().unwrap();
        let workspace_path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&workspace_path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        workspace
            .set_chat_effective_settings(
                &chat.id,
                &serde_json::json!({ "permission": "full" }).to_string(),
            )
            .unwrap();
        workspace
            .record_chat_observations(
                &chat.id,
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: "quit-turn".to_owned(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::TurnEnded {
                        turn_id: "quit-turn".to_owned(),
                        state: ChatTurnState::Interrupted,
                        detail: None,
                        ending: Some("stopped_by_ticketd:quit".to_owned()),
                        problem: None,
                        problem_resets_at: None,
                    },
                ],
            )
            .unwrap();
        let interrupted = workspace.chat_latest_turn(&chat.id).unwrap().unwrap();
        workspace.mark_chat_seen(&chat.id).unwrap();
        drop(workspace);

        let fake = FakeAdapter::claude();
        let host = crate::ChatHost::new(
            crate::test_hooks::warm_opener(&workspace_path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        assert!(
            host.continue_interrupted(&chat.id, "another-turn")
                .await
                .is_err()
        );
        host.continue_interrupted(&chat.id, &interrupted.id)
            .await
            .unwrap();
        let _ = host.continue_interrupted(&chat.id, &interrupted.id).await;
        timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let sent: Vec<Submission> = fake
            .written()
            .into_iter()
            .filter_map(|command| match command {
                Written::Submit(submission) => Some(submission),
                _ => None,
            })
            .collect();
        let proof = fake.opens()[0].secret.unwrap();
        let caller = host
            .admit_caller(
                Some(proof),
                &ticketd_core::app_channel::CallerClaims::default(),
            )
            .expect("an explicit Continue admits commands from the newly opened Harness");
        assert_eq!(caller.identity().chat_id, chat.id);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].submission.0.starts_with("continue-"));
        assert_eq!(sent[0].text, "Continue where you left off.");
        assert_eq!(
            host.workspace()
                .unwrap()
                .chat(&chat.id)
                .unwrap()
                .effective_settings
                .as_deref(),
            Some(r#"{"permission":"full"}"#)
        );
        // No user message row is saved for the continuation prompt.
        let snapshot = host
            .workspace()
            .unwrap()
            .chat_snapshot(&chat.id, 20)
            .unwrap();
        assert!(!snapshot.items.iter().any(
            |item| matches!(item, ChatItem::Message(m) if m.role == ticketd_core::ChatRole::User)
        ));
        // When the turn starts, its origin records TicketdContinue.
        fake.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new("cont-1"),
            origin: None,
        })
        .await;
        timeout(Duration::from_secs(5), async {
            while !host
                .workspace()
                .unwrap()
                .chat_snapshot(&chat.id, 20)
                .unwrap()
                .items
                .iter()
                .any(|item| {
                    matches!(
                        item,
                        ChatItem::Turn(t)
                            if t.origin
                                .as_ref()
                                .is_some_and(|o| o.by == ChatTurnStarter::TicketdContinue)
                    )
                })
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn continue_after_limit_sends_queued_messages_and_idle_stop_clears_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let workspace_path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&workspace_path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: dir.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        workspace
            .save_chat_input(Some("queued-1"), &chat.id, "Finish the patch")
            .unwrap();
        // Idle Stop cancels continue_at even though nothing is running.
        workspace
            .set_chat_continue_at(&chat.id, Some("2099-01-01T00:00:00Z"))
            .unwrap();
        drop(workspace);

        let fake = FakeAdapter::claude();
        let host = crate::ChatHost::new(
            crate::test_hooks::warm_opener(&workspace_path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.stop(&chat.id).await.unwrap();
        // The Stop answers before its pause is saved, and the pause cancels it once more.
        timeout(Duration::from_secs(5), async {
            while !host
                .workspace()
                .unwrap()
                .chat(&chat.id)
                .unwrap()
                .queue_paused
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            host.workspace()
                .unwrap()
                .chat(&chat.id)
                .unwrap()
                .continue_at,
            None
        );

        crate::test_hooks::restart_after_limit(&host, &chat.id)
            .await
            .unwrap();
        timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let sent: Vec<Submission> = fake
            .written()
            .into_iter()
            .filter_map(|command| match command {
                Written::Submit(submission) => Some(submission),
                _ => None,
            })
            .collect();
        assert_eq!(sent.len(), 1);
        assert!(!sent[0].submission.0.starts_with("continue-"));
        assert_eq!(sent[0].text, "Finish the patch");

        fake.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new("cont-queued-1"),
            origin: None,
        })
        .await;
        timeout(Duration::from_secs(5), async {
            while !host
                .workspace()
                .unwrap()
                .chat_snapshot(&chat.id, 20)
                .unwrap()
                .items
                .iter()
                .any(|item| {
                    matches!(
                        item,
                        ChatItem::Turn(t)
                            if t.origin
                                .as_ref()
                                .is_some_and(|o| o.by == ChatTurnStarter::TicketdContinue)
                    )
                })
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
}
