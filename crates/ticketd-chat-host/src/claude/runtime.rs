//! One live bridge process bound to a runtime generation.
//!
//! A single reader task applies every bridge event in arrival order: events that
//! settle a command wake its caller, the rest become contract events. Commands only
//! write; they never read the protocol stream themselves.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde_json::{Value, json};
use std::sync::Weak;
use ticketd_core::ChatAttachmentContent;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::{Instant, sleep, timeout};

use crate::ADAPTER_CLOSE_TIMEOUT;
use crate::attachment_input::AttachmentFiles;
use crate::connection::{
    Abandon, Connection as HarnessConnection, EventDelivery, MAX_FRAME_BYTES, NextFrame,
    PendingCalls, Protocol, ReplyFailure, WriteFailure, read_protocol, wait_for_reply,
};
use crate::handover::account::{CLAUDE_ACCOUNT_CHANGED, OPENING_ACCOUNT, OpeningAccount};
use crate::install::parse_version;
use crate::stdio::{Io, Line, opening_worktree_use};
use crate::{
    BackgroundTaskKind, BackgroundTaskStart, Capabilities, CloseOutcome, DeliveryEvidence,
    DispatchOutcome, EVENT_BUFFER, EventKind, EventStream, HandoverAccountProbe, HarnessOptions,
    HarnessRuntime, HarnessUsage, Inspection, InteractionResponse, InterruptOutcome,
    InterruptRequest, LoginState, NativeRequestId, NoticeKind, OpenRequest, OpenedRuntime, Problem,
    ProblemKind, PromptAdmission, ProviderDetail, Refusal, RespondOutcome, RuntimeEvent,
    RuntimeGeneration, SessionStart, SettingChange, SettingKey, SettingOutcome, StartSettings,
    StopBackgroundTaskOutcome, StopBackgroundTaskRequest, StopSubAgentOutcome, StopSubAgentRequest,
    Submission, SubmissionId, SubmissionKind, UsageState, UsageWindow,
};

use super::attachment_refusal;
use super::session::{REOPEN_WITH, Session, unknown};

/// The bridge protocol version this adapter speaks.
const PROTOCOL: u64 = 1;
const MAX_REASON_CHARS: usize = 500;

#[derive(Debug, Clone)]
pub(super) struct Options {
    /// How long a command waits for the event that settles it.
    pub reply_timeout: Duration,
    /// How long `open` waits: Claude Code starting, or resuming a session, takes
    /// longer than other replies, most on a busy machine (#387 L16).
    pub open_timeout: Duration,
    /// How long `close` waits for the bridge to exit after its input closes.
    pub close_timeout: Duration,
    /// How often the output of each running background task is asked for: Claude Code has
    /// no stream of it, and a task that is not running costs nothing.
    pub output_poll: Duration,
    /// What `inspect` reported, shared by every bridge the adapter starts.
    pub inspected: Inspected,
    pub pictures: crate::step_pictures::Pictures,
}

/// What `inspect` reported about an executable, by its path, size and modified time:
/// running `claude --version` takes 130–210 ms, and a replaced file is asked again.
pub(super) type Inspected = Arc<Mutex<HashMap<(PathBuf, u64, SystemTime), Value>>>;

impl Default for Options {
    fn default() -> Self {
        Self {
            reply_timeout: Duration::from_secs(30),
            open_timeout: Duration::from_secs(90),
            close_timeout: ADAPTER_CLOSE_TIMEOUT,
            output_poll: Duration::from_secs(1),
            inspected: Inspected::default(),
            pictures: crate::step_pictures::Pictures::default(),
        }
    }
}

/// What a written command was for, kept until the bridge settles it.
#[derive(Debug)]
enum Kind {
    /// `hello`, `inspect` and refusals ticketd sends on its own.
    Plain,
    Open,
    Submit(SubmissionId),
    /// A steer: settled by the input starting, not by the SDK taking it.
    Steer(SubmissionId),
    Respond(NativeRequestId),
    Interrupt,
    /// `stop_task`: one task asked to stop.
    StopTask,
    /// `task_output`: the output of one running task, asked for by the poller.
    TaskOutput(String, u64),
    /// The change asked for: once applied, it is what the session runs with.
    Setting(SettingKey, String),
}

impl Kind {
    /// The input this command carries, whether it starts a turn or steers one.
    fn submission(&self) -> Option<&SubmissionId> {
        match self {
            Self::Submit(id) | Self::Steer(id) => Some(id),
            _ => None,
        }
    }
}

/// How the bridge settled a command. A dropped sender means the runtime was lost.
#[derive(Debug)]
enum Reply {
    Event(Value),
    /// `command_rejected`: the command had no effect.
    Rejected(String),
    /// The session ended while the bridge still held the input.
    NotDelivered,
}

/// Questions about one task's output left unanswered in a row before polling stops.
const MAX_UNANSWERED_OUTPUT_POLLS: u8 = 3;

fn task_has_output(kind: BackgroundTaskKind) -> bool {
    matches!(
        kind,
        BackgroundTaskKind::Command | BackgroundTaskKind::Monitor | BackgroundTaskKind::Daemon
    )
}

struct PollableTask {
    run: Option<String>,
    kind: BackgroundTaskKind,
    running: bool,
    no_output: bool,
    unanswered: u8,
    epoch: u64,
}

struct State {
    /// Closed or lost. Set before the input pipe is dropped.
    closed: bool,
    /// The session ended on its own and the loss was reported; later traffic is void.
    lost: bool,
    next_id: u64,
    commands: PendingCalls<String, Kind, Reply>,
    // Keyed by bridge command ID so a rejected repeat leaves earlier copies alone.
    attachment_files: HashMap<String, AttachmentFiles>,
    pollable_tasks: HashMap<String, PollableTask>,
    awaiting_steers: HashSet<String>,
    session: Session,
}

impl State {
    fn needs_poll_tick(&self) -> bool {
        !self.awaiting_steers.is_empty()
            || self
                .pollable_tasks
                .values()
                .any(|task| task.running && !task.no_output && task_has_output(task.kind))
    }

    fn clear_poll_state(&mut self) {
        self.pollable_tasks.clear();
        self.awaiting_steers.clear();
    }

    fn note_pollable_start(&mut self, start: &BackgroundTaskStart, snapshot: bool) -> bool {
        match self.pollable_tasks.get_mut(&start.task.0) {
            Some(entry) => {
                let fresh = !entry.running || (start.run.is_some() && start.run != entry.run);
                if fresh {
                    entry.no_output = false;
                    entry.unanswered = 0;
                    entry.epoch += 1;
                    if start.run.is_none() {
                        entry.run = None;
                    }
                }
                if !snapshot || fresh {
                    entry.kind = start.kind;
                }
                entry.running = true;
                if start.run.is_some() {
                    entry.run.clone_from(&start.run);
                }
                !entry.no_output && task_has_output(entry.kind)
            }
            None => {
                let pollable = task_has_output(start.kind);
                self.pollable_tasks.insert(
                    start.task.0.clone(),
                    PollableTask {
                        run: start.run.clone(),
                        kind: start.kind,
                        running: true,
                        no_output: false,
                        unanswered: 0,
                        epoch: 0,
                    },
                );
                pollable
            }
        }
    }

    fn mark_poll_failed(&mut self, task: &str, epoch: u64) {
        if let Some(entry) = self.pollable_tasks.get_mut(task)
            && entry.epoch == epoch
        {
            entry.no_output = true;
        }
    }

    /// Drops commands nobody waits for once the bridge shows they went through, so the
    /// map holds only what can still be settled or refused.
    fn forget_settled(&mut self, name: &str, event: &Value) {
        match name {
            "request_resolved" | "request_cancelled" => {
                let request = event["request_id"].as_str().unwrap_or_default();
                self.commands.retain(
                    |_, command| !matches!(&command.kind, Kind::Respond(id) if id.0 == request),
                );
            }
            // A submission the turn took can no longer be refused.
            "input_processing" | "turn_result" => {
                let taken = event["submission_ids"].as_array();
                let taken =
                    |id: &SubmissionId| taken.into_iter().flatten().any(|taken| *taken == id.0);
                self.commands.retain(|_, command| {
                    command.waiter.is_some() || !command.kind.submission().is_some_and(taken)
                });
            }
            _ => {}
        }
    }

    /// Hands `reply` to the caller of the first command matching `wanted`.
    fn settle(&mut self, wanted: impl Fn(&str, &Kind) -> bool, reply: Reply) -> bool {
        let found = self.commands.first_matching(|id, kind| wanted(id, kind));
        let waiter = found
            .and_then(|id| self.commands.remove(&id))
            .and_then(|command| command.waiter);
        waiter.is_some_and(|waiter| waiter.send(reply).is_ok())
    }
}

struct Connection {
    wire: HarnessConnection,
    state: Mutex<State>,
    poll_wake: Arc<Notify>,
    options: Options,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.poll_wake.notify_one();
    }
}

enum CallOutcome {
    Refused(Refusal),
    Event(Value),
    Rejected(String),
    NotDelivered,
    /// Written, not settled in time.
    TimedOut,
    /// Written or possibly written, then the runtime went away.
    Lost,
}

/// What one line from the bridge led to.
#[derive(Default)]
struct Applied {
    events: Vec<EventKind>,
    /// A refusal ticketd sends on its own, as a `respond` command without its id.
    decline: Option<Value>,
    /// The session ended on its own; the bridge is no longer needed.
    lost: bool,
}

impl Connection {
    fn start(io: Io, generation: RuntimeGeneration, options: Options) -> (Arc<Self>, EventStream) {
        let (wire, stdout) =
            HarnessConnection::new(io, generation, &ticketd_core::harnesses::CLAUDE_CODE);
        let connection = Arc::new(Self {
            wire,
            state: Mutex::new(State {
                closed: false,
                lost: false,
                next_id: 1,
                commands: PendingCalls::new(),
                attachment_files: HashMap::new(),
                pollable_tasks: HashMap::new(),
                awaiting_steers: HashSet::new(),
                session: Session::default(),
            }),
            poll_wake: Arc::new(Notify::new()),
            options,
        });
        let (sender, events) = mpsc::channel(EVENT_BUFFER);
        tokio::spawn(read_protocol(
            Arc::clone(&connection),
            stdout,
            sender.clone(),
        ));
        tokio::spawn(poll_output(
            Arc::downgrade(&connection),
            connection.options.output_poll,
            sender,
        ));
        (connection, events)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `prepare` and writes the command it returns with no await between the
    /// checks and the write: the input pipe is held first, so nothing can close or
    /// write in between.
    async fn write(
        &self,
        waits: bool,
        prepare: impl FnOnce(&mut Session) -> Result<(Value, Kind), Refusal>,
    ) -> Result<(String, Option<oneshot::Receiver<Reply>>), WriteFailure> {
        self.write_with_admission(waits, prepare, None, None).await
    }

    async fn write_with_admission(
        &self,
        waits: bool,
        prepare: impl FnOnce(&mut Session) -> Result<(Value, Kind), Refusal>,
        admission: Option<PromptAdmission>,
        files: Option<AttachmentFiles>,
    ) -> Result<(String, Option<oneshot::Receiver<Reply>>), WriteFailure> {
        self.wire
            .write_checked(
                || {
                    let mut state = self.state();
                    if state.closed {
                        return Err(Refusal::RuntimeClosed);
                    }
                    let (mut command, kind) = prepare(&mut state.session)?;
                    let id = format!("c{}", state.next_id);
                    state.next_id += 1;
                    command["id"] = json!(id);
                    let receiver = if waits {
                        Some(state.commands.register(id.clone(), kind))
                    } else {
                        // A refusal ticketd sends on its own has nothing to settle.
                        if !matches!(kind, Kind::Plain) {
                            state.commands.remember(id.clone(), kind);
                        }
                        None
                    };
                    if let Some(files) = files {
                        state.attachment_files.insert(id.clone(), files);
                    }
                    Ok(([format!("{command}\n").into_bytes()], (id, receiver)))
                },
                admission,
            )
            .await
    }

    /// Writes one command and waits a bounded time for the event that settles it.
    async fn call(
        &self,
        prepare: impl FnOnce(&mut Session) -> Result<(Value, Kind), Refusal>,
    ) -> CallOutcome {
        self.call_with_admission(prepare, None, None).await
    }

    async fn call_with_admission(
        &self,
        prepare: impl FnOnce(&mut Session) -> Result<(Value, Kind), Refusal>,
        admission: Option<PromptAdmission>,
        files: Option<AttachmentFiles>,
    ) -> CallOutcome {
        let mut opening = false;
        let prepare = |session: &mut Session| {
            let prepared = prepare(session);
            opening = matches!(prepared, Ok((_, Kind::Open)));
            prepared
        };
        let (id, receiver) = match self
            .write_with_admission(true, prepare, admission, files)
            .await
        {
            Ok((id, Some(receiver))) => (id, receiver),
            Ok((_, None)) | Err(WriteFailure::Lost) => return CallOutcome::Lost,
            Err(WriteFailure::Refused(refusal)) => return CallOutcome::Refused(refusal),
        };
        let bound = if opening {
            self.options.open_timeout
        } else {
            self.options.reply_timeout
        };
        match wait_for_reply(bound, receiver, || {
            self.state().commands.abandon(&id, |kind| match kind {
                Kind::Submit(_) | Kind::Steer(_) => Abandon::Retain,
                _ => Abandon::Forget,
            })
        })
        .await
        {
            Ok(Reply::Event(event)) => CallOutcome::Event(event),
            Ok(Reply::Rejected(reason)) => CallOutcome::Rejected(reason),
            Ok(Reply::NotDelivered) => CallOutcome::NotDelivered,
            Err(ReplyFailure::TimedOut) => CallOutcome::TimedOut,
            Err(ReplyFailure::Lost) => CallOutcome::Lost,
        }
    }

    fn startup_problem(&self, step: &str, outcome: CallOutcome) -> Problem {
        let message = match outcome {
            CallOutcome::Rejected(reason) => format!("The Claude bridge refused {step}: {reason}"),
            CallOutcome::TimedOut => format!(
                "The Claude bridge did not answer {step} within {} seconds",
                if step == "open" {
                    self.options.open_timeout
                } else {
                    self.options.reply_timeout
                }
                .as_secs()
            ),
            _ => format!("The Claude bridge stopped during {step}"),
        };
        Problem {
            kind: ProblemKind::Other,
            message,
            detail: Some(ProviderDetail::new("stderr", &self.wire.stderr())),
            resets_at: None,
        }
    }

    /// Confirms the bridge speaks this protocol, then has it report the installed
    /// Claude Code against the version its SDK was built for. Starts no session.
    async fn handshake(&self, claude: &Path) -> Result<Value, Problem> {
        let hello = json!({"cmd": "hello", "protocol": PROTOCOL});
        match self.call(|_| Ok((hello, Kind::Plain))).await {
            CallOutcome::Event(hello) if hello["protocol"] == PROTOCOL => {
                if opening_worktree_use().is_some() && hello["managed_process_markers"] != 2 {
                    return Err(Problem {
                        kind: ProblemKind::IncompatibleVersion,
                        message: "Update ticketd and its Claude bridge to start Claude Code in a managed worktree.".to_owned(),
                        detail: None,
                        resets_at: None,
                    });
                }
            }
            failure => return Err(self.startup_problem("hello", failure)),
        }
        let claude_path = claude.to_owned();
        let key = tokio::task::spawn_blocking(move || {
            std::fs::metadata(&claude_path)
                .ok()
                .and_then(|file| Some((claude_path, file.len(), file.modified().ok()?)))
        })
        .await
        .ok()
        .flatten();
        let inspected = || {
            self.options
                .inspected
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        if let Some(known) = key.as_ref().and_then(|key| inspected().get(key).cloned()) {
            return Ok(known);
        }
        let inspect = json!({"cmd": "inspect", "claude_executable": claude.to_string_lossy()});
        match self.call(|_| Ok((inspect, Kind::Plain))).await {
            CallOutcome::Event(inspection) => {
                // A version that could not be read is asked for again next time.
                if let Some(key) = key
                    && inspection["error"].is_null()
                {
                    inspected().insert(key, inspection.clone());
                }
                Ok(inspection)
            }
            failure => Err(self.startup_problem("inspect", failure)),
        }
    }

    async fn open_session(
        &self,
        request: &OpenRequest,
        claude: &Path,
    ) -> Result<Capabilities, Problem> {
        let inspection = self.handshake(claude).await?;
        let capabilities = match super::verdict(claude, &inspection) {
            Inspection::Installed { capabilities, .. } => capabilities,
            Inspection::Incompatible { requirement, .. } => {
                return Err(Problem {
                    kind: ProblemKind::IncompatibleVersion,
                    message: format!("ticketd needs {requirement}."),
                    detail: None,
                    resets_at: None,
                });
            }
            Inspection::ProbeFailed { reason } => {
                return Err(Problem {
                    kind: ProblemKind::Other,
                    message: format!("Could not run {}: {reason}", claude.display()),
                    detail: None,
                    resets_at: None,
                });
            }
            Inspection::NotInstalled => return Err(super::not_installed()),
        };
        // For a person's Chat only the folder, the executable, the session to resume
        // and the person's picks are passed. Tools, instructions and anything not
        // picked stay Claude Code's own. An unattended session is told what it may do.
        let mut open = json!({
            "cmd": "open",
            "generation": self.wire.generation().0,
            "cwd": request.working_directory.to_string_lossy(),
            "claude_executable": claude.to_string_lossy(),
        });
        let approved_account = OPENING_ACCOUNT.try_with(Clone::clone).ok().flatten();
        if matches!(approved_account, Some(OpeningAccount::ClaudeCode { .. })) {
            open["read_opening_account"] = json!(true);
        }
        if request.isolate_memory {
            open["isolate_memory"] = json!(true);
        }
        if let Some(folder) = &request.scratchpad {
            open["scratchpad"] = json!(folder.to_string_lossy());
            self.state().session.scratchpad = Some(folder.clone());
        }
        // The Design commands as a tool that asks nothing (ADR 0081). The program is
        // named by its path: a lookup on PATH could find a file in the project.
        if request.design_tool
            && request.unattended.is_none()
            && let Some(cli) = &request.ticketd_cli
        {
            open["design_tool"] = json!({
                "cli": cli.to_string_lossy(),
                "verbs": ticketd_core::DesignCommand::verbs(),
                "refused_options": ticketd_core::DesignCommand::REFUSED_OPTIONS,
                "description": crate::codex::design_description(),
            });
        }
        if let Some(unattended) = &request.unattended {
            open["unattended"] = super::unattended_options(unattended);
            self.state().session.mark_unattended();
        }
        // A template builder's Chat is limited the same way with the person there: "don't
        // ask", none of their own settings, and no tool but the ticketd command line.
        if request.draft_only && request.unattended.is_none() {
            open["unattended"] = super::unattended_options(&crate::contract::draft_only_tools());
            if let Some(cli) = &request.ticketd_cli {
                open["draft_tool"] = json!({
                    "cli": cli.to_string_lossy(),
                    "verbs": crate::contract::DRAFT_VERBS,
                    "refused_options": crate::contract::DRAFT_REFUSED_OPTIONS,
                    "description": crate::contract::DRAFT_TOOL_DESCRIPTION,
                });
            }
        }
        // New Chat's picks, when the person made them, Full access among them. A Chat
        // taken over from a run is an ordinary Chat from here on (#387 M1, D11): what
        // was not picked is what an untouched New Chat sends, so neither the agent's
        // "don't ask" nor Claude Code's own `defaultMode` decides how the person's
        // session asks.
        let mut picks = request.settings.clone();
        // Claude Code resumes a session's history, not its model, effort or permission
        // mode: without them its own settings would decide (#408). What the Chat last
        // ran with is what it shows, so a session opened for it again gets that.
        if request.unattended.is_none() {
            let recorded = recorded_settings(request.recorded_settings.as_deref());
            if picks.model.is_none() && !picks.forget_recorded_model {
                picks.model = recorded.model;
                // The effort it ran with belongs to that model.
                if picks.effort.is_none() {
                    picks.effort = recorded.effort;
                }
            }
            if picks.permission.is_none() {
                picks.permission = recorded.permission;
            }
            // Nor does Claude Code's own `defaultMode` decide for a Chat that already
            // ran when its record names no mode ticketd offers: it asks before edits.
            let reopened = request.recorded_settings.is_some()
                || matches!(
                    request.session,
                    SessionStart::Resume(_) | SessionStart::Branch { .. }
                );
            if reopened {
                picks
                    .permission
                    .get_or_insert_with(|| super::report::DEFAULT_PERMISSION_MODE.to_owned());
            }
        }
        if request.taken_over {
            picks
                .model
                .get_or_insert_with(|| super::report::DEFAULT_MODEL.to_owned());
            picks
                .permission
                .get_or_insert_with(|| super::report::DEFAULT_PERMISSION_MODE.to_owned());
        }
        // The permission of such a session is fixed, whatever was recorded.
        if request.draft_only {
            picks.permission = None;
        }
        let picks = &picks;
        for (field, value) in [
            ("model", &picks.model),
            ("effort", &picks.effort),
            ("permission_mode", &picks.permission),
        ] {
            if let Some(value) = value {
                open[field] = json!(value);
            }
        }
        // Claude Code may not report the effort it runs with: the pick stays shown.
        self.state().session.effort_in_effect(picks.effort.clone());
        let resuming = match &request.session {
            SessionStart::New => false,
            SessionStart::Resume(session) => {
                open["resume_session_id"] = json!(session.0);
                true
            }
            SessionStart::Branch { session, up_to } => {
                open["branch_from_session_id"] = json!(session.0);
                open["up_to_message_id"] = json!(up_to);
                true
            }
        };
        // The bridge already has its own supervised process marker. It
        // reserves separate native evidence before invoking the OS launch.
        if let Some(usage) = opening_worktree_use() {
            let markers = usage.plan_supervised_child_markers();
            let paths = markers
                .iter()
                .map(|path| path.to_str())
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| Problem {
                    kind: ProblemKind::Other,
                    message: "Choose a Workspace storage path Claude Code can read.".to_owned(),
                    detail: None,
                    resets_at: None,
                })?;
            open["managed_process_markers"] = json!(paths);
        }
        let outcome = self.call(|_| Ok((open, Kind::Open))).await;
        match outcome {
            CallOutcome::Event(event) if event["event"] == "session_initialized" => {
                if let Some(OpeningAccount::ClaudeCode { identity }) = approved_account {
                    verify_opening_account(&event["opening_account"], identity.as_deref())?;
                }
                Ok(capabilities)
            }
            CallOutcome::Event(event) => Err(open_problem(&event, resuming)),
            failure => Err(self.startup_problem("open", failure)),
        }
    }

    async fn close(&self) -> CloseOutcome {
        {
            let mut state = self.state();
            state.closed = true;
            state.commands.clear();
            state.clear_poll_state();
            state.session.clear_live();
        }
        self.poll_wake.notify_one();
        // Closing its input makes it end the session and exit.
        self.wire
            .close(
                self.options.close_timeout,
                "The Claude bridge",
                "Claude Code and tools it started may still be running",
            )
            .await
    }

    fn apply(&self, line: Line) -> Applied {
        let mut state = self.state();
        if state.lost {
            return Applied::default();
        }
        let events = |events| Applied {
            events,
            ..Applied::default()
        };
        let line = match line {
            Line::Complete(line) => line,
            Line::Oversized { bytes } => {
                let payload = json!({"bytes": bytes, "limit": MAX_FRAME_BYTES});
                return events(vec![unknown(
                    "a bridge event over the size limit",
                    "oversized",
                    &payload,
                )]);
            }
        };
        let event = serde_json::from_slice::<Value>(&line).unwrap_or(Value::Null);
        let Some(name) = event["event"].as_str().filter(|_| event["v"] == PROTOCOL) else {
            let payload = json!({"bytes": line.len()});
            return events(vec![unknown(
                "a line that is not a bridge event",
                "malformed",
                &payload,
            )]);
        };
        if !event["generation"].is_null() && event["generation"] != self.wire.generation().0 {
            let payload = json!({"event": name, "generation": event["generation"]});
            return events(vec![unknown(
                "a bridge event for another session",
                name,
                &payload,
            )]);
        }
        if name == "tool_result"
            && event.get("pictures").is_some()
            && event["generation"] != self.wire.generation().0
        {
            return Applied::default();
        }
        let id = event["id"].as_str().unwrap_or_default();
        let by_id = |command: &str, _: &Kind| command == id;
        match name {
            "hello" | "inspection" | "options" | "usage" | "probe" | "interrupt_result"
            | "stop_task_result" => {
                state.settle(by_id, Reply::Event(event.clone()));
            }
            "task_output_result" => {
                // The answer says which question it is for: one given up on is dropped.
                let mut event = event.clone();
                // An answer to a command that is gone (given up on) is dropped.
                let Some(Kind::TaskOutput(task, epoch)) =
                    state.commands.remove(id).map(|command| command.kind)
                else {
                    return events(Vec::new());
                };
                if let Some(entry) = state.pollable_tasks.get_mut(&task)
                    && entry.epoch == epoch
                {
                    if event["outcome"] == "ok" {
                        entry.unanswered = 0;
                    } else {
                        entry.no_output = true;
                    }
                }
                event["poll"] = json!(epoch);
                return events(
                    state
                        .session
                        .event(name, &event)
                        .map(|(e, _)| e)
                        .unwrap_or_default(),
                );
            }
            "setting_result" => {
                let applied = match state.commands.get(id).map(|command| &command.kind) {
                    Some(Kind::Setting(setting, value)) if event["outcome"] == "applied" => {
                        Some((*setting, value.clone()))
                    }
                    _ => None,
                };
                state.settle(by_id, Reply::Event(event.clone()));
                if let Some((setting, value)) = applied {
                    return events(
                        state
                            .session
                            .setting_applied(setting, &value)
                            .into_iter()
                            .collect(),
                    );
                }
            }
            // The SDK object exists; Claude Code has not answered yet. A forked open
            // reports its newly created session ID immediately so the host can bind it.
            "session_opened" => {
                let mut identified = Vec::new();
                state
                    .session
                    .identify_from_event(event["session_id"].as_str(), &mut identified);
                if !identified.is_empty() {
                    return events(identified);
                }
            }
            "session_initialized" => {
                state.settle(
                    |_, kind| matches!(kind, Kind::Open),
                    Reply::Event(event.clone()),
                );
                return events(state.session.initialized(&event));
            }
            "input_handed_to_sdk" => {
                let submission = event["submission_id"].as_str().unwrap_or_default();
                state
                    .session
                    .input_handed_to_sdk(submission, event["uuid"].as_str());
                let wanted =
                    |_: &str, kind: &Kind| matches!(kind, Kind::Submit(id) if id.0 == submission);
                state.settle(wanted, Reply::Event(event.clone()));
            }
            "sdk_error" => {
                let message = reason(&event["error"]["message"]);
                let settled = match event["source"].as_str() {
                    Some("initialize") => state.settle(
                        |_, kind| matches!(kind, Kind::Open),
                        Reply::Event(event.clone()),
                    ),
                    Some("interrupt") => state.settle(
                        |_, kind| matches!(kind, Kind::Interrupt),
                        Reply::Rejected(message.clone()),
                    ),
                    _ => false,
                };
                if !settled {
                    return events(vec![EventKind::Notice {
                        turn: state.session.active_turn().cloned(),
                        kind: NoticeKind::Warning,
                        message: format!("Claude Code reported a failure: {message}"),
                        detail: None,
                    }]);
                }
            }
            "input_rejected" => return events(input_rejected(&mut state, &event)),
            "command_rejected" => return events(rejected(&mut state, id, &event)),
            "session_ended" => return self.session_ended(&mut state, &event),
            name => {
                if name == "input_processing" {
                    // Claude Code started a steer: that settles the call that sent it.
                    for taken in event["submission_ids"].as_array().into_iter().flatten() {
                        if let Some(id) = taken.as_str() {
                            state.awaiting_steers.remove(id);
                        }
                        state.settle(
                            |_, kind| matches!(kind, Kind::Steer(id) if taken == &id.0),
                            Reply::Event(event.clone()),
                        );
                    }
                }
                state.forget_settled(name, &event);
                let result = match state.session.event(name, &event) {
                    Some((emitted, decline)) => {
                        let mut wake_poller = false;
                        match name {
                            "background_task_started" => {
                                for kind in &emitted {
                                    if let EventKind::BackgroundTaskStarted(start) = kind
                                        && state.note_pollable_start(start, false)
                                    {
                                        wake_poller = true;
                                    }
                                }
                            }
                            "background_tasks_snapshot" => {
                                for kind in &emitted {
                                    if let EventKind::BackgroundTasksSnapshot(snapshot) = kind {
                                        for start in &snapshot.running {
                                            if state.note_pollable_start(start, true) {
                                                wake_poller = true;
                                            }
                                        }
                                    }
                                }
                            }
                            "background_task_ended" => {
                                for kind in &emitted {
                                    if let EventKind::BackgroundTaskEnded(end) = kind
                                        && let Some(entry) =
                                            state.pollable_tasks.get_mut(&end.task.0)
                                    {
                                        entry.running = false;
                                    }
                                }
                            }
                            "turn_result" => {
                                state.awaiting_steers = event["pending_steer_submission_ids"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(Value::as_str)
                                    .map(str::to_owned)
                                    .collect();
                                wake_poller = !state.awaiting_steers.is_empty();
                            }
                            _ => {}
                        }
                        (
                            Applied {
                                events: emitted,
                                decline: decline.map(|mut decline| {
                                    decline["cmd"] = json!("respond");
                                    decline["generation"] = json!(self.wire.generation().0);
                                    decline
                                }),
                                lost: false,
                            },
                            wake_poller,
                        )
                    }
                    None => (
                        events(vec![unknown(
                            "a bridge event ticketd does not know",
                            name,
                            &event,
                        )]),
                        false,
                    ),
                };
                drop(state);
                if result.1 {
                    self.poll_wake.notify_one();
                }
                return result.0;
            }
        }
        Applied::default()
    }

    /// The session is over. Unless ticketd closed it, that is a loss: Claude Code
    /// exited or the SDK failed, and the bridge has already cancelled live requests.
    fn session_ended(&self, state: &mut State, event: &Value) -> Applied {
        let unresolved = event["unresolved_inputs"].as_array();
        for (_, command) in state.commands.drain() {
            let reply = match &command.kind {
                Kind::Open => Reply::Event(event.clone()),
                // Input the SDK never took was not delivered. Anything further
                // along is unknown: the waiter observes a dropped sender.
                Kind::Submit(submission) | Kind::Steer(submission) => {
                    let held = unresolved.into_iter().flatten().any(|input| {
                        input["submission_id"] == submission.0 && input["evidence"] == "none"
                    });
                    if !held {
                        continue;
                    }
                    Reply::NotDelivered
                }
                _ => continue,
            };
            if let Some(waiter) = command.waiter {
                let _ = waiter.send(reply);
            }
        }
        state.clear_poll_state();
        state.session.clear_live();
        self.poll_wake.notify_one();
        if state.closed {
            return Applied::default();
        }
        state.closed = true;
        state.lost = true;
        let cause = match event["error"]["message"].as_str() {
            Some(message) => format!(": {message}"),
            None => String::new(),
        };
        let diagnostics = format!(
            "The Claude Code session ended ({}){cause}\n{}",
            event["reason"].as_str().unwrap_or("unknown"),
            self.wire.readable_stderr()
        );
        Applied {
            // The bridge's own exit code says nothing about Claude Code.
            events: vec![EventKind::RuntimeLost {
                exit_code: None,
                diagnostics: diagnostics.trim().to_owned(),
            }],
            decline: None,
            lost: true,
        }
    }
}

impl Protocol for Connection {
    type FollowUp = bool;

    fn connection(&self) -> &HarnessConnection {
        &self.wire
    }

    fn apply_line(
        self: &Arc<Self>,
        line: Line,
        delivery: &EventDelivery<'_>,
    ) -> (Option<Vec<EventKind>>, Self::FollowUp) {
        let applied = self.apply(line);
        if let Some(decline) = applied.decline {
            // A refusal can be written independently while the reader publishes events.
            let connection = Arc::clone(self);
            tokio::spawn(async move {
                let _ = connection
                    .write(false, |_| Ok((decline, Kind::Plain)))
                    .await;
            });
        }
        (delivery.offer(applied.events), applied.lost)
    }

    fn after_delivery(self: &Arc<Self>, ended: Self::FollowUp) -> NextFrame {
        if ended {
            NextFrame::CloseInput
        } else {
            NextFrame::Continue
        }
    }

    fn disconnect(&self, _: &mut Vec<EventKind>) -> bool {
        let was_open = {
            let mut state = self.state();
            let was_open = !state.closed;
            state.closed = true;
            state.commands.clear();
            state.clear_poll_state();
            state.session.clear_live();
            was_open
        };
        self.poll_wake.notify_one();
        was_open
    }
}

/// Asks the bridge for the output of each running background task, every `every`, for as
/// long as the session lives. The answers are mapped on the protocol reader, in order with
/// the task's other frames. A session with no task to ask about parks until notified.
async fn poll_output(
    connection: Weak<Connection>,
    every: Duration,
    events: mpsc::Sender<RuntimeEvent>,
) {
    loop {
        let wait = {
            let Some(connection) = connection.upgrade() else {
                return;
            };
            let state = connection.state();
            if state.closed || state.lost {
                return;
            }
            if state.needs_poll_tick() {
                None
            } else {
                Some(Arc::clone(&connection.poll_wake))
            }
        };
        if let Some(wake) = wait {
            wake.notified().await;
            continue;
        }
        sleep(every).await;
        let Some(connection) = connection.upgrade() else {
            return;
        };
        let released;
        let tasks = {
            let mut state = connection.state();
            if state.closed || state.lost {
                return;
            }
            let polls = state
                .session
                .output_polls(Instant::now(), connection.options.reply_timeout);
            for (task, _) in &polls.expired {
                if let Some(entry) = state.pollable_tasks.get_mut(task) {
                    entry.epoch += 1;
                    entry.unanswered = entry.unanswered.saturating_add(1);
                    if entry.unanswered >= MAX_UNANSWERED_OUTPUT_POLLS {
                        entry.no_output = true;
                    }
                }
            }
            // The questions given up on will not be answered in time: forget them, so
            // they cannot pile up, and so a late answer finds no command and is dropped.
            state.commands.retain(|_, command| {
                !matches!(&command.kind, Kind::TaskOutput(task, epoch)
                    if polls.expired.iter().any(|(t, e)| t == task && e == epoch))
            });
            released = state
                .session
                .release_stale_result(Instant::now(), connection.options.reply_timeout);
            if !released.is_empty() {
                state.awaiting_steers.clear();
            }
            polls.asked
        };
        for kind in released {
            let _ = events.send(connection.wire.event(kind)).await;
        }
        let generation = connection.wire.generation().0;
        for (task, epoch) in tasks {
            let asked = task.clone();
            let written = connection
                .write(false, move |_| {
                    let command =
                        json!({"cmd": "task_output", "generation": generation, "task_id": task});
                    Ok((command, Kind::TaskOutput(task, epoch)))
                })
                .await;
            if written.is_err() {
                let mut state = connection.state();
                state.session.output_poll_failed(&asked, epoch);
                state.mark_poll_failed(&asked, epoch);
                return;
            }
            connection
                .state()
                .session
                .output_poll_written(&asked, epoch, Instant::now());
        }
    }
}

fn reason(message: &Value) -> String {
    let message = message.as_str().unwrap_or("no reason given");
    message.chars().take(MAX_REASON_CHARS).collect()
}

/// `input_rejected`: Claude Code (or Stop) dropped inputs before starting them. A call still
/// waiting for one gets the refusal as its answer; otherwise it is reported as evidence.
fn input_rejected(state: &mut State, event: &Value) -> Vec<EventKind> {
    let mut answered = Vec::new();
    for rejected in event["submission_ids"].as_array().into_iter().flatten() {
        if let Some(id) = rejected.as_str() {
            state.awaiting_steers.remove(id);
        }
        let wanted = |_: &str, kind: &Kind| kind.submission().is_some_and(|id| rejected == &id.0);
        let message = format!(
            "Claude Code {} the input before it started",
            event["reason"].as_str().unwrap_or("dropped")
        );
        if state.settle(wanted, Reply::Rejected(message)) {
            answered.push(rejected.as_str().unwrap_or_default().to_owned());
        }
    }
    // Commands nobody waits for are over too: the input can no longer be refused again.
    state.commands.retain(|_, command| {
        !matches!(&command.kind, Kind::Submit(id) | Kind::Steer(id)
            if event["submission_ids"].as_array().into_iter().flatten().any(|r| r == &id.0))
    });
    let mut events = state
        .session
        .event("input_rejected", event)
        .map(|(events, _)| events)
        .unwrap_or_default();
    events.retain(|kind| {
        !matches!(kind, EventKind::SubmissionEvidence { submission, .. }
            if answered.contains(&submission.0))
    });
    events
}

/// `command_rejected`: the command had no effect.
fn rejected(state: &mut State, id: &str, event: &Value) -> Vec<EventKind> {
    // The bridge rejects a specific write, independently of its reply waiter.
    state.attachment_files.remove(id);
    let code = event["code"].as_str().unwrap_or("rejected");
    let reason = format!("{code}: {}", reason(&event["message"]));
    let unexpected = || {
        let payload = json!({"code": code});
        vec![unknown(
            "the bridge rejected a command",
            "command_rejected",
            &payload,
        )]
    };
    // What the refusal was about is already gone: a request resolved or cancelled
    // while its answer was on the way is forgotten before the answer is refused.
    let gone = matches!(code, "stale_request" | "stale_generation" | "no_session");
    let Some(command) = state.commands.remove(id) else {
        return if gone { Vec::new() } else { unexpected() };
    };
    let waiter_gone = |waiter: Option<oneshot::Sender<Reply>>, reason: String| {
        waiter.is_none_or(|waiter| waiter.send(Reply::Rejected(reason)).is_err())
    };
    match command.kind {
        Kind::Respond(request) => match state.session.answer_refused(&request, gone) {
            Some(withdrawn) => vec![withdrawn],
            None if gone => Vec::new(),
            None => unexpected(),
        },
        Kind::Submit(submission) | Kind::Steer(submission) => {
            // Unless the bridge still holds an earlier input of that ID, it holds nothing.
            if code != "duplicate_submission" {
                state.session.input_refused(&submission.0);
            }
            if waiter_gone(command.waiter, reason.clone()) {
                return vec![EventKind::SubmissionEvidence {
                    submission,
                    evidence: DeliveryEvidence::Rejected { reason },
                }];
            }
            Vec::new()
        }
        Kind::TaskOutput(task, epoch) => {
            state.session.output_poll_failed(&task, epoch);
            state.mark_poll_failed(&task, epoch);
            waiter_gone(command.waiter, reason);
            Vec::new()
        }
        Kind::Plain | Kind::Open | Kind::Interrupt | Kind::StopTask | Kind::Setting(..) => {
            waiter_gone(command.waiter, reason);
            Vec::new()
        }
    }
}

/// The model, effort and permission mode a Chat's sessions last reported in effect,
/// from what `Session` recorded. The effort and mode are read from `REOPEN_WITH` only,
/// and a mode ticketd does not offer is left out; a record of an Automation agent's
/// session ("don't ask") is not the person's and gives nothing.
pub(super) fn recorded_settings(recorded: Option<&str>) -> StartSettings {
    let Some(Value::Object(recorded)) = recorded.and_then(|text| serde_json::from_str(text).ok())
    else {
        return StartSettings::default();
    };
    let field = |name: &str| {
        recorded
            .get(name)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
    };
    if field("permission_mode") == Some("dontAsk") {
        return StartSettings::default();
    }
    let reopen = |name: &str| {
        recorded
            .get(REOPEN_WITH)
            .and_then(|reopen| reopen.get(name))
            .and_then(Value::as_str)
    };
    StartSettings {
        model: field("model").map(str::to_owned),
        // Only a level the bridge takes: an unknown one would refuse the whole open.
        effort: reopen("effort")
            .filter(|effort| EFFORTS.contains(effort))
            .map(str::to_owned),
        permission: reopen("permission_mode")
            .filter(|mode| super::report::offered_permission(mode))
            .map(str::to_owned),
        ..StartSettings::default()
    }
}

/// `recorded` with `field` of `REOPEN_WITH` set to `value`; the rest unchanged.
pub(super) fn record_reopen_with(
    recorded: Option<&str>,
    field: &str,
    value: &str,
) -> Option<String> {
    let mut recorded: Value = serde_json::from_str(recorded?).ok()?;
    let reopen = recorded
        .as_object_mut()?
        .entry(REOPEN_WITH)
        .or_insert_with(|| json!({}));
    if !reopen.is_object() {
        *reopen = json!({});
    }
    reopen[field] = json!(value);
    Some(recorded.to_string())
}

/// The effort levels the bridge's `open` accepts.
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// The SDK account observation stays on the private wire. Compare only the
/// device-local identity used by the earlier Claude Code probe.
fn verify_opening_account(account: &Value, expected: Option<&str>) -> Result<(), Problem> {
    let (kind, message) = match account["signed_out"].as_bool() {
        Some(true) => (
            ProblemKind::LoginRequired,
            "Sign in to Claude Code for this Chat's folder, then start again.",
        ),
        Some(false)
            if expected.is_none_or(|expected| {
                account["email"]
                    .as_str()
                    .map(crate::device_usage_identity)
                    .as_deref()
                    == Some(expected)
            }) =>
        {
            return Ok(());
        }
        _ => (ProblemKind::Other, CLAUDE_ACCOUNT_CHANGED),
    };
    Err(Problem {
        kind,
        message: message.to_owned(),
        detail: None,
        resets_at: None,
    })
}

fn open_problem(event: &Value, resuming: bool) -> Problem {
    let message = reason(&event["error"]["message"]);
    // ponytail: recognized by wording because the SDK documents no error code for a
    // missing session; confirm against a live Claude Code in #264's live checks.
    let lowered = message.to_lowercase();
    let missing = resuming
        && ["no conversation found", "not found", "does not exist"]
            .iter()
            .any(|wording| lowered.contains(wording));
    Problem {
        kind: if missing {
            ProblemKind::NativeHistoryUnavailable
        } else {
            ProblemKind::Other
        },
        message: format!("Claude Code could not start the session: {message}"),
        detail: Some(ProviderDetail::new(
            event["event"].as_str().unwrap_or("open"),
            &event["error"].to_string(),
        )),
        resets_at: None,
    }
}

/// Opens a new or resumed session over an already spawned bridge.
pub(super) async fn open_over(
    io: Io,
    request: &OpenRequest,
    claude: &Path,
    options: Options,
) -> Result<OpenedRuntime, Problem> {
    let pictures = options.pictures.session(request.chat_id.clone());
    let (connection, events) = Connection::start(io, request.generation, options);
    connection.state().session.set_pictures(pictures);
    match connection.open_session(request, claude).await {
        Ok(capabilities) => Ok(OpenedRuntime {
            runtime: Arc::new(ClaudeRuntime { connection }),
            events,
            capabilities,
        }),
        Err(problem) => {
            connection.close().await;
            Err(problem)
        }
    }
}

/// Runs handshake and a single combined `probe` command (models + account + usage).
pub(super) async fn probe_combined(
    io: Io,
    claude: &Path,
    options: Options,
) -> (
    Inspection,
    Option<HarnessUsage>,
    Option<Result<HarnessOptions, String>>,
) {
    probe_account_and_options(io, claude, options, true).await
}

pub(super) async fn probe_handover_account(
    io: Io,
    claude: &Path,
    options: Options,
    nonce: uuid::Uuid,
) -> HandoverAccountProbe {
    let (inspection, usage, _) = probe_account_and_options(io, claude, options, false).await;
    let login = match inspection {
        Inspection::Installed { login, .. } => login,
        _ => LoginState::Unknown,
    };
    match usage {
        Some(usage) => HandoverAccountProbe::with_binding(
            login,
            usage.identity,
            nonce,
            &[usage.account.as_deref()],
        ),
        None => HandoverAccountProbe::without_binding(login, None),
    }
}

async fn probe_account_and_options(
    io: Io,
    claude: &Path,
    options: Options,
    include_rate_limits: bool,
) -> (
    Inspection,
    Option<HarnessUsage>,
    Option<Result<HarnessOptions, String>>,
) {
    let (connection, _events) = Connection::start(io, RuntimeGeneration(0), options);
    let result = match connection.handshake(claude).await {
        Ok(inspection) => match super::verdict(claude, &inspection) {
            Inspection::Installed {
                executable,
                version,
                mut login,
                capabilities,
            } => {
                let mut ask = json!({
                    "cmd": "probe",
                    "claude_executable": claude.to_string_lossy(),
                    "include_usage": true,
                });
                if !include_rate_limits {
                    ask["include_rate_limits"] = Value::Bool(false);
                }
                let reply = timeout(
                    crate::CHECK_TIMEOUT,
                    connection.call(|_| Ok((ask, Kind::Plain))),
                )
                .await;
                let (usage, listed) = match reply {
                    Ok(CallOutcome::Event(event)) => {
                        let usage = event
                            .get("usage")
                            .filter(|value| value.is_object())
                            .map(usage_report);
                        let account_login_state = account_login(&event["account"]);
                        if login == LoginState::Unknown
                            || (!include_rate_limits && account_login_state != LoginState::Unknown)
                        {
                            login = account_login_state;
                        }
                        if (login == LoginState::Unknown || !include_rate_limits)
                            && usage
                                .as_ref()
                                .is_some_and(|report| report.state == UsageState::SignedOut)
                        {
                            login = LoginState::SignedOut;
                        }
                        let offered = match event["error"].as_str() {
                            Some(error) => {
                                Err(format!("Claude Code did not list its models: {error}"))
                            }
                            None => Ok(super::report::listed_options(
                                event["models"].as_array().map_or(&[][..], Vec::as_slice),
                            )),
                        };
                        (usage, offered)
                    }
                    Ok(CallOutcome::Rejected(reason)) => (None, Err(reason)),
                    Ok(_) => (None, Err("the Claude bridge did not answer".to_owned())),
                    Err(_) => (None, Err("Claude Code took too long to start".to_owned())),
                };
                (
                    Inspection::Installed {
                        executable,
                        version,
                        login,
                        capabilities,
                    },
                    usage,
                    Some(listed),
                )
            }
            other => (other, None, None),
        },
        Err(problem) => (
            Inspection::ProbeFailed {
                reason: problem.message,
            },
            None,
            None,
        ),
    };
    connection.close().await;
    result
}

/// Has the bridge report on the installed Claude Code, then, when it can be used,
/// what it offers. Starts no session that reaches a model and reads no credential:
/// sign-in is what Claude Code itself says of its account while it initializes. The
/// bridge is closed afterwards. The options are `None` when Claude Code can't be used.
pub(super) async fn probe(
    io: Io,
    claude: &Path,
    options: Options,
) -> (Inspection, Option<Result<HarnessOptions, String>>) {
    let (connection, _events) = Connection::start(io, RuntimeGeneration(0), options);
    let result = match connection.handshake(claude).await {
        Ok(inspection) => match super::verdict(claude, &inspection) {
            Inspection::Installed {
                executable,
                version,
                login,
                capabilities,
            } => {
                // Bounded: a slow start leaves sign-in "not checked".
                let listed =
                    tokio::time::timeout(crate::CHECK_TIMEOUT, ask_options(&connection, claude))
                        .await
                        .unwrap_or_else(|_| Err("Claude Code took too long to start".to_owned()));
                let login = match &listed {
                    Ok((_, account)) if login == LoginState::Unknown => *account,
                    _ => login,
                };
                (
                    Inspection::Installed {
                        executable,
                        version,
                        login,
                        capabilities,
                    },
                    Some(listed.map(|(options, _)| options)),
                )
            }
            other => (other, None),
        },
        Err(problem) => (
            Inspection::ProbeFailed {
                reason: problem.message,
            },
            None,
        ),
    };
    connection.close().await;
    result
}

/// Asks the bridge for Claude Code's models through an SDK session that is given no
/// prompt and is closed once it has initialized: nothing reaches a model. Also says
/// how Claude Code reports its account.
async fn ask_options(
    connection: &Connection,
    claude: &Path,
) -> Result<(HarnessOptions, LoginState), String> {
    let ask = json!({"cmd": "options", "claude_executable": claude.to_string_lossy()});
    match connection.call(|_| Ok((ask, Kind::Plain))).await {
        CallOutcome::Event(event) => match event["error"].as_str() {
            Some(error) => Err(format!("Claude Code did not list its models: {error}")),
            None => Ok((
                super::report::listed_options(
                    event["models"].as_array().map_or(&[][..], Vec::as_slice),
                ),
                account_login(&event["account"]),
            )),
        },
        CallOutcome::Rejected(reason) => Err(reason),
        _ => Err("the Claude bridge did not answer".to_owned()),
    }
}

/// Sign-in as Claude Code describes its account (`AccountInfo`): a subscription or
/// OAuth token is signed in; an API key or another provider bills elsewhere;
/// `token_source: "none"` with neither subscription nor API key is signed out.
/// Anything else is not a verdict.
pub(super) fn account_login(account: &Value) -> LoginState {
    let field = |name: &str| account[name].as_str().filter(|value| !value.is_empty());
    if field("api_provider").is_some_and(|provider| provider != "firstParty") {
        return LoginState::NonSubscription;
    }
    if field("subscription_type").is_some() {
        return LoginState::SignedIn;
    }
    if field("api_key_source").is_some_and(|source| source != "none") {
        return LoginState::NonSubscription;
    }
    if let Some(source) = field("token_source") {
        return if source == "none" {
            LoginState::SignedOut
        } else {
            LoginState::SignedIn
        };
    }
    LoginState::Unknown
}

/// Has the bridge list Claude Code's models, after the handshake. The bridge is
/// closed afterwards.
pub(super) async fn probe_options(
    io: Io,
    claude: &Path,
    options: Options,
) -> Result<HarnessOptions, String> {
    let (connection, _events) = Connection::start(io, RuntimeGeneration(0), options);
    let listed = async {
        connection
            .handshake(claude)
            .await
            .map_err(|problem| problem.message)?;
        ask_options(&connection, claude)
            .await
            .map(|(options, _)| options)
    }
    .await;
    connection.close().await;
    listed
}

/// Reads the account's plan limits through the isolated bridge, independently
/// of any Chat. A failed or refused usage request never changes readiness.
pub(super) async fn probe_usage(io: Io, claude: &Path, options: Options) -> HarnessUsage {
    let (connection, _events) = Connection::start(io, RuntimeGeneration(0), options);
    let read = async {
        let inspection = connection.handshake(claude).await.ok()?;
        let version = |name: &str| inspection[name].as_str().and_then(parse_version);
        let installed = version("claude_version")?;
        let built_for = version("sdk_claude_code_version")?;
        if installed < built_for {
            return Some(HarnessUsage::empty(UsageState::NotReported));
        }
        let ask = json!({"cmd": "usage", "claude_executable": claude.to_string_lossy()});
        let CallOutcome::Event(event) = connection.call(|_| Ok((ask, Kind::Plain))).await else {
            return None;
        };
        (event["event"] == "usage").then(|| usage_report(&event))
    };
    let report = timeout(crate::CHECK_TIMEOUT, read).await.ok().flatten();
    connection.close().await;
    report.unwrap_or_else(|| HarnessUsage::empty(UsageState::Unavailable))
}

fn usage_report(event: &Value) -> HarnessUsage {
    let windows: Vec<_> = match event["state"].as_str() {
        Some("reported") => event["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|window| {
                let label = window["label"]
                    .as_str()
                    .filter(|label| !label.trim().is_empty())?;
                let percent = window["used_percent"].as_f64()?;
                (0.0..=100.0).contains(&percent).then(|| UsageWindow {
                    label: label.to_owned(),
                    used_percent: percent,
                    resets_at: window["resets_at"]
                        .as_u64()
                        .filter(|reset| *reset <= 253402300799),
                    scope: if window["scope"] == "account" {
                        Some(crate::UsageScope::Account)
                    } else {
                        window["scope"].get("model").map(|model| {
                            crate::UsageScope::Model(
                                model
                                    .as_str()
                                    .filter(|id| !id.is_empty())
                                    .map(str::to_owned),
                            )
                        })
                    },
                })
            })
            .collect(),
        Some("signed_out") => return HarnessUsage::empty(UsageState::SignedOut),
        Some("not_reported" | "unavailable") => Vec::new(),
        _ => return HarnessUsage::empty(UsageState::Unavailable),
    };
    let (state, read_at) = if event["state"] == "unavailable" {
        (UsageState::Unavailable, None)
    } else if windows.is_empty() {
        (UsageState::NotReported, None)
    } else {
        (
            UsageState::Reported,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|time| time.as_secs()),
        )
    };
    let account = event["account"].as_str();
    HarnessUsage {
        state,
        identity: account.map(crate::device_usage_identity),
        account: account.map(str::to_owned),
        plan: event["plan"].as_str().map(str::to_owned),
        read_at,
        windows,
    }
}

struct ClaudeRuntime {
    connection: Arc<Connection>,
}

fn prepare_attachments(
    attachments: Vec<ChatAttachmentContent>,
) -> io::Result<(Vec<Value>, Option<AttachmentFiles>)> {
    let mut input = Vec::with_capacity(attachments.len());
    let mut files = None;
    for attachment in attachments {
        if let Some(url) = attachment.image_data_url() {
            let (media_type, data) = url
                .strip_prefix("data:")
                .and_then(|url| url.split_once(";base64,"))
                .ok_or(io::ErrorKind::InvalidData)?;
            input.push(json!({"type": "image", "media_type": media_type, "data": data}));
        } else {
            let files = match &files {
                Some(files) => files,
                None => files.insert(AttachmentFiles::new()?),
            };
            let path = files.materialize(&attachment)?;
            let path = path.to_str().ok_or(io::ErrorKind::InvalidData)?;
            input.push(json!({"type": "file", "name": attachment.name(), "path": path}));
        }
    }
    Ok((input, files))
}

impl std::fmt::Debug for ClaudeRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClaudeRuntime")
            .field("generation", &self.connection.wire.generation())
            .finish_non_exhaustive()
    }
}

impl ClaudeRuntime {
    fn stale(&self, command: RuntimeGeneration) -> Option<Refusal> {
        let current = self.connection.wire.generation();
        (command != current).then_some(Refusal::StaleGeneration { current })
    }
}

impl Drop for ClaudeRuntime {
    /// A runtime dropped without `close` still lets go of the process: closing its
    /// input ends the bridge, which ends the reader.
    fn drop(&mut self) {
        {
            let mut state = self.connection.state();
            state.closed = true;
            state.clear_poll_state();
        }
        self.connection.poll_wake.notify_one();
        self.connection.wire.close_on_drop();
    }
}

#[async_trait]
impl HarnessRuntime for ClaudeRuntime {
    async fn submit(&self, submission: Submission) -> DispatchOutcome {
        self.submit_with_admission(submission, None).await
    }

    async fn submit_with_admission(
        &self,
        submission: Submission,
        admission: Option<PromptAdmission>,
    ) -> DispatchOutcome {
        if let Some(refusal) = self.stale(submission.generation) {
            return DispatchOutcome::NotSent(refusal);
        }
        if let Some(refusal) = attachment_refusal(&submission.attachments) {
            return DispatchOutcome::NotSent(refusal);
        }
        let (attachments, files) = if submission.attachments.is_empty() {
            (Vec::new(), None)
        } else {
            let prepared = tokio::task::spawn_blocking(move || {
                prepare_attachments(submission.attachments).inspect_err(|error| {
                    tracing::warn!(error_kind = %error.kind(), "chat attachment handoff failed");
                })
            })
            .await;
            let Ok(Ok(prepared)) = prepared else {
                return DispatchOutcome::NotSent(Refusal::AttachmentUnavailable);
            };
            prepared
        };
        let generation = self.connection.wire.generation().0;
        let steered_turn = match &submission.kind {
            SubmissionKind::Steer { expected_turn } => Some(expected_turn.clone()),
            SubmissionKind::StartTurn => None,
        };
        let outcome = self
            .connection
            .call_with_admission(
                |session| {
                    // A steer joins the turn it names; anything else needs no turn.
                    match (&submission.kind, session.active_turn()) {
                        (SubmissionKind::StartTurn, None) => {}
                        (SubmissionKind::Steer { expected_turn }, Some(active))
                            if active == expected_turn => {}
                        (SubmissionKind::StartTurn | SubmissionKind::Steer { .. }, active) => {
                            return Err(Refusal::TurnMismatch {
                                active: active.cloned(),
                            });
                        }
                    }
                    session.input_written(&submission.submission.0);
                    let mut command = json!({
                        "cmd": "submit",
                        "generation": generation,
                        "submission_id": submission.submission.0,
                        "text": submission.text,
                    });
                    if !submission.context.is_empty() {
                        command["context"] = json!(submission.context);
                    }
                    if !attachments.is_empty() {
                        command["attachments"] = Value::Array(attachments);
                    }
                    let released = session.take_released_steers();
                    if !released.is_empty() {
                        command["abandon_steers"] = json!(released);
                    }
                    let kind = if steered_turn.is_some() {
                        command["steer"] = json!(true);
                        command["allow_active_turn"] = json!(true);
                        Kind::Steer(submission.submission)
                    } else {
                        Kind::Submit(submission.submission)
                    };
                    Ok((command, kind))
                },
                admission,
                files,
            )
            .await;
        match outcome {
            CallOutcome::Refused(refusal) => DispatchOutcome::NotSent(refusal),
            // A steer settles when Claude Code started it: that is the acknowledgment.
            CallOutcome::Event(_) if steered_turn.is_some() => steered_turn
                .map_or(DispatchOutcome::Written, |turn| {
                    DispatchOutcome::Acknowledged { turn }
                }),
            // The SDK took the input, or nothing was heard in time. Neither is an
            // acknowledgment; processing and the result arrive as events.
            CallOutcome::Event(_) | CallOutcome::TimedOut => DispatchOutcome::Written,
            CallOutcome::Rejected(reason) => DispatchOutcome::Rejected { reason },
            CallOutcome::NotDelivered => DispatchOutcome::NotSent(Refusal::RuntimeClosed),
            CallOutcome::Lost => DispatchOutcome::UnknownAfterLoss,
        }
    }

    async fn respond(&self, response: InteractionResponse) -> RespondOutcome {
        if let Some(refusal) = self.stale(response.generation) {
            return RespondOutcome::NotSent(refusal);
        }
        let generation = self.connection.wire.generation().0;
        let written = self
            .connection
            .write(false, |session| {
                let decision = session.answer(&response.request, &response.answer)?;
                let command = json!({
                    "cmd": "respond",
                    "generation": generation,
                    "request_id": response.request.0,
                    "decision": decision,
                });
                Ok((command, Kind::Respond(response.request.clone())))
            })
            .await;
        match written {
            Ok(_) => RespondOutcome::Sent,
            Err(WriteFailure::Refused(refusal)) => RespondOutcome::NotSent(refusal),
            Err(WriteFailure::Lost) => RespondOutcome::UnknownAfterLoss,
        }
    }

    async fn interrupt(&self, request: InterruptRequest) -> InterruptOutcome {
        if let Some(refusal) = self.stale(request.generation) {
            return InterruptOutcome::NotSent(refusal);
        }
        let generation = self.connection.wire.generation().0;
        let outcome = self
            .connection
            .call(|session| {
                if session.active_turn() != Some(&request.expected_turn) {
                    return Err(Refusal::TurnMismatch {
                        active: session.active_turn().cloned(),
                    });
                }
                session.interrupt_written();
                let command = json!({"cmd": "interrupt", "generation": generation});
                Ok((command, Kind::Interrupt))
            })
            .await;
        match outcome {
            CallOutcome::Refused(refusal) => InterruptOutcome::NotSent(refusal),
            CallOutcome::Event(_) => InterruptOutcome::Acknowledged,
            CallOutcome::Rejected(_)
            | CallOutcome::NotDelivered
            | CallOutcome::TimedOut
            | CallOutcome::Lost => InterruptOutcome::Unconfirmed,
        }
    }

    /// Stops one background sub-agent through the SDK's `stopTask`. Claude Code reports
    /// the task ended as a task notification; the session knows ticketd asked, so that end
    /// is the person's.
    async fn stop_sub_agent(&self, request: StopSubAgentRequest) -> StopSubAgentOutcome {
        if self.stale(request.generation).is_some() {
            return StopSubAgentOutcome::NotRunning;
        }
        let generation = self.connection.wire.generation().0;
        let task = request.sub_agent.0.clone();
        let outcome = self
            .connection
            .call(|session| {
                session.stop_asked(&task)?;
                let command =
                    json!({"cmd": "stop_task", "generation": generation, "task_id": task});
                Ok((command, Kind::StopTask))
            })
            .await;
        match outcome {
            CallOutcome::Refused(Refusal::UnknownSubAgent | Refusal::StaleGeneration { .. }) => {
                StopSubAgentOutcome::NotRunning
            }
            CallOutcome::Refused(_) => StopSubAgentOutcome::Unconfirmed,
            CallOutcome::Event(event) if event["outcome"] == "asked" => StopSubAgentOutcome::Asked,
            CallOutcome::Event(event) => {
                self.connection
                    .state()
                    .session
                    .stop_not_asked(&request.sub_agent.0);
                StopSubAgentOutcome::Refused {
                    reason: reason(&event["message"]),
                }
            }
            CallOutcome::Rejected(reason) => {
                self.connection
                    .state()
                    .session
                    .stop_not_asked(&request.sub_agent.0);
                StopSubAgentOutcome::Refused { reason }
            }
            CallOutcome::NotDelivered | CallOutcome::TimedOut | CallOutcome::Lost => {
                StopSubAgentOutcome::Unconfirmed
            }
        }
    }

    /// Stops one background task through the SDK's `stopTask`. Claude Code reports the task
    /// ended as a task notification; the session knows ticketd asked, so that end is the
    /// person's.
    async fn stop_background_task(
        &self,
        request: StopBackgroundTaskRequest,
    ) -> StopBackgroundTaskOutcome {
        if let Some(refusal) = self.stale(request.generation) {
            return StopBackgroundTaskOutcome::NotSent(refusal);
        }
        let generation = self.connection.wire.generation().0;
        let task = request.task.0.clone();
        let outcome = self
            .connection
            .call(|session| {
                session.task_stop_asked(&task)?;
                let command =
                    json!({"cmd": "stop_task", "generation": generation, "task_id": task});
                Ok((command, Kind::StopTask))
            })
            .await;
        let not_asked = || {
            self.connection
                .state()
                .session
                .task_stop_not_asked(&request.task.0)
        };
        match outcome {
            CallOutcome::Refused(Refusal::UnknownBackgroundTask) => {
                StopBackgroundTaskOutcome::NotRunning
            }
            CallOutcome::Refused(refusal) => StopBackgroundTaskOutcome::NotSent(refusal),
            CallOutcome::Event(event) if event["outcome"] == "asked" => {
                StopBackgroundTaskOutcome::Asked
            }
            CallOutcome::Event(event) => {
                not_asked();
                StopBackgroundTaskOutcome::Refused {
                    reason: reason(&event["message"]),
                }
            }
            CallOutcome::Rejected(reason) => {
                not_asked();
                StopBackgroundTaskOutcome::Refused { reason }
            }
            CallOutcome::NotDelivered | CallOutcome::TimedOut | CallOutcome::Lost => {
                StopBackgroundTaskOutcome::Unconfirmed
            }
        }
    }

    /// Claude Code applies a change from its next request; the supervisor sends it
    /// only between turns, so a turn never changes model part-way.
    async fn change_setting(&self, change: SettingChange) -> SettingOutcome {
        if self.stale(change.generation).is_some() {
            return SettingOutcome::Refused {
                reason: "the session it was meant for has ended".to_owned(),
            };
        }
        let kind = match change.setting {
            SettingKey::Model => "model",
            SettingKey::Effort => "effort",
            SettingKey::Permission => "permission",
        };
        let command = json!({
            "cmd": "set_setting",
            "generation": self.connection.wire.generation().0,
            "setting": {"kind": kind, "value": change.value},
        });
        let kind = Kind::Setting(change.setting, change.value.clone());
        match self.connection.call(|_| Ok((command, kind))).await {
            CallOutcome::Event(event) if event["outcome"] == "applied" => {
                if change.setting == SettingKey::Effort {
                    self.connection
                        .state()
                        .session
                        .effort_in_effect(Some(change.value.clone()));
                }
                SettingOutcome::Applied
            }
            CallOutcome::Event(event) => SettingOutcome::Refused {
                reason: reason(&event["message"]),
            },
            CallOutcome::Rejected(reason) => SettingOutcome::Refused { reason },
            CallOutcome::Refused(_) | CallOutcome::NotDelivered => SettingOutcome::Refused {
                reason: "the session has ended".to_owned(),
            },
            CallOutcome::TimedOut | CallOutcome::Lost => SettingOutcome::Unconfirmed,
        }
    }

    async fn close(&self) -> CloseOutcome {
        let outcome = self.connection.close().await;
        if matches!(outcome, CloseOutcome::Confirmed { .. }) {
            // Claude can use accepted paths again while its session stays open.
            self.connection.state().attachment_files.clear();
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripted::pipes;

    #[tokio::test(start_paused = true)]
    async fn a_full_claude_event_stream_fails_pending_calls_and_reports_saturation() {
        let (mut peer, io) = pipes();
        let (connection, mut events) =
            Connection::start(io, RuntimeGeneration(7), Options::default());
        let call = tokio::spawn(async move {
            connection
                .call(|_| Ok((json!({"cmd": "usage"}), Kind::Plain)))
                .await
        });
        assert_eq!(peer.written().await["cmd"], "usage");
        peer.send(&"{}\n".repeat(EVENT_BUFFER + 1)).await;
        assert!(matches!(call.await, Ok(CallOutcome::Lost)));
        peer.exit(19);

        for _ in 0..=EVENT_BUFFER {
            assert!(
                events.recv().await.is_some(),
                "a parsed frame should survive saturation"
            );
        }
        assert!(matches!(
            events.recv().await,
            Some(RuntimeEvent {
                generation: RuntimeGeneration(7),
                kind: EventKind::RuntimeLost { exit_code: Some(19), diagnostics },
            }) if diagnostics.contains("event buffer")
        ));
        assert_eq!(events.recv().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn commands_nobody_waits_for_are_forgotten_once_the_bridge_shows_they_went_through() {
        let (_peer, io) = pipes();
        let (connection, _events) = Connection::start(io, RuntimeGeneration(7), Options::default());
        let event = |event: Value| Line::Complete(event.to_string().into_bytes());

        for round in 0..3 {
            let request = NativeRequestId::new(format!("request-{round}"));
            let answer = json!({"cmd": "respond", "request_id": request.0});
            let written = connection.write(false, |_| Ok((answer, Kind::Respond(request.clone()))));
            assert!(written.await.is_ok());
            let decline = json!({"cmd": "respond", "request_id": "undisplayable"});
            assert!(
                connection
                    .write(false, |_| Ok((decline, Kind::Plain)))
                    .await
                    .is_ok()
            );
            let submission = SubmissionId::new(format!("submission-{round}"));
            let submit = json!({"cmd": "submit", "submission_id": submission.0});
            let written =
                connection.write(false, |_| Ok((submit, Kind::Submit(submission.clone()))));
            assert!(written.await.is_ok());
            assert_eq!(connection.state().commands.len(), 2);

            connection.apply(event(json!({
                "v": PROTOCOL, "event": "request_resolved", "generation": 7, "request_id": request.0,
            })));
            connection.apply(event(json!({
                "v": PROTOCOL, "event": "input_processing", "generation": 7,
                "submission_ids": [submission.0],
            })));

            assert!(connection.state().commands.is_empty());
        }
    }

    /// A steer whose reply timed out may still be refused: the refusal returns it to the
    /// queue instead of leaving it uncertain.
    #[tokio::test(start_paused = true)]
    async fn a_steer_refused_after_its_reply_timed_out_is_rejected() {
        let (_peer, io) = pipes();
        let (connection, _events) = Connection::start(io, RuntimeGeneration(7), Options::default());
        let submission = SubmissionId::new("steer");
        let outcome = connection
            .call(|_| {
                Ok((
                    json!({"cmd": "submit", "submission_id": submission.0}),
                    Kind::Steer(submission.clone()),
                ))
            })
            .await;
        assert!(matches!(outcome, CallOutcome::TimedOut));

        let applied = connection.apply(Line::Complete(
            json!({
                "v": PROTOCOL, "event": "command_rejected", "generation": 7, "id": "c1",
                "code": "turn_active", "message": "no",
            })
            .to_string()
            .into_bytes(),
        ));

        assert!(
            matches!(
                applied.events.as_slice(),
                [EventKind::SubmissionEvidence {
                    evidence: DeliveryEvidence::Rejected { .. },
                    ..
                }]
            ),
            "{:?}",
            applied.events
        );
    }
}
