//! Codex's sub-agents: the child threads of the Chat's thread.
//!
//! Codex runs a sub-agent as a thread of its own on the same app-server process, in
//! either of its multi-agent versions. v2 announces one with a `subAgentActivity` item
//! (`agentThreadId`, `agentPath`, `model`) in the thread that started it; v1 with a
//! `collabAgentToolCall` of the tool `spawnAgent` (`receiverThreadIds`). Either way the
//! child's own frames name the child's `threadId` and carry the child's own turn IDs, and
//! its `turn/started` says the turn it belongs to (`rootTurnId`). They are routed by
//! thread here; none of them is a turn of the Chat, and none changes the Chat's thread's
//! active turn.
//!
//! One record per child thread. Each turn the child runs is a run of it: a new
//! `turn/started` of a child that ended its last turn is the same sub-agent run again.
//! A child's status is its own turns', never its parent's: it goes on when the parent's
//! turn ends or is interrupted (captures `codex-probe2`, `codex-probe3`).

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::{
    EventKind, HashMap, HashSet, Instant, NativeItemId, NativeSubAgentId, Refusal, Reply, Session,
    SubmissionId, ToolProgress, ToolStatus, delta, item_status, progress_output, text,
    tool_evidence, tool_title,
};
use crate::contract::{
    NativeTurnId, SendSubAgentRequest, SubAgentOutcome, SubAgentStart, SubAgentStopper,
    SubmissionKind,
};

/// The multi-agent v1 tool that starts a child.
const SPAWN: &str = "spawnAgent";

/// Bounds evidence kept for input acknowledgments and lifecycle frames arriving out of order.
const MAX_REMEMBERED_INPUTS: usize = 64;

/// One piece of evidence for a person-started run that was never current.
#[derive(Debug)]
enum DirectRun {
    Accepted(SubmissionId),
    Ended {
        outcome: SubAgentOutcome,
        detail: Option<String>,
    },
}

/// A child thread of the Chat's thread.
#[derive(Debug)]
pub(super) struct Child {
    thread: String,
    /// The child thread that started it; `None` when the Chat's own thread did.
    parent: Option<String>,
    /// The tool call (a Step) that started it, when its announcement named one.
    tool: Option<String>,
    /// The turn it runs now.
    turn: Option<String>,
    /// The latest turn it began, running or over: the run a late announcement is about.
    run: Option<String>,
    seen_turns: HashSet<String>,
    /// Starts reported while this child still had another current turn.
    overlapping_starts: VecDeque<(String, Option<String>)>,
    /// Another turn has started since the current run began. Thread-wide cleanup
    /// could affect the other turn's commands even if that turn has since ended.
    overlapping_start_seen: bool,
    direct_runs: VecDeque<(String, DirectRun)>,
    /// A metadata reply from before the current load or metadata notification is stale.
    metadata_revision: u64,
    metadata_read_run: Option<String>,
    metadata_reported: bool,
    unloaded: bool,
    written_inputs: VecDeque<(SubmissionId, SubmissionKind)>,
    /// A new direct message has been written but its run is not yet known.
    pending_start: Option<SubmissionId>,
    /// An echo can confirm receipt before the adapter sees the new run's lifecycle.
    pending_start_run: Option<String>,
    /// A person-started run must not be attributed to a concurrent Main Chat turn.
    started_by_person: bool,
    /// The turn ticketd asked Codex to interrupt: how that turn ended is then the
    /// person's doing.
    stopping: Option<String>,
    /// The last turn ticketd asked Codex to interrupt that has since ended: Codex can
    /// complete the command the Stop cut off after it reports the turn interrupted, and
    /// that command is still the Stop's doing, not a failure.
    stopped: Option<String>,
    /// Its tool calls that have not finished, for their live output.
    tools: HashMap<String, ToolProgress>,
}

impl Child {
    pub(super) fn next_coalesced_flush(&self, now: Instant) -> Option<Instant> {
        self.tools
            .values()
            .filter_map(|progress| progress.flush_due(now))
            .min()
    }

    pub(super) fn has_due_coalesced_tool(&self, now: Instant, force: bool) -> bool {
        self.tools.values().any(|progress| {
            progress.dirty && (force || progress.flush_due(now).is_some_and(|due| due <= now))
        })
    }

    pub(super) fn take_next_due_coalesced_tool(
        &mut self,
        now: Instant,
        force: bool,
    ) -> Option<EventKind> {
        for (item_id, progress) in &mut self.tools {
            if let Some((_, title, output, detail)) = progress.take_coalesced_snapshot(now, force) {
                return Some(EventKind::SubAgentToolUpdated {
                    sub_agent: NativeSubAgentId::new(&self.thread),
                    item: NativeItemId::new(item_id),
                    title,
                    status: ToolStatus::Running,
                    output: Some(output),
                    detail,
                });
            }
        }
        None
    }

    pub(super) fn flush_coalesced_tools(
        &mut self,
        now: Instant,
        force: bool,
        events: &mut Vec<EventKind>,
    ) {
        for (item_id, progress) in &mut self.tools {
            if let Some((_, title, output, detail)) = progress.take_coalesced_snapshot(now, force) {
                events.push(EventKind::SubAgentToolUpdated {
                    sub_agent: NativeSubAgentId::new(&self.thread),
                    item: NativeItemId::new(item_id),
                    title,
                    status: ToolStatus::Running,
                    output: Some(output),
                    detail,
                });
            }
        }
    }

    fn is_other_known_turn(&self, turn: &str) -> bool {
        // Some items name the root turn. Only a recognized child turn can show that
        // this frame belongs to a different run.
        self.run.as_deref() != Some(turn)
            && (self.seen_turns.contains(turn) || self.has_overlapping_start(turn))
    }

    fn has_overlapping_start(&self, turn: &str) -> bool {
        self.overlapping_starts.iter().any(|(id, _)| id == turn)
    }

    fn has_unconfirmed_input(&self) -> bool {
        self.written_inputs
            .iter()
            .any(|(_, kind)| matches!(kind, SubmissionKind::StartTurn))
    }

    fn forget_unmatched_ends(&mut self) {
        if !self.has_unconfirmed_input() {
            self.direct_runs
                .retain(|(_, run)| matches!(run, DirectRun::Accepted(_)));
        }
    }

    fn take_direct_run(&mut self, turn: &str) -> Option<DirectRun> {
        let index = self.direct_runs.iter().position(|(id, _)| id == turn)?;
        self.direct_runs.remove(index).map(|(_, run)| run)
    }

    fn remember_direct_run(&mut self, turn: &str, run: DirectRun) {
        if self.direct_runs.len() == MAX_REMEMBERED_INPUTS {
            if let Some(oldest) = self
                .direct_runs
                .iter()
                .position(|(_, evidence)| matches!(evidence, DirectRun::Ended { .. }))
            {
                self.direct_runs.remove(oldest);
            } else if matches!(&run, DirectRun::Ended { .. }) {
                return;
            } else {
                self.direct_runs.pop_front();
            }
        }
        self.direct_runs.push_back((turn.to_owned(), run));
    }

    fn confirm_direct_run(&mut self, turn: &str, submission: &SubmissionId) -> Option<EventKind> {
        if let Some(DirectRun::Ended { outcome, detail }) = self.take_direct_run(turn) {
            return Some(self.ended_direct_input(turn, submission.clone(), outcome, detail));
        }
        if !self.seen_turns.contains(turn) {
            self.remember_direct_run(turn, DirectRun::Accepted(submission.clone()));
        }
        None
    }

    fn ended_direct_input(
        &mut self,
        turn: &str,
        submission: SubmissionId,
        outcome: SubAgentOutcome,
        detail: Option<String>,
    ) -> EventKind {
        if self.pending_start.as_ref() == Some(&submission) {
            self.pending_start = None;
            self.pending_start_run = None;
        }
        EventKind::SubAgentInputEnded {
            sub_agent: NativeSubAgentId::new(&self.thread),
            submission,
            run: NativeTurnId::new(turn),
            outcome,
            detail,
        }
    }
}

/// What a person reads as a sub-agent's name: the last part of its path, in words.
fn agent_name(path: &str) -> Option<String> {
    let name = path.rsplit('/').find(|part| !part.is_empty())?;
    let words = name.replace(['_', '-'], " ");
    let mut letters = words.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// A child's run began, as the Chat's host is told.
fn started(child: &Child, run: Option<String>, tool: Option<&str>, native: Value) -> EventKind {
    EventKind::SubAgentStarted(SubAgentStart {
        sub_agent: NativeSubAgentId::new(&child.thread),
        run,
        parent: child.parent.as_deref().map(NativeSubAgentId::new),
        tool: tool.map(NativeItemId::new),
        // Codex's children run on when their parent's turn ends.
        background: true,
        started_by_person: child.started_by_person,
        native,
    })
}

fn accepts_direct_input(thread: &Value) -> bool {
    thread["canAcceptDirectInput"].as_bool() == Some(true)
        && text(thread, &["status", "type"]) != Some("notLoaded")
}

fn direct_input(thread: &str, available: bool) -> EventKind {
    EventKind::SubAgentDirectInput {
        sub_agent: NativeSubAgentId::new(thread),
        available,
    }
}

fn accepted_input(
    sub_agent: NativeSubAgentId,
    submission: SubmissionId,
    run: NativeTurnId,
    launch_confirmed: bool,
) -> EventKind {
    EventKind::SubAgentInputAccepted {
        sub_agent,
        submission,
        run,
        launch_confirmed,
    }
}

pub(in crate::codex) fn child_input_acknowledged(
    kind: &SubmissionKind,
    result: &Value,
) -> Option<NativeTurnId> {
    match kind {
        SubmissionKind::StartTurn => text(result, &["turn", "id"]).map(NativeTurnId::new),
        SubmissionKind::Steer { expected_turn } => text(result, &["turnId"])
            .filter(|id| *id == expected_turn.0)
            .map(NativeTurnId::new),
    }
}

impl Session {
    fn child(&self, thread: &str) -> Option<&Child> {
        self.children.iter().find(|child| child.thread == thread)
    }

    fn child_mut(&mut self, thread: &str) -> Option<&mut Child> {
        self.children
            .iter_mut()
            .find(|child| child.thread == thread)
    }

    /// The child that started a thread's work: `None` when it is the Chat's own thread.
    fn spawner(&self, thread: &str) -> Option<String> {
        (self.thread() != Some(thread)).then(|| thread.to_owned())
    }

    /// A child was announced: registers it, or says more of one already seen.
    fn announce(
        &mut self,
        thread: &str,
        parent: Option<String>,
        tool: Option<&str>,
        native: Value,
    ) -> Vec<EventKind> {
        if let Some(child) = self.child_mut(thread) {
            // Its own frames came first, so it was taken for the Chat's own child with no
            // launching Step: the announcement says whose it is. The run it already has
            // is named, so this opens no other.
            let parent_known = parent.is_some() && child.parent.is_none();
            let tool_known = tool.is_some() && child.tool.is_none();
            if parent_known || tool_known {
                if parent_known {
                    child.parent = parent;
                }
                if tool_known {
                    child.tool = tool.map(str::to_owned);
                }
                let child = &*child;
                return vec![started(
                    child,
                    child.run.clone(),
                    child.tool.as_deref(),
                    native,
                )];
            }
            return vec![EventKind::SubAgentUpdated {
                sub_agent: NativeSubAgentId::new(thread),
                run: None,
                background: None,
                native: Some(native),
            }];
        }
        let child = Child {
            thread: thread.to_owned(),
            parent,
            tool: tool.map(str::to_owned),
            turn: None,
            run: None,
            seen_turns: HashSet::new(),
            overlapping_starts: VecDeque::new(),
            overlapping_start_seen: false,
            direct_runs: VecDeque::new(),
            metadata_revision: 0,
            metadata_read_run: None,
            metadata_reported: false,
            unloaded: false,
            written_inputs: VecDeque::new(),
            pending_start: None,
            pending_start_run: None,
            started_by_person: false,
            stopping: None,
            stopped: None,
            tools: HashMap::new(),
        };
        let event = started(&child, None, tool, native);
        self.children.push(child);
        let mut events = vec![event];
        if self.direct_input_threads.contains(thread) {
            events.push(direct_input(thread, true));
        }
        events
    }

    /// A child thread's frame arrived before the child was announced: it is a child all
    /// the same, started by the Chat's own thread as far as anyone can tell.
    pub(super) fn known(
        &mut self,
        thread: &str,
        turn: Option<&str>,
        native: Value,
    ) -> Vec<EventKind> {
        if self.child(thread).is_some() {
            return Vec::new();
        }
        let child = Child {
            thread: thread.to_owned(),
            parent: None,
            tool: None,
            turn: turn.map(str::to_owned),
            run: turn.map(str::to_owned),
            seen_turns: turn.into_iter().map(str::to_owned).collect(),
            overlapping_starts: VecDeque::new(),
            overlapping_start_seen: false,
            direct_runs: VecDeque::new(),
            metadata_revision: 0,
            metadata_read_run: None,
            metadata_reported: false,
            unloaded: false,
            written_inputs: VecDeque::new(),
            pending_start: None,
            pending_start_run: None,
            started_by_person: false,
            stopping: None,
            stopped: None,
            tools: HashMap::new(),
        };
        let event = started(&child, turn.map(str::to_owned), None, native);
        self.children.push(child);
        let mut events = vec![event];
        if self.direct_input_threads.contains(thread) {
            events.push(direct_input(thread, true));
        }
        events
    }

    /// A notification about a thread that is not the Chat's own: a sub-agent's.
    pub(super) fn child_notification(&mut self, method: &str, params: &Value) -> Vec<EventKind> {
        let Some(thread) = text(params, &["threadId"]) else {
            return Vec::new();
        };
        match method {
            "thread/closed" => self.child_unloaded(thread),
            "thread/status/changed" => match text(params, &["status", "type"]) {
                Some("notLoaded") => self.child_unloaded(thread),
                Some("idle" | "active") => self.child_loaded(thread),
                _ => Vec::new(),
            },
            "turn/started" => text(params, &["turn", "id"])
                .map(|turn| {
                    let root = text(params, &["turn", "rootTurnId"]);
                    self.child_turn_started(thread, turn, root)
                })
                .unwrap_or_default(),
            "turn/completed" => params
                .get("turn")
                .map(|turn| self.child_turn_completed(thread, turn, true))
                .unwrap_or_default(),
            "item/started" => self.child_item(thread, params, false),
            "item/completed" => self.child_item(thread, params, true),
            "item/commandExecution/outputDelta" => self.child_tool_output(thread, params),
            "item/commandExecution/terminalInteraction" => {
                // Its owner must be known before it announces a task, so a list names it
                // and a stop finds it. No turn is named: the interaction is no run evidence.
                let mut events = self.known(thread, None, json!({}));
                events.extend(self.terminal_interaction(params));
                events
            }
            "thread/tokenUsage/updated" => self.child_token_usage(thread, params),
            // What a child asked was answered, or taken back by Codex.
            "serverRequest/resolved" => params
                .get("requestId")
                .and_then(|id| self.runtime.resolve_request(&super::request_key(id)))
                .into_iter()
                .collect(),
            // A child's other reports are never the Chat's.
            _ => Vec::new(),
        }
    }

    pub(super) fn child_thread_started(
        &mut self,
        thread: &str,
        metadata: &Value,
    ) -> Vec<EventKind> {
        if text(metadata, &["status", "type"]) == Some("notLoaded") {
            return self.child_unloaded(thread);
        }
        if let Some(child) = self.child_mut(thread) {
            child.metadata_revision += 1;
            child.metadata_reported = metadata["canAcceptDirectInput"].is_boolean();
            child.unloaded = false;
        }
        self.child_direct_input(thread, accepts_direct_input(metadata))
    }

    pub(in crate::codex) fn prepare_child_read(&mut self, thread: &str) -> Result<u64, Refusal> {
        if !self.reports_direct_input_metadata || self.direct_input_threads.contains(thread) {
            return Err(Refusal::Unsupported);
        }
        let child = self.child_mut(thread).ok_or(Refusal::Unsupported)?;
        let run = child.run.as_ref().ok_or(Refusal::Unsupported)?;
        if child.unloaded
            || child.metadata_reported
            || child.metadata_read_run.as_ref() == Some(run)
        {
            return Err(Refusal::Unsupported);
        }
        // An unavailable or failed read is retried on a new run or load, once.
        child.metadata_read_run = Some(run.clone());
        child.metadata_revision += 1;
        Ok(child.metadata_revision)
    }

    pub(super) fn child_read_reply(
        &mut self,
        thread: &str,
        revision: u64,
        result: &Value,
    ) -> Vec<EventKind> {
        let metadata = &result["thread"];
        let Some(child) = self.child_mut(thread) else {
            return Vec::new();
        };
        if text(metadata, &["id"]) != Some(thread) || child.metadata_revision != revision {
            return Vec::new();
        }
        if text(metadata, &["status", "type"]) == Some("notLoaded") {
            return self.child_unloaded(thread);
        }
        child.metadata_reported = metadata["canAcceptDirectInput"].is_boolean();
        self.child_direct_input(thread, accepts_direct_input(metadata))
    }

    fn child_direct_input(&mut self, thread: &str, available: bool) -> Vec<EventKind> {
        let changed = if available {
            self.direct_input_threads.insert(thread.to_owned())
        } else {
            self.direct_input_threads.remove(thread)
        };
        if changed && self.child(thread).is_some() {
            vec![direct_input(thread, available)]
        } else {
            Vec::new()
        }
    }

    fn child_unloaded(&mut self, thread: &str) -> Vec<EventKind> {
        let invalidated = self.child_mut(thread).and_then(|child| {
            child.pending_start_run = None;
            child.metadata_revision += 1;
            child.metadata_read_run = None;
            child.metadata_reported = false;
            child.unloaded = true;
            child.pending_start.take()
        });
        let mut events = self.child_direct_input(thread, false);
        if let Some(submission) = invalidated {
            events.push(EventKind::SubAgentStartInvalidated {
                sub_agent: NativeSubAgentId::new(thread),
                submission,
            });
        }
        events
    }

    fn child_loaded(&mut self, thread: &str) -> Vec<EventKind> {
        if let Some(child) = self.child_mut(thread)
            && std::mem::take(&mut child.unloaded)
        {
            return vec![EventKind::SubAgentDirectInputRefreshNeeded(
                NativeSubAgentId::new(thread),
            )];
        }
        Vec::new()
    }

    pub(in crate::codex) fn prepare_child_input(
        &mut self,
        request: &SendSubAgentRequest,
    ) -> Result<(), Refusal> {
        let thread = &request.sub_agent.0;
        if !self.direct_input_threads.contains(thread) {
            return Err(Refusal::Unsupported);
        }
        let child = self.child_mut(thread).ok_or(Refusal::Unsupported)?;
        let active = child.turn.as_deref().map(NativeTurnId::new);
        if child.pending_start.is_some()
            || child.written_inputs.iter().any(|(_, written)| {
                matches!(
                    (written, &request.kind),
                    (SubmissionKind::Steer { expected_turn: written },
                     SubmissionKind::Steer { expected_turn: requested }) if written == requested
                )
            })
        {
            return Err(Refusal::StartUnconfirmed);
        }
        match &request.kind {
            SubmissionKind::StartTurn if active.is_none() && child.run.is_some() => {
                child.pending_start = Some(request.submission.clone());
            }
            SubmissionKind::StartTurn if child.run.is_none() => {
                return Err(Refusal::StartUnconfirmed);
            }
            SubmissionKind::Steer { expected_turn } if active.as_ref() == Some(expected_turn) => {}
            _ => return Err(Refusal::TurnMismatch { active }),
        }
        if child.written_inputs.len() == MAX_REMEMBERED_INPUTS {
            child.written_inputs.pop_front();
        }
        child
            .written_inputs
            .push_back((request.submission.clone(), request.kind.clone()));
        Ok(())
    }

    pub(super) fn child_input_reply(
        &mut self,
        sub_agent: &NativeSubAgentId,
        submission: &SubmissionId,
        kind: &SubmissionKind,
        reply: &Reply,
        late: bool,
    ) -> Vec<EventKind> {
        let thread = &sub_agent.0;
        let start_reply = matches!(kind, SubmissionKind::StartTurn);
        let pending_start = self
            .child(thread)
            .is_some_and(|child| child.pending_start.as_ref() == Some(submission));
        let Ok(result) = reply else {
            if let Some(child) = self.child_mut(thread) {
                child
                    .written_inputs
                    .retain(|(written, _)| written != submission);
                if pending_start {
                    child.pending_start = None;
                    child.pending_start_run = None;
                }
                child.forget_unmatched_ends();
            }
            return late
                .then(|| EventKind::SubAgentInputRejected {
                    sub_agent: sub_agent.clone(),
                    submission: submission.clone(),
                })
                .into_iter()
                .collect();
        };
        let Some(turn) = child_input_acknowledged(kind, result) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if pending_start
            && self.direct_input_threads.contains(thread)
            && self
                .child(thread)
                .is_some_and(|child| child.turn.as_deref().is_none_or(|active| active == turn.0))
        {
            let root = text(result, &["turn", "rootTurnId"]);
            events.extend(self.child_turn_started(thread, &turn.0, root));
        }
        let mut ended = None;
        if let Some(child) = self.child_mut(thread) {
            if start_reply {
                ended = child.confirm_direct_run(&turn.0, submission);
            }
            child
                .written_inputs
                .retain(|(written, _)| written != submission);
            child.forget_unmatched_ends();
            if pending_start {
                child.pending_start = None;
                child.pending_start_run = None;
            }
        }
        if start_reply
            && ended.is_none()
            && let Some(native) = result.get("turn")
        {
            // The reply already had its own chance to start the matched reservation.
            // Its terminal evidence cannot claim another submission's reservation.
            events.extend(self.child_turn_completed(thread, native, false));
        }
        if !events
            .iter()
            .any(|event| matches!(event, EventKind::SubAgentInputEnded { .. }))
        {
            events.push(ended.unwrap_or_else(|| {
                accepted_input(sub_agent.clone(), submission.clone(), turn, true)
            }));
        }
        events
    }

    fn child_input_echo(&mut self, thread: &str, turn: &str, client: &str) -> Vec<EventKind> {
        let Some(child) = self.child_mut(thread) else {
            return Vec::new();
        };
        let Some(index) = child.written_inputs.iter().position(|(submission, kind)| {
            submission.0 == client
                && match kind {
                    SubmissionKind::StartTurn => true,
                    SubmissionKind::Steer { expected_turn } => expected_turn.0 == turn,
                }
        }) else {
            return Vec::new();
        };
        let Some((submission, kind)) = child.written_inputs.remove(index) else {
            return Vec::new();
        };
        if matches!(kind, SubmissionKind::StartTurn)
            && let Some(ended) = child.confirm_direct_run(turn, &submission)
        {
            child.forget_unmatched_ends();
            return vec![ended];
        }
        child.forget_unmatched_ends();
        let launch_confirmed = child.seen_turns.contains(turn);
        if child.pending_start.as_ref() == Some(&submission) {
            if launch_confirmed {
                child.pending_start = None;
                child.pending_start_run = None;
            } else {
                // Keep the start reserved while we still need the run's lifecycle.
                child.pending_start_run = Some(turn.to_owned());
            }
        }
        vec![accepted_input(
            NativeSubAgentId::new(thread),
            submission,
            NativeTurnId::new(turn),
            launch_confirmed,
        )]
    }

    fn child_token_usage(&mut self, thread: &str, params: &Value) -> Vec<EventKind> {
        let (Some(turn), Some(total)) = (
            text(params, &["turnId"]),
            params
                .pointer("/tokenUsage/total/totalTokens")
                .and_then(Value::as_u64),
        ) else {
            return Vec::new();
        };
        let mut events = if self
            .child(thread)
            .and_then(|child| child.run.as_ref())
            .is_none()
        {
            self.child_turn_started(thread, turn, None)
        } else {
            Vec::new()
        };
        if self.child(thread).and_then(|child| child.run.as_deref()) == Some(turn) {
            events.push(EventKind::SubAgentUpdated {
                sub_agent: NativeSubAgentId::new(thread),
                run: Some(turn.to_owned()),
                background: None,
                native: Some(json!({"usage": {"total_tokens": total}})),
            });
        }
        events
    }

    fn child_turn_started(
        &mut self,
        thread: &str,
        turn: &str,
        root: Option<&str>,
    ) -> Vec<EventKind> {
        let native = json!({"root_turn": root});
        if self.child(thread).is_none() {
            // Not announced: this frame registers it, with this turn as its first run.
            return self.known(thread, Some(turn), native);
        }
        let Some(child) = self.child_mut(thread) else {
            return Vec::new();
        };
        if child.turn.is_some() {
            if !child.seen_turns.contains(turn) && !child.has_overlapping_start(turn) {
                child
                    .overlapping_starts
                    .push_back((turn.to_owned(), root.map(str::to_owned)));
                child.overlapping_start_seen = true;
            }
            return Vec::new();
        }
        if !child.seen_turns.insert(turn.to_owned()) {
            return Vec::new();
        }
        let accepted = matches!(child.take_direct_run(turn), Some(DirectRun::Accepted(_)));
        child.started_by_person = root.is_none_or(|root| root == turn)
            && (accepted
                || (child.pending_start.is_some()
                    && child
                        .pending_start_run
                        .as_deref()
                        .is_none_or(|confirmed| confirmed == turn)));
        let echoed_start = if child.pending_start_run.as_deref() == Some(turn) {
            child.pending_start_run = None;
            child.pending_start.take()
        } else {
            None
        };
        child.unloaded = false;
        child.overlapping_start_seen = !child.overlapping_starts.is_empty();
        child.turn = Some(turn.to_owned());
        child.run = Some(turn.to_owned());
        child.stopping = None;
        let mut events = vec![started(child, Some(turn.to_owned()), None, native)];
        if let Some(submission) = echoed_start {
            events.push(accepted_input(
                NativeSubAgentId::new(thread),
                submission,
                NativeTurnId::new(turn),
                true,
            ));
        }
        events
    }

    fn child_turn_completed(
        &mut self,
        thread: &str,
        turn: &Value,
        can_confirm_start: bool,
    ) -> Vec<EventKind> {
        let Some(id) = text(turn, &["id"]) else {
            return Vec::new();
        };
        let requested_stop = self
            .child(thread)
            .is_some_and(|child| child.stopping.as_deref() == Some(id));
        let (outcome, detail) = match text(turn, &["status"]) {
            Some("completed") => (SubAgentOutcome::Completed, None),
            Some("failed") => (
                SubAgentOutcome::Failed,
                text(turn, &["error", "message"]).map(|words| {
                    words
                        .chars()
                        .take(ticketd_core::CHAT_NOTICE_LIMIT)
                        .collect()
                }),
            ),
            // Interrupted: by ticketd when it asked, else by the main agent, the only
            // other thing that ends a child's turn.
            Some("interrupted") => (
                SubAgentOutcome::Stopped(if requested_stop {
                    SubAgentStopper::Person
                } else {
                    SubAgentStopper::MainAgent
                }),
                None,
            ),
            _ => return Vec::new(),
        };
        let mut events = Vec::new();
        // A terminal notification can arrive before the start reply. It still describes
        // this run, and the late reply cannot open it again.
        let root = text(turn, &["rootTurnId"]);
        if can_confirm_start
            && self.child(thread).is_some_and(|child| {
                child.pending_start.is_some()
                    && child.turn.is_none()
                    && !child.seen_turns.contains(id)
                    && child.pending_start_run.as_deref().map_or_else(
                        || root.is_none_or(|root| root == id),
                        |confirmed| confirmed == id,
                    )
                    && !child.direct_runs.iter().any(|(turn, evidence)| {
                        turn == id
                            && matches!(evidence, DirectRun::Accepted(submission)
                                if child.pending_start.as_ref() != Some(submission))
                    })
            })
        {
            events.extend(self.child_turn_started(thread, id, root));
        }
        let Some(child) = self.child_mut(thread) else {
            return events;
        };
        child.overlapping_starts.retain(|(turn, _)| turn != id);
        if child.stopping.as_deref() == Some(id) {
            child.stopped = child.stopping.take();
        }
        // A different run's end must never consume the current run's tools or approvals.
        if child.turn.as_deref().is_some_and(|current| current != id)
            || (child.turn.is_none() && child.run.is_some())
        {
            // The run is not the current one, but a process it left running is still real.
            if !matches!(outcome, SubAgentOutcome::Stopped(_)) {
                events.extend(self.promote(thread, id));
            }
            // A round already collecting may not list what it left running.
            self.request_reconcile(false);
            let Some(child) = self.child_mut(thread) else {
                return events;
            };
            if child.seen_turns.insert(id.to_owned()) {
                if let Some(DirectRun::Accepted(submission)) = child.take_direct_run(id) {
                    events.push(child.ended_direct_input(id, submission, outcome, detail));
                } else if child.has_unconfirmed_input() {
                    // An acknowledgment or echo may still identify the run of a pending
                    // direct input. Keep the first terminal evidence until then.
                    child.remember_direct_run(id, DirectRun::Ended { outcome, detail });
                }
            }
            return events;
        }
        child.turn = None;
        child.stopping = None;
        child.flush_coalesced_tools(Instant::now(), true, &mut events);
        child.tools.clear();
        let next = child.overlapping_starts.pop_front();
        // What it still runs is a background task, said before the run ends.
        if !matches!(outcome, SubAgentOutcome::Stopped(_)) {
            events.extend(self.promote(thread, id));
        }
        self.request_reconcile(false);
        // What it asked and nobody answered goes with it, and with nothing else.
        let owner = NativeSubAgentId::new(thread);
        events.extend(self.runtime.withdraw_owned(&owner));
        events.push(EventKind::SubAgentEnded {
            sub_agent: owner,
            run: Some(id.to_owned()),
            outcome,
            detail,
        });
        if let Some((turn, root)) = next {
            events.extend(self.child_turn_started(thread, &turn, root.as_deref()));
        }
        events
    }

    pub(super) fn is_other_known_child_turn(&self, thread: &str, turn: &str) -> bool {
        self.child(thread)
            .is_some_and(|child| child.is_other_known_turn(turn))
    }

    fn child_item(&mut self, thread: &str, params: &Value, completed: bool) -> Vec<EventKind> {
        let Some(item) = params.get("item") else {
            return Vec::new();
        };
        let (Some(kind), Some(id)) = (text(item, &["type"]), text(item, &["id"])) else {
            return Vec::new();
        };
        let turn = text(params, &["turnId"]);
        let mut events = self.known(thread, turn, json!({}));
        // A process is real whichever run of the child started it.
        let tracked = if kind == "commandExecution" {
            self.track_command(thread, turn, item, completed)
        } else {
            Vec::new()
        };
        if kind != "userMessage"
            && turn.is_some_and(|turn| self.is_other_known_child_turn(thread, turn))
        {
            events.extend(tracked);
            return events;
        }
        match kind {
            "userMessage" => {
                if let (Some(turn), Some(client)) = (turn, text(item, &["clientId"])) {
                    events.extend(self.child_input_echo(thread, turn, client));
                }
            }
            "agentMessage" if completed => {
                if let Some(words) = text(item, &["text"]).filter(|words| !words.is_empty()) {
                    events.push(EventKind::SubAgentMessage {
                        sub_agent: NativeSubAgentId::new(thread),
                        item: NativeItemId::new(id),
                        text: words.to_owned(),
                    });
                }
            }
            "subAgentActivity" => events.extend(self.sub_agent_activity(thread, item)),
            "collabAgentToolCall" if text(item, &["tool"]) == Some(SPAWN) => {
                events.extend(self.spawned(thread, item));
            }
            _ => {
                let Some(title) = tool_title(kind, item) else {
                    return events;
                };
                events.extend(self.child_tool(thread, turn, id, kind, title, item, completed));
            }
        }
        events.extend(tracked);
        events
    }

    #[allow(clippy::too_many_arguments)]
    fn child_tool(
        &mut self,
        thread: &str,
        turn: Option<&str>,
        id: &str,
        kind: &str,
        title: String,
        item: &Value,
        completed: bool,
    ) -> Option<EventKind> {
        let child = self.child(thread)?;
        let cut_off = turn.is_some()
            && (child.stopping.as_deref() == turn || child.stopped.as_deref() == turn);
        let status = item_status(item, completed, cut_off);
        let (output, detail) = tool_evidence(item, kind, status, completed, self.pictures.as_ref());
        let child = self.child_mut(thread)?;
        if completed {
            child.tools.remove(id);
        } else {
            let progress = ToolProgress::new(
                NativeTurnId::new(turn.unwrap_or_default()),
                title.clone(),
                (kind == "commandExecution").then(|| detail.clone()),
            )
            .with_file_proposal(kind, item);
            child.tools.insert(id.to_owned(), progress);
        }
        Some(EventKind::SubAgentToolUpdated {
            sub_agent: NativeSubAgentId::new(thread),
            item: NativeItemId::new(id),
            title,
            status,
            output,
            detail: Some(detail),
        })
    }

    pub(super) fn child_tool_progress(
        &mut self,
        thread: &str,
        item: &str,
    ) -> Option<&mut ToolProgress> {
        self.child_mut(thread)?.tools.get_mut(item)
    }

    fn child_tool_output(&mut self, thread: &str, params: &Value) -> Vec<EventKind> {
        let Some((turn, item, words)) = delta(params) else {
            return Vec::new();
        };
        let mut events = self.known(thread, text(params, &["turnId"]), json!({}));
        events.extend(self.command_output(&item.0, words));
        let Some(child) = self.child_mut(thread) else {
            return events;
        };
        if child.is_other_known_turn(&turn.0) {
            return events;
        }
        if let Some((title, output, input)) =
            progress_output(&mut child.tools, &turn, &item.0, words)
        {
            events.push(EventKind::SubAgentToolUpdated {
                sub_agent: NativeSubAgentId::new(thread),
                item,
                title,
                status: ToolStatus::Running,
                output: Some(output),
                detail: input,
            });
        }
        events
    }

    /// multi-agent v2: an item of the thread that started a sub-agent says it began (or,
    /// later, that it finished or was spoken to, which its own turns already said).
    pub(super) fn sub_agent_activity(&mut self, thread: &str, item: &Value) -> Vec<EventKind> {
        if text(item, &["kind"]) != Some("started") {
            return Vec::new();
        }
        let Some(child) = text(item, &["agentThreadId"]) else {
            return Vec::new();
        };
        let path = text(item, &["agentPath"]);
        let native = json!({
            "description": path.and_then(agent_name),
            "agentPath": path,
            "model": item.get("model").filter(|model| model.is_string()),
            "reasoningEffort": item.get("reasoningEffort").filter(|effort| effort.is_string()),
        });
        let parent = self.spawner(thread);
        self.announce(child, parent, None, native)
    }

    /// multi-agent v1: the `spawnAgent` tool call names the threads it started.
    pub(super) fn spawned(&mut self, thread: &str, item: &Value) -> Vec<EventKind> {
        if text(item, &["tool"]) != Some(SPAWN) {
            return Vec::new();
        }
        let tool = text(item, &["id"]);
        let prompt = text(item, &["prompt"]).and_then(|prompt| prompt.lines().next());
        let native = json!({
            "description": prompt.filter(|line| !line.trim().is_empty()),
            "model": item.get("model").filter(|model| model.is_string()),
            "reasoningEffort": item.get("reasoningEffort").filter(|effort| effort.is_string()),
        });
        let parent = self.spawner(thread);
        let receivers: Vec<String> = item
            .get("receiverThreadIds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
        receivers
            .iter()
            .flat_map(|receiver| self.announce(receiver, parent.clone(), tool, native.clone()))
            .collect()
    }

    /// Every child thread seen, for asking what each runs.
    pub(super) fn child_threads(&self) -> Vec<String> {
        self.children
            .iter()
            .map(|child| child.thread.clone())
            .collect()
    }

    pub(super) fn child_known(&self, thread: &str) -> bool {
        self.child(thread).is_some()
    }

    /// The turns of the child threads that run now, oldest child first, for Stop.
    pub(crate) fn live_child_turns(&self) -> Vec<(String, String)> {
        self.children
            .iter()
            .filter_map(|child| Some((child.thread.clone(), child.turn.clone()?)))
            .collect()
    }

    /// The turn of the child `thread` and of every child it started, directly or not, that
    /// runs now: the child's own first, for stopping one sub-agent and what it started.
    pub(crate) fn live_child_turns_under(&self, thread: &str) -> Vec<(String, String)> {
        let mut family = vec![thread.to_owned()];
        let mut next = 0;
        while let Some(parent) = family.get(next).cloned() {
            next += 1;
            for child in &self.children {
                if child.parent.as_deref() == Some(parent.as_str())
                    && !family.contains(&child.thread)
                {
                    family.push(child.thread.clone());
                }
            }
        }
        family
            .into_iter()
            .filter_map(|member| {
                let turn = self.child(&member)?.turn.clone()?;
                Some((member, turn))
            })
            .collect()
    }

    /// ticketd is about to clean a child's terminals after interrupting `turn`: cleaning
    /// reaches the whole thread, so it is refused once the child began another turn, running
    /// or already over.
    pub(crate) fn child_cleanup_asked(&self, thread: &str, turn: &str) -> Result<(), Refusal> {
        if self.child(thread).is_some_and(|child| {
            child.overlapping_start_seen
                || child.run.as_deref().is_some_and(|latest| latest != turn)
        }) {
            return Err(Refusal::TurnMismatch { active: None });
        }
        Ok(())
    }

    /// ticketd is about to ask Codex to interrupt a child's turn. Refused when that turn
    /// is over.
    pub(crate) fn child_interrupt_asked(
        &mut self,
        thread: &str,
        turn: &str,
    ) -> Result<(), Refusal> {
        match self.child_mut(thread) {
            Some(child) if child.turn.as_deref() == Some(turn) => {
                child.stopping = Some(turn.to_owned());
                Ok(())
            }
            _ => Err(Refusal::TurnMismatch { active: None }),
        }
    }
}
