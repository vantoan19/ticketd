//! ACP v1 session and Prompt lifecycle. A Prompt's reply ends its Turn.
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use agent_client_protocol_schema::{ProtocolVersion, v1 as acp};
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Value, json};
use ticketd_core::ChatAttachmentContent;
use ticketd_core::harnesses::ANTIGRAVITY;
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, sleep_until};
use tracing::Instrument;

use crate::attachment_input::AttachmentFiles;
use crate::connection::WriteFailure;
use crate::json_rpc::{self, CallOutcome, Connection, Incoming, Peer, Reply, Response};
use crate::runtime::RuntimeState;
use crate::stdio::Io;
use crate::{
    ADAPTER_CLOSE_TIMEOUT, ApprovalOption, ApprovalOptionKind, CHECK_TIMEOUT, CloseOutcome,
    ContextUsage, DeliveryEvidence, DispatchOutcome, EventKind, FileChange, HarnessCommand,
    HarnessRuntime, InteractionAnswer, InteractionKind, InteractionRequest, InteractionResponse,
    InterruptOutcome, InterruptRequest, NativeItemId, NativeRequestId, NativeSessionId,
    NativeSubAgentId, NativeTurnId, NoticeKind, OpenRequest, OpenedRuntime, Plan, PlanStep,
    PlanStepStatus, Problem, ProblemKind, ProviderDetail, Refusal, RespondOutcome, RuntimeEvent,
    RuntimeGeneration, SessionStart, SettingChange, SettingKey, SettingOutcome, SubAgentOutcome,
    SubAgentStart, SubAgentStopper, Submission, SubmissionId, TurnOutcome,
};

use super::background::{Advance, Executes};
use super::brain::{
    BrainChildOutcome, BrainDelta, BrainObserver, PollMode, TRIGGER_TOOLS, default_brain_root,
};
use super::{QUESTION_TOOL, capabilities, problem, settings, steps};

const MIN_THOUGHT_CHECKPOINT_BYTES: usize = 256;
// Include answered IDs so reusing an ID in the same Prompt can't reopen an approval.
const MAX_PERMISSION_REQUESTS_PER_PROMPT: usize = 32;
const BRAIN_POLL_INTERVAL: Duration = Duration::from_millis(1000);
const BRAIN_RETRY_INTERVAL: Duration = Duration::from_millis(50);
const BRAIN_FLUSH_CHUNK: usize = 256;
const MAX_PENDING_BRAIN_EVENTS: usize = 8192;
/// Conservative upper bound on `EventKind` values emitted per `BrainDelta` so live polling
/// enforces [`MAX_PENDING_BRAIN_EVENTS`] before appending deltas.
const MAX_EVENTS_PER_BRAIN_DELTA: usize = 3;
/// Upper bound on synchronous 2 MiB foreground drain passes before `TurnEnded`.
const MAX_TURN_END_DRAIN_PASSES: usize = 32;
const MAX_BRAIN_SEND_MESSAGES: usize = 256;
const MAX_SESSION_CHILDREN: usize = 256;

enum Call {
    Initialize,
    Open(SessionStart),
    Configure(SettingKey, String),
    /// A Prompt of a Turn, numbered in the order it was written: 0 starts the Turn.
    Prompt(NativeTurnId, u64),
}

/// The tool the main agent calls to start a sub-agent. It completes at launch and names
/// no child.
pub(super) const LAUNCH_TOOL: &str = "invoke_subagent";

/// The child conversation a tool call belongs to: its ID is `<childId>:<call id>` when a
/// sub-agent made the call, and a bare call ID when the main agent did.
pub(super) fn child_of(tool: &acp::ToolCallId) -> Option<&str> {
    tool.0
        .split_once(':')
        .filter(|(child, call)| !child.is_empty() && !call.is_empty())
        .map(|(child, _)| child)
}

/// A launch call that no child has been tied to yet.
struct Launch {
    item: acp::ToolCallId,
    /// The child that made the call; `None` for the main agent.
    owner: Option<String>,
    role: Option<String>,
    type_name: Option<String>,
    brief: Option<String>,
    claimed: bool,
}

struct AcpToolEntry {
    norm_name: String,
    fp: String,
    consumed: bool,
}

struct DeferredBrainTool {
    item_id: String,
    name: String,
    args: Value,
    observed_poll_seq: u64,
}

/// A sub-agent or swarm sub-agent tracked across the session (or within one Prompt).
#[derive(Default)]
struct TrackedChild {
    active_run: Option<String>,
    acp_run_seq: u32,
    opened_by_acp: bool,
    acp_had_brief: bool,
    is_swarm: bool,
    reported_model: bool,
    files: BTreeMap<String, FileChange>,
    acp_tools: HashMap<acp::ToolCallId, AcpToolEntry>,
    brain_tools: HashMap<u64, steps::Tool>,
    deferred_brain_tools: HashMap<u64, DeferredBrainTool>,
    suppressed_result_steps: HashSet<u64>,
}

impl TrackedChild {
    fn reset_run_tracking(&mut self) {
        self.acp_tools.clear();
        self.brain_tools.clear();
        self.deferred_brain_tools.clear();
        self.suppressed_result_steps.clear();
        self.reported_model = false;
    }

    fn upsert_acp_tool(&mut self, id: &acp::ToolCallId, norm_name: String, fp: String) {
        let entry = self.acp_tools.entry(id.clone()).or_insert(AcpToolEntry {
            norm_name: norm_name.clone(),
            fp: fp.clone(),
            consumed: false,
        });
        entry.norm_name = norm_name;
        if !fp.is_empty() {
            entry.fp = fp;
        }
    }

    fn record_acp_tool(
        &mut self,
        id: &acp::ToolCallId,
        raw_name: Option<&str>,
        raw_input: Option<&Value>,
        tool: Option<&steps::Tool>,
    ) {
        if let Some(name) = raw_name {
            let (norm_name, fp) =
                steps::Tool::dedup_fingerprint(name, raw_input.unwrap_or(&Value::Null));
            self.upsert_acp_tool(id, norm_name, fp);
            return;
        }
        if let Some(tool) = tool
            && let Some((norm_name, fp)) = tool.acp_fingerprint()
        {
            self.upsert_acp_tool(id, norm_name, fp);
        }
    }

    fn claim_acp_dedup(&mut self, name: &str, args: &Value) -> bool {
        let (norm_name, fp) = steps::Tool::dedup_fingerprint(name, args);
        let exact = self
            .acp_tools
            .iter()
            .find(|(_, entry)| !entry.consumed && entry.norm_name == norm_name && entry.fp == fp)
            .map(|(id, _)| id.clone());
        let fallback = exact.or_else(|| {
            self.acp_tools
                .iter()
                .find(|(_, entry)| {
                    !entry.consumed
                        && entry.norm_name == norm_name
                        && (entry.fp.is_empty() || fp.is_empty())
                })
                .map(|(id, _)| id.clone())
        });
        let Some(matched_id) = fallback else {
            return false;
        };
        if let Some(entry) = self.acp_tools.get_mut(&matched_id) {
            entry.consumed = true;
        }
        true
    }
}

struct Prompt {
    turn: NativeTurnId,
    submission: SubmissionId,
    /// The model the Chat's session ran with when the Prompt was sent.
    model: Option<String>,
    launches: Vec<Launch>,
    message: String,
    message_number: usize,
    separate_next_message: bool,
    quota_diagnostic: Option<String>,
    thought: String,
    checkpointed_thought_bytes: usize,
    tools: HashMap<acp::ToolCallId, steps::Tool>,
    files: BTreeMap<String, FileChange>,
    denied: HashSet<acp::ToolCallId>,
    cancelled_approvals: HashSet<acp::ToolCallId>,
    /// Root `manage_subagents` calls awaiting ACP completion before confirming stop directives.
    pending_manage_subagents: HashMap<acp::ToolCallId, Option<Value>>,
    /// Prompts written for this Turn (the start is number 0) and not yet answered. A steer is
    /// a Prompt written while the earlier ones run; the Turn ends with the last of them.
    in_flight: usize,
    next_seq: u64,
    /// Steers written and not yet answered, by Prompt number.
    steers: HashMap<u64, SubmissionId>,
    /// The first outcome other than completion an earlier Prompt reported.
    earlier_outcome: Option<TurnOutcome>,
    /// Which steer segment items belong to: 0 until the first steer.
    segment: usize,
    /// A steer's pre-steer chunks can still arrive until the next usage update.
    pre_steer_text_open: bool,
    /// Requests the runtime already held when this segment began.
    requests_at_segment_start: usize,
}

impl Prompt {
    fn new(turn: NativeTurnId, submission: SubmissionId, model: Option<String>) -> Self {
        Self {
            turn,
            submission,
            model,
            launches: Vec::new(),
            message: String::new(),
            message_number: 0,
            separate_next_message: false,
            quota_diagnostic: None,
            thought: String::new(),
            checkpointed_thought_bytes: 0,
            tools: HashMap::new(),
            files: BTreeMap::new(),
            denied: HashSet::new(),
            cancelled_approvals: HashSet::new(),
            pending_manage_subagents: HashMap::new(),
            in_flight: 1,
            next_seq: 1,
            steers: HashMap::new(),
            earlier_outcome: None,
            segment: 0,
            pre_steer_text_open: false,
            requests_at_segment_start: 0,
        }
    }
    /// An item ID of the current segment. The first segment keeps the Turn's plain IDs.
    fn scoped(&self, tail: &str) -> String {
        match self.segment {
            0 => format!("{}:{tail}", self.turn.0),
            segment => format!("{}:seg{segment}:{tail}", self.turn.0),
        }
    }
    /// Closes the open message and thought, so what the harness says after a steer starts
    /// new items.
    fn close_open_items(&mut self, events: &mut Vec<EventKind>) {
        self.flush_message(events);
        if !self.thought.is_empty() {
            events.push(self.take_thought(false));
        }
        self.checkpointed_thought_bytes = 0;
    }
    /// Starts the segment a steer's work belongs to.
    fn begin_steer(
        &mut self,
        submission: SubmissionId,
        requests_held: usize,
        events: &mut Vec<EventKind>,
    ) -> u64 {
        self.close_open_items(events);
        self.segment += 1;
        self.message_number = 0;
        self.pre_steer_text_open = true;
        self.requests_at_segment_start = requests_held;
        let seq = self.next_seq;
        self.next_seq += 1;
        self.in_flight += 1;
        self.steers.insert(seq, submission);
        seq
    }
    fn message_item(&self) -> NativeItemId {
        NativeItemId::new(self.scoped(&format!("message:{}", self.message_number)))
    }
    fn append_message(&mut self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        let separator = if self.separate_next_message && !self.message.is_empty() {
            self.separate_next_message = false;
            let trailing = if self.message.ends_with("\n\n") {
                2
            } else if self.message.ends_with('\n') {
                1
            } else {
                0
            };
            let leading = if text.starts_with("\n\n") {
                2
            } else if text.starts_with('\n') {
                1
            } else {
                0
            };
            match trailing + leading {
                0 => "\n\n",
                1 => "\n",
                _ => "",
            }
        } else {
            self.separate_next_message = false;
            ""
        };
        let mut delta = String::with_capacity(separator.len() + text.len());
        delta.push_str(separator);
        delta.push_str(text);
        self.message.push_str(&delta);
        delta
    }
    fn flush_message(&mut self, events: &mut Vec<EventKind>) {
        self.separate_next_message = false;
        if !self.message.is_empty() {
            events.push(EventKind::MessageCompleted {
                item: self.message_item(),
                turn: self.turn.clone(),
                text: std::mem::take(&mut self.message),
            });
            self.message_number += 1;
        }
    }
    fn add_thought(&mut self, text: &str, events: &mut Vec<EventKind>) {
        self.thought.push_str(text);
        // Checkpoints replace the whole report. Doubling their size keeps the
        // bytes copied across an uninterrupted stream proportional to its length.
        let next = self
            .checkpointed_thought_bytes
            .saturating_mul(2)
            .max(MIN_THOUGHT_CHECKPOINT_BYTES);
        if self.checkpointed_thought_bytes == 0 || self.thought.len() >= next {
            self.flush_thought(events);
        }
    }
    fn flush_thought(&mut self, events: &mut Vec<EventKind>) {
        if self.thought.len() > self.checkpointed_thought_bytes {
            self.checkpointed_thought_bytes = self.thought.len();
            events.push(self.thinking(true, self.thought.clone()));
        }
    }
    fn take_thought(&mut self, running: bool) -> EventKind {
        let text = std::mem::take(&mut self.thought);
        self.thinking(running, text)
    }
    fn thinking(&self, running: bool, text: String) -> EventKind {
        EventKind::ReasoningUpdated {
            turn: self.turn.clone(),
            item: NativeItemId::new(self.scoped("thought")),
            running,
            started_at: None,
            ended_at: None,
            text: Some(text),
            heading: None,
        }
    }
    fn tool_update(
        &mut self,
        update: acp::ToolCallUpdate,
        raw_output: Option<&Value>,
        allow_coalesce: bool,
        pictures: Option<&crate::step_pictures::SessionPictures>,
        children: &mut BTreeMap<String, TrackedChild>,
        events: &mut Vec<EventKind>,
    ) -> bool {
        let id = update.tool_call_id;
        let existed = self.tools.contains_key(&id);
        let tool = self
            .tools
            .entry(id.clone())
            .or_insert_with(|| steps::Tool::new(id.clone()));
        let update_files =
            update.fields.content.is_some() || tool.status() != acp::ToolCallStatus::Completed;
        if !self.denied.contains(&id) && !self.cancelled_approvals.contains(&id) {
            tool.record_pictures(&update.fields, pictures);
        }
        let only_output_changed = tool.merge(update.fields, raw_output);
        if allow_coalesce
            && existed
            && only_output_changed
            && !self.denied.contains(&id)
            && !self.cancelled_approvals.contains(&id)
            && tool.should_coalesce_live_output(std::time::Instant::now())
        {
            tool.mark_coalesced();
            return false;
        }
        self.report_tool(&id, update_files, children, events)
    }
    fn flush_coalesced_tools(
        &mut self,
        children: &mut BTreeMap<String, TrackedChild>,
        events: &mut Vec<EventKind>,
    ) {
        let pending: Vec<acp::ToolCallId> = self
            .tools
            .iter()
            .filter(|(_, tool)| tool.has_coalesced_output())
            .map(|(id, _)| id.clone())
            .collect();
        for id in pending {
            self.report_tool(&id, false, children, events);
        }
    }
    fn cancel_approval(&mut self, id: &acp::ToolCallId) {
        // An output-only update can repeat a failure the harness already reported.
        if self.tools.get(id).is_none_or(|tool| {
            matches!(
                tool.status(),
                acp::ToolCallStatus::Pending | acp::ToolCallStatus::InProgress
            )
        }) {
            self.cancelled_approvals.insert(id.clone());
        }
    }
    /// A launch call was seen: the one call that can say what a child was asked, once a
    /// child's own calls show it exists.
    fn note_launch(&mut self, call: &acp::ToolCall) {
        if call.name.as_deref() != Some(LAUNCH_TOOL)
            || self
                .launches
                .iter()
                .any(|launch| launch.item == call.tool_call_id)
        {
            return;
        }
        let said = |key: &str| {
            call.raw_input
                .as_ref()
                .and_then(|input| input[key].as_str())
                .map(str::trim)
                .filter(|said| !said.is_empty())
                .map(str::to_owned)
        };
        self.launches.push(Launch {
            item: call.tool_call_id.clone(),
            owner: child_of(&call.tool_call_id).map(str::to_owned),
            role: said("Role"),
            type_name: said("TypeName"),
            brief: said("Prompt"),
            claimed: false,
        });
    }

    fn claim_single_launch(&mut self) -> Option<&mut Launch> {
        let mut open = self.launches.iter_mut().filter(|launch| !launch.claimed);
        match (open.next(), open.next()) {
            (Some(only), None) => {
                only.claimed = true;
                Some(only)
            }
            _ => None,
        }
    }

    fn claim_launch_for_brain(
        &mut self,
        parent: Option<&str>,
        role: Option<&str>,
        type_name: Option<&str>,
        prompt: Option<&str>,
    ) -> Option<&mut Launch> {
        let mut eligible_count = 0usize;
        let mut best: Option<(usize, i32)> = None;
        for (idx, launch) in self.launches.iter().enumerate() {
            if launch.claimed || launch.owner.as_deref() != parent {
                continue;
            }
            let mismatch =
                |a: Option<&str>, b: Option<&str>| matches!((a, b), (Some(l), Some(r)) if l != r);
            if mismatch(launch.role.as_deref(), role)
                || mismatch(launch.type_name.as_deref(), type_name)
                || mismatch(launch.brief.as_deref(), prompt)
            {
                continue;
            }
            eligible_count += 1;
            let mut score = 0;
            if matches!((launch.brief.as_deref(), prompt), (Some(l), Some(r)) if l == r) {
                score += 8;
            }
            if matches!((launch.role.as_deref(), role), (Some(l), Some(r)) if l == r) {
                score += 4;
            }
            if matches!((launch.type_name.as_deref(), type_name), (Some(l), Some(r)) if l == r) {
                score += 2;
            }
            if best.is_none_or(|(_, best_score)| score > best_score) {
                best = Some((idx, score));
            }
        }
        let (idx, best_score) = best?;
        if best_score == 0 && eligible_count != 1 {
            return None;
        }
        let launch = self.launches.get_mut(idx)?;
        launch.claimed = true;
        Some(launch)
    }

    /// A child made its first call in this Prompt over ACP: ensure a run is open for it.
    fn announce_acp(
        &mut self,
        child: &str,
        children: &mut BTreeMap<String, TrackedChild>,
        events: &mut Vec<EventKind>,
    ) {
        let entry = children.entry(child.to_owned()).or_default();
        if entry.active_run.is_some() {
            return;
        }
        entry.reset_run_tracking();
        entry.files.clear();
        entry.is_swarm = false;
        entry.opened_by_acp = true;
        entry.acp_run_seq = entry.acp_run_seq.saturating_add(1);
        let run_id = if entry.acp_run_seq == 1 {
            self.turn.0.clone()
        } else {
            format!("{}:acp:{}", self.turn.0, entry.acp_run_seq)
        };
        entry.active_run = Some(run_id.clone());

        let mut native = json!({"model": self.model});
        let (mut parent, mut tool) = (None, None);
        if let Some(launch) = self.claim_single_launch() {
            native["description"] = json!(launch.role);
            native["prompt"] = json!(launch.brief);
            entry.acp_had_brief = launch.brief.is_some();
            parent = launch.owner.as_deref().map(NativeSubAgentId::new);
            tool = Some(NativeItemId::new(launch.item.0.as_ref()));
        } else {
            entry.acp_had_brief = false;
        }
        events.push(EventKind::SubAgentStarted(SubAgentStart {
            sub_agent: NativeSubAgentId::new(child),
            // Each Prompt is one run unless brain/ opened or resumed a run explicitly.
            run: Some(run_id),
            parent,
            tool,
            started_by_person: false,
            background: false,
            native,
        }));
    }

    fn report_tool(
        &mut self,
        id: &acp::ToolCallId,
        update_files: bool,
        children: &mut BTreeMap<String, TrackedChild>,
        events: &mut Vec<EventKind>,
    ) -> bool {
        let child = child_of(id).map(str::to_owned);
        if let Some(child) = &child {
            self.announce_acp(child, children, events);
        }
        let Some(tool) = self.tools.get_mut(id) else {
            return false;
        };
        tool.note_emitted(std::time::Instant::now());
        let declined = self.denied.contains(id);
        let (event, command_unavailable) = tool.observed(
            self.turn.clone(),
            declined,
            self.cancelled_approvals.contains(id),
        );
        events.push(match &child {
            Some(child) => owned_by(event, child),
            None => event,
        });
        let files = match &child {
            Some(child) => children.get_mut(child).map(|known| &mut known.files),
            None => Some(&mut self.files),
        };
        let mut files_changed = false;
        if let Some(files) = files
            && update_files
            && !declined
            && !self.cancelled_approvals.contains(id)
            && tool.status() == acp::ToolCallStatus::Completed
        {
            for file in tool.changes() {
                if files.get(&file.path) != Some(&file) {
                    files.insert(file.path.clone(), file);
                    files_changed = true;
                }
            }
        }
        if files_changed {
            match child {
                Some(child) => {
                    if let Some(known) = children.get(&child) {
                        let changed = known.files.values().cloned().collect();
                        let run = known
                            .active_run
                            .clone()
                            .or_else(|| Some(self.turn.0.clone()));
                        events.push(EventKind::SubAgentFilesChanged {
                            sub_agent: NativeSubAgentId::new(child),
                            run,
                            files: changed,
                        });
                    }
                }
                None => events.push(EventKind::FilesChanged {
                    turn: self.turn.clone(),
                    files: self.files.values().cloned().collect(),
                }),
            }
        }
        command_unavailable
    }
}

/// A tool event of the main agent, said of a sub-agent's Step instead.
fn owned_by(event: EventKind, child: &str) -> EventKind {
    match event {
        EventKind::ToolUpdated {
            item,
            title,
            status,
            output,
            detail,
            ..
        } => EventKind::SubAgentToolUpdated {
            sub_agent: NativeSubAgentId::new(child),
            item,
            title,
            status,
            output,
            detail,
        },
        other => other,
    }
}

struct Permission {
    rpc_id: Arc<Value>,
    tool: acp::ToolCallId,
    options: Vec<(acp::PermissionOptionId, acp::PermissionOptionKind)>,
}

#[derive(Default, PartialEq, Eq)]
enum PermissionPolicy {
    #[default]
    Own,
    Native,
    Full,
}

struct BrainInbox {
    active: bool,
    /// Activation trigger tool names, coalesced so repeated tool updates never crowd out kills.
    trigger_tools: HashSet<String>,
    /// `send_message` raw inputs queued for reactivation.
    send_message_inputs: VecDeque<Value>,
    /// Confirmed `manage_subagents` stop payloads; kept isolated from high-volume child traffic.
    confirmed_kills: VecDeque<Value>,
    /// Coalesced `<childId>` identifiers observed over ACP.
    child_seen: HashSet<String>,
    staged: VecDeque<BrainDelta>,
}

impl BrainInbox {
    fn has_pending_commands(&self) -> bool {
        !self.trigger_tools.is_empty()
            || !self.send_message_inputs.is_empty()
            || !self.confirmed_kills.is_empty()
            || !self.child_seen.is_empty()
    }
}

struct BrainSync {
    /// Memory-only lock shared with the ACP read path; never held across filesystem I/O.
    ///
    /// Lock ordering: always acquire `observer` before `inbox` when both locks are needed.
    /// ACP-side methods only lock `inbox` and never acquire `observer`.
    inbox: Mutex<BrainInbox>,
    /// Held only by the blocking poller or the synchronous turn-end drain.
    observer: Mutex<BrainObserver>,
}

impl BrainSync {
    fn new(observer: BrainObserver) -> Self {
        let active = observer.is_active();
        Self {
            inbox: Mutex::new(BrainInbox {
                active,
                trigger_tools: HashSet::new(),
                send_message_inputs: VecDeque::new(),
                confirmed_kills: VecDeque::new(),
                child_seen: HashSet::new(),
                staged: VecDeque::new(),
            }),
            observer: Mutex::new(observer),
        }
    }

    fn enqueue_trigger(&self, tool_name: &str, raw_input: Option<&Value>) {
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.active = true;
            inbox.trigger_tools.insert(tool_name.to_owned());
            if tool_name == "send_message"
                && let Some(input) = raw_input
                && inbox.send_message_inputs.len() < MAX_BRAIN_SEND_MESSAGES
            {
                inbox.send_message_inputs.push_back(input.clone());
            }
        }
    }

    fn enqueue_kill_confirmed(&self, raw_input: Value) {
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.active = true;
            inbox.confirmed_kills.push_back(raw_input);
        }
    }

    fn enqueue_child_seen(&self, child_id: &str) {
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.active = true;
            if inbox.child_seen.len() < MAX_SESSION_CHILDREN {
                inbox.child_seen.insert(child_id.to_owned());
            }
        }
    }

    fn has_work(&self) -> bool {
        self.inbox.lock().is_ok_and(|inbox| {
            inbox.active || inbox.has_pending_commands() || !inbox.staged.is_empty()
        })
    }

    fn apply_inbox_to_observer(&self, observer: &mut BrainObserver) -> usize {
        let (trigger_tools, send_messages, confirmed_kills, child_seen, staged_len) = {
            let Ok(mut inbox) = self.inbox.lock() else {
                return 0;
            };
            (
                std::mem::take(&mut inbox.trigger_tools),
                std::mem::take(&mut inbox.send_message_inputs),
                std::mem::take(&mut inbox.confirmed_kills),
                std::mem::take(&mut inbox.child_seen),
                inbox.staged.len(),
            )
        };
        for tool_name in trigger_tools {
            observer.note_acp_trigger(&tool_name, None);
        }
        for raw_input in send_messages {
            observer.note_acp_trigger("send_message", Some(&raw_input));
        }
        for raw_input in confirmed_kills {
            observer.note_acp_kill_confirmed(&raw_input);
        }
        for child_id in child_seen {
            observer.note_acp_child_seen(&child_id);
        }
        staged_len
    }

    /// Runs one bounded live poll while holding `observer` across both cursor advancement and
    /// staging into `inbox.staged` so a concurrent turn-end drain can never overtake polled deltas.
    fn poll_blocking(&self, mode: PollMode, max_total_deltas: usize) -> bool {
        let Ok(mut observer) = self.observer.lock() else {
            return false;
        };
        let staged_len = self.apply_inbox_to_observer(&mut observer);
        let delta_budget = max_total_deltas.saturating_sub(staged_len);
        let polled = if observer.is_active() && delta_budget > 0 {
            observer.poll_with_delta_limit(mode, delta_budget)
        } else {
            Vec::new()
        };
        let active = observer.is_active();
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.active = active || inbox.has_pending_commands();
            inbox.staged.extend(polled);
            !inbox.staged.is_empty()
        } else {
            false
        }
    }

    fn take_staged_bounded(&self, max_deltas: usize) -> Vec<BrainDelta> {
        self.inbox
            .lock()
            .map(|mut inbox| {
                let count = inbox.staged.len().min(max_deltas);
                inbox.staged.drain(..count).collect()
            })
            .unwrap_or_default()
    }

    /// Synchronously drains all staged deltas plus any pending foreground backlog while holding
    /// `observer` so every foreground child event strictly precedes `TurnEnded`.
    fn drain_turn_end(&self, mode: PollMode) -> Vec<BrainDelta> {
        let Ok(mut observer) = self.observer.lock() else {
            return Vec::new();
        };
        let mut drained = Vec::new();
        for _ in 0..MAX_TURN_END_DRAIN_PASSES {
            let _ = self.apply_inbox_to_observer(&mut observer);
            if !observer.is_active() {
                break;
            }
            drained.extend(observer.poll_with_delta_limit(mode, usize::MAX));
            if !observer.has_pending_foreground_work() {
                break;
            }
        }
        let active = observer.is_active();
        if let Ok(mut inbox) = self.inbox.lock() {
            let mut all: Vec<BrainDelta> = inbox.staged.drain(..).collect();
            all.extend(drained);
            inbox.active = active || inbox.has_pending_commands();
            all
        } else {
            drained
        }
    }
}

#[derive(Default)]
struct Session {
    runtime: RuntimeState<Permission>,
    id: Option<acp::SessionId>,
    native_subagents: bool,
    brain_root: Option<PathBuf>,
    brain: Option<Arc<BrainSync>>,
    brain_wake: Arc<Notify>,
    brain_poll_seq: u64,
    /// Ordered, lossless buffer for brain events awaiting channel capacity; always drained
    /// before ACP updates and `TurnEnded` so no child event can be dropped or reordered.
    pending_brain_events: VecDeque<EventKind>,
    children: BTreeMap<String, TrackedChild>,
    image_input: bool,
    prompt: Option<Prompt>,
    /// Where a steer's flush of the open items goes the moment it is written.
    steer_events: Option<mpsc::Sender<RuntimeEvent>>,
    attachment_files: Vec<AttachmentFiles>,
    configs: Vec<acp::SessionConfigOption>,
    permission_policy: PermissionPolicy,
    /// The Agent's scratchpad, where ticketd answers approvals itself.
    scratchpad: Option<PathBuf>,
    settings_confirmed: bool,
    /// `ask_question` calls already suppressed, kept across Prompts so Turn 2's completion
    /// update is ignored even when it omits `name`.
    question_tools: HashSet<acp::ToolCallId>,
    /// `execute` calls that may be, or are, background tasks. Unlike a Prompt's tools they
    /// outlive it: a backgrounded command goes on reporting after the Prompt replies.
    executes: Executes,
    pictures: Option<crate::step_pictures::SessionPictures>,
}

impl Session {
    fn opened(&mut self, start: SessionStart, value: &Value) -> Vec<EventKind> {
        let response = match start {
            SessionStart::New => serde_json::from_value::<acp::NewSessionResponse>(value.clone())
                .ok()
                .map(|reply| (reply.session_id, reply.config_options)),
            SessionStart::Resume(session) => {
                serde_json::from_value::<acp::ResumeSessionResponse>(value.clone())
                    .ok()
                    .map(|reply| (acp::SessionId::new(session.0), reply.config_options))
            }
            SessionStart::Branch { .. } => None,
        };
        let Some((session, configs)) = response.filter(|(session, _)| !session.0.is_empty()) else {
            return Vec::new();
        };
        let native_session = NativeSessionId::new(session.0.as_ref());
        self.id = Some(session);
        self.configs = configs.unwrap_or_default();
        vec![EventKind::SessionIdentified { native_session }]
    }

    fn note_brain_trigger(&self, tool_name: Option<&str>, raw_input: Option<&Value>) {
        if self.native_subagents {
            return;
        }
        let Some(name) = tool_name else {
            return;
        };
        if !TRIGGER_TOOLS.contains(&name) {
            return;
        }
        let Some(brain) = &self.brain else {
            return;
        };
        brain.enqueue_trigger(name, raw_input);
        self.brain_wake.notify_one();
    }

    fn note_brain_kill_confirmed(&self, raw_input: &Value) {
        if self.native_subagents {
            return;
        }
        let Some(brain) = &self.brain else {
            return;
        };
        brain.enqueue_kill_confirmed(raw_input.clone());
        self.brain_wake.notify_one();
    }

    fn note_brain_child(&self, child_id: &str) {
        if self.native_subagents {
            return;
        }
        let Some(brain) = &self.brain else {
            return;
        };
        brain.enqueue_child_seen(child_id);
        self.brain_wake.notify_one();
    }

    fn drain_pending_brain_events(&mut self) -> Vec<EventKind> {
        self.pending_brain_events.drain(..).collect()
    }

    /// Sends queued brain events in bounded chunks without blocking or dropping any event.
    ///
    /// Returns `Ok(true)` when empty, `Ok(false)` when channel capacity ran out with remaining
    /// events preserved in order, or `Err(())` when the event receiver closed.
    fn flush_pending_brain_events(
        &mut self,
        events: &mpsc::Sender<RuntimeEvent>,
        generation: RuntimeGeneration,
    ) -> Result<bool, ()> {
        while !self.pending_brain_events.is_empty() {
            let want = self.pending_brain_events.len().min(BRAIN_FLUSH_CHUNK);
            match events.try_reserve_many(want) {
                Ok(permits) => {
                    for permit in permits {
                        if let Some(kind) = self.pending_brain_events.pop_front() {
                            permit.send(RuntimeEvent { generation, kind });
                        }
                    }
                }
                Err(mpsc::error::TrySendError::Full(())) => {
                    if want > 1 {
                        // Drain whatever individual slots are currently free before backing off.
                        while !self.pending_brain_events.is_empty() {
                            match events.try_reserve() {
                                Ok(permit) => {
                                    if let Some(kind) = self.pending_brain_events.pop_front() {
                                        permit.send(RuntimeEvent { generation, kind });
                                    }
                                }
                                Err(mpsc::error::TrySendError::Full(())) => return Ok(false),
                                Err(mpsc::error::TrySendError::Closed(())) => return Err(()),
                            }
                        }
                        return Ok(true);
                    }
                    return Ok(false);
                }
                Err(mpsc::error::TrySendError::Closed(())) => return Err(()),
            }
        }
        Ok(true)
    }

    fn advance_poll_seq(&mut self) -> u64 {
        self.brain_poll_seq = self.brain_poll_seq.saturating_add(1);
        self.brain_poll_seq
    }

    fn has_deferred_brain_tools(&self) -> bool {
        self.children
            .values()
            .any(|child| !child.deferred_brain_tools.is_empty())
    }

    fn flush_deferred_brain_tools_on_tick(&mut self) -> Vec<EventKind> {
        let poll_seq = self.advance_poll_seq();
        let mut events = Vec::new();
        for (child_id, entry) in &mut self.children {
            flush_child_deferred_brain_tools(&mut events, child_id, entry, poll_seq, false);
        }
        events
    }

    fn apply_brain_deltas(&mut self, deltas: Vec<BrainDelta>) -> Vec<EventKind> {
        let poll_seq = self.advance_poll_seq();
        let mut events = Vec::new();
        apply_brain_deltas_into(
            &mut events,
            &self.id,
            &self.permission_policy,
            poll_seq,
            &mut self.prompt,
            &mut self.children,
            deltas,
        );
        events
    }

    fn current_permission(&self) -> Option<&str> {
        match self.permission_policy {
            PermissionPolicy::Own => Some(settings::OWN),
            PermissionPolicy::Full => Some(settings::FULL),
            PermissionPolicy::Native => settings::select(&self.configs, SettingKey::Permission)
                .map(|(_, select)| select.current_value.0.as_ref())
                .filter(|value| !matches!(*value, settings::OWN | settings::FULL)),
        }
    }

    fn settings_report(&self) -> EventKind {
        EventKind::SettingsState(settings::reported(&self.configs, self.current_permission()))
    }

    fn settings_update(&self) -> Vec<EventKind> {
        self.settings_confirmed
            .then(|| self.settings_report())
            .into_iter()
            .collect()
    }

    fn configured(&mut self, setting: SettingKey, wanted: String, value: &Value) -> Vec<EventKind> {
        let Ok(reply) =
            serde_json::from_value::<acp::SetSessionConfigOptionResponse>(value.clone())
        else {
            return Vec::new();
        };
        self.configs = reply.config_options;
        if setting == SettingKey::Permission && confirmed(&self.configs, setting, &wanted) {
            self.permission_policy = PermissionPolicy::Native;
        }
        self.settings_update()
    }

    fn updated(&mut self, value: Value) -> Vec<EventKind> {
        let Ok(notice) = serde_json::from_value::<acp::SessionNotification>(value) else {
            return Vec::new();
        };
        if self.id.as_ref() != Some(&notice.session_id) {
            return Vec::new();
        }
        let update = notice.update;
        match update {
            acp::SessionUpdate::AvailableCommandsUpdate(update) => {
                return vec![EventKind::CommandsListed(
                    update
                        .available_commands
                        .into_iter()
                        .map(|command| HarnessCommand {
                            name: command.name,
                            description: Some(command.description),
                        })
                        .collect(),
                )];
            }
            acp::SessionUpdate::ConfigOptionUpdate(update) => {
                self.configs = update.config_options;
                return self.settings_update();
            }
            acp::SessionUpdate::CurrentModeUpdate(update) => {
                return if settings::update_mode(&mut self.configs, update.current_mode_id) {
                    self.settings_update()
                } else {
                    Vec::new()
                };
            }
            acp::SessionUpdate::UsageUpdate(usage) if usage.size > 0 => {
                let mut events = Vec::new();
                // A usage update ends a model step: pre-steer text still arriving after the
                // steer was written closes here, before the steer's own chunks begin.
                if let Some(prompt) = self.prompt.as_mut()
                    && std::mem::take(&mut prompt.pre_steer_text_open)
                {
                    events = self.pending_brain_events.drain(..).collect();
                    prompt.close_open_items(&mut events);
                }
                events.push(EventKind::ContextUsage(ContextUsage {
                    used: usage.used,
                    window: usage.size,
                    categories: Vec::new(),
                    compacts_at: None,
                }));
                return events;
            }
            _ => {}
        }
        if self.prompt.is_none() {
            let mut events = Vec::new();
            if let acp::SessionUpdate::ToolCallUpdate(update) = update {
                // A pending `ask_question` can finish between prompts; retire its tracked ID so
                // a later ordinary tool call reusing that ID is never swallowed.
                if child_of(&update.tool_call_id).is_none()
                    && matches!(
                        update.fields.status,
                        Some(acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed)
                    )
                {
                    self.question_tools.remove(&update.tool_call_id);
                }
                // A backgrounded command reports between prompts. This says nothing of a
                // turn, so it opens none: the events are the task's alone.
                self.executes.observe(
                    &update.tool_call_id,
                    update.fields.status,
                    None,
                    update.fields.raw_output.as_ref(),
                    update
                        .fields
                        .content
                        .as_deref()
                        .and_then(steps::content_text),
                    &mut events,
                );
            }
            return events;
        }
        let mut events = self.drain_pending_brain_events();
        match update {
            acp::SessionUpdate::AgentMessageChunk(_)
            | acp::SessionUpdate::UserMessageChunk(_)
            | acp::SessionUpdate::AgentThoughtChunk(_)
            | acp::SessionUpdate::ToolCall(_)
            | acp::SessionUpdate::ToolCallUpdate(_)
            | acp::SessionUpdate::Plan(_) => {
                if let Some(prompt) = &self.prompt {
                    events.extend(
                        self.runtime
                            .processing(prompt.submission.clone(), prompt.turn.clone()),
                    );
                }
            }
            _ => return events,
        }
        match update {
            acp::SessionUpdate::AgentMessageChunk(ref chunk)
                if let acp::ContentBlock::Text(text) = &chunk.content =>
            {
                if let Some(prompt) = &mut self.prompt {
                    prompt.flush_thought(&mut events);
                    self.executes
                        .advance(Advance::Main, &prompt.tools, &mut events);
                    prompt.quota_diagnostic =
                        is_quota_diagnostic(&text.text).then(|| text.text.clone());
                    let delta = prompt.append_message(&text.text);
                    events.push(EventKind::TextDelta {
                        turn: prompt.turn.clone(),
                        item: prompt.message_item(),
                        text: delta,
                    });
                }
            }
            acp::SessionUpdate::AgentThoughtChunk(ref chunk)
                if let acp::ContentBlock::Text(text) = &chunk.content =>
            {
                // All thoughts in a Prompt share one reasoning item; mid-turn thoughts must not
                // split the visible response into a folded progress note.
                if let Some(prompt) = &mut self.prompt {
                    prompt.add_thought(&text.text, &mut events);
                    self.executes
                        .advance(Advance::Main, &prompt.tools, &mut events);
                }
            }
            acp::SessionUpdate::ToolCall(mut tool) => {
                if child_of(&tool.tool_call_id).is_none()
                    && tool.name.as_deref() == Some(QUESTION_TOOL)
                {
                    // agy renders `ask_question` into the following `agent_message_chunk`; keep it
                    // attached to any preceding explanation with a clean paragraph break.
                    if self.question_tools.insert(tool.tool_call_id)
                        && let Some(prompt) = &mut self.prompt
                        && !prompt.message.is_empty()
                    {
                        prompt.separate_next_message = true;
                    }
                } else {
                    let id = tool.tool_call_id.clone();
                    let raw_name = tool.name.clone();
                    let raw_input = tool.raw_input.clone();
                    let status = tool.status;
                    let owner_child = child_of(&id).map(str::to_owned);
                    if owner_child.is_none() {
                        self.question_tools.remove(&id);
                        if let Some(prompt) = &mut self.prompt {
                            prompt.flush_message(&mut events);
                            prompt.flush_thought(&mut events);
                        }
                        self.note_brain_trigger(raw_name.as_deref(), raw_input.as_ref());
                        if raw_name.as_deref() == Some("manage_subagents") {
                            if status == acp::ToolCallStatus::Completed {
                                if let Some(input) = raw_input.as_ref() {
                                    self.note_brain_kill_confirmed(input);
                                }
                            } else if status != acp::ToolCallStatus::Failed
                                && let Some(prompt) = &mut self.prompt
                            {
                                prompt
                                    .pending_manage_subagents
                                    .insert(id.clone(), raw_input.clone());
                            }
                        }
                    } else if let Some(caller) = &owner_child {
                        self.note_brain_child(caller);
                    }
                    if let Some(prompt) = &mut self.prompt {
                        if let Some(caller) = &owner_child {
                            prompt.announce_acp(caller, &mut self.children, &mut events);
                        }
                        prompt.note_launch(&tool);
                        // A new call by the same caller leaves its earlier commands behind.
                        self.executes.advance(
                            Advance::Call {
                                caller: child_of(&id),
                                call: &id,
                            },
                            &prompt.tools,
                            &mut events,
                        );
                        let is_execute = tool.kind == acp::ToolKind::Execute;
                        let raw = tool.raw_output.take();
                        prompt.tools.insert(
                            id.clone(),
                            steps::Tool::from_call_with_raw_output(
                                tool,
                                raw.as_ref(),
                                self.pictures.as_ref(),
                            ),
                        );
                        if let Some(caller) = &owner_child
                            && let Some(entry) = self.children.get_mut(caller)
                        {
                            entry.record_acp_tool(
                                &id,
                                raw_name.as_deref(),
                                raw_input.as_ref(),
                                prompt.tools.get(&id),
                            );
                        }
                        prompt.report_tool(&id, true, &mut self.children, &mut events);
                        self.executes.observe(
                            &id,
                            None,
                            prompt.tools.get(&id),
                            is_execute.then_some(raw.as_ref()).flatten(),
                            None,
                            &mut events,
                        );
                    }
                }
            }
            acp::SessionUpdate::ToolCallUpdate(mut update) => {
                let is_question = child_of(&update.tool_call_id).is_none()
                    && self
                        .prompt
                        .as_ref()
                        .is_some_and(|prompt| !prompt.tools.contains_key(&update.tool_call_id))
                    && (update.fields.name.as_deref() == Some(QUESTION_TOOL)
                        || (update.fields.name.is_none()
                            && self.question_tools.contains(&update.tool_call_id)));
                if is_question {
                    if matches!(
                        update.fields.status,
                        Some(acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed)
                    ) {
                        self.question_tools.remove(&update.tool_call_id);
                    } else if self.question_tools.insert(update.tool_call_id)
                        && let Some(prompt) = &mut self.prompt
                        && !prompt.message.is_empty()
                    {
                        prompt.separate_next_message = true;
                    }
                } else {
                    let id = update.tool_call_id.clone();
                    let raw_name = update.fields.name.clone();
                    let raw_input = update.fields.raw_input.clone();
                    let status = update.fields.status;
                    let owner_child = child_of(&id).map(str::to_owned);
                    let mut confirmed_kill_input: Option<Value> = None;
                    if owner_child.is_none() {
                        self.question_tools.remove(&id);
                        if let Some(prompt) = &mut self.prompt {
                            prompt.flush_thought(&mut events);
                            if raw_name.as_deref() == Some("manage_subagents") {
                                let slot = prompt
                                    .pending_manage_subagents
                                    .entry(id.clone())
                                    .or_insert(None);
                                if raw_input.is_some() {
                                    *slot = raw_input.clone();
                                }
                            } else if raw_input.is_some()
                                && let Some(slot) = prompt.pending_manage_subagents.get_mut(&id)
                            {
                                *slot = raw_input.clone();
                            }
                            if status == Some(acp::ToolCallStatus::Completed) {
                                if let Some(stored) = prompt.pending_manage_subagents.remove(&id)
                                    && !prompt.denied.contains(&id)
                                {
                                    confirmed_kill_input = raw_input.clone().or(stored);
                                }
                            } else if status == Some(acp::ToolCallStatus::Failed) {
                                prompt.pending_manage_subagents.remove(&id);
                            }
                        }
                        self.note_brain_trigger(raw_name.as_deref(), raw_input.as_ref());
                        if let Some(input) = confirmed_kill_input.as_ref() {
                            self.note_brain_kill_confirmed(input);
                        }
                    } else if let Some(caller) = &owner_child {
                        self.note_brain_child(caller);
                    }
                    if let Some(prompt) = &mut self.prompt {
                        let is_execute = self.executes.tracks(&id)
                            || update.fields.kind == Some(acp::ToolKind::Execute)
                            || prompt.tools.get(&id).is_some_and(steps::Tool::is_execute);
                        let raw = update.fields.raw_output.take();
                        let content = is_execute
                            .then(|| {
                                update
                                    .fields
                                    .content
                                    .as_deref()
                                    .and_then(steps::content_text)
                            })
                            .flatten();
                        prompt.tool_update(
                            update,
                            raw.as_ref(),
                            true,
                            self.pictures.as_ref(),
                            &mut self.children,
                            &mut events,
                        );
                        self.executes.observe(
                            &id,
                            status,
                            prompt.tools.get(&id),
                            is_execute.then_some(raw.as_ref()).flatten(),
                            content,
                            &mut events,
                        );
                        if let Some(caller) = &owner_child
                            && let Some(entry) = self.children.get_mut(caller)
                        {
                            entry.record_acp_tool(
                                &id,
                                raw_name.as_deref(),
                                raw_input.as_ref(),
                                prompt.tools.get(&id),
                            );
                        }
                    }
                }
            }
            acp::SessionUpdate::Plan(plan) => {
                if let Some(prompt) = &mut self.prompt {
                    prompt.flush_thought(&mut events);
                    self.executes
                        .advance(Advance::Main, &prompt.tools, &mut events);
                    events.push(EventKind::PlanUpdated {
                        turn: prompt.turn.clone(),
                        plan: Plan {
                            explanation: None,
                            steps: plan
                                .entries
                                .into_iter()
                                .map(|entry| PlanStep {
                                    text: entry.content,
                                    active_label: None,
                                    status: match entry.status {
                                        acp::PlanEntryStatus::Completed => {
                                            PlanStepStatus::Completed
                                        }
                                        acp::PlanEntryStatus::InProgress => {
                                            PlanStepStatus::InProgress
                                        }
                                        _ => PlanStepStatus::Pending,
                                    },
                                })
                                .collect(),
                        },
                    });
                }
            }
            _ => {}
        }
        events
    }

    fn permission(&mut self, id: Value, raw: Value) -> (Vec<EventKind>, Option<Response>) {
        let Ok(mut request) = serde_json::from_value::<acp::RequestPermissionRequest>(raw.clone())
        else {
            return refused(id, -32602, "Invalid Antigravity permission request");
        };
        let Some(prompt) = self
            .prompt
            .as_mut()
            .filter(|_| self.id.as_ref() == Some(&request.session_id))
        else {
            return (
                Vec::new(),
                Some(Response::Immediate(cancelled_permission(&id))),
            );
        };
        // The peer can reuse a wire ID in a later Prompt. Its earlier approval
        // stays stale, including while an approval with the same wire ID is open.
        let native = NativeRequestId::new(prompt.scoped(&id.to_string()));
        if self.runtime.has_request(&native) {
            return (Vec::new(), None);
        }
        if self.runtime.interrupted(&prompt.turn) {
            prompt.cancel_approval(&request.tool_call.tool_call_id);
            return (
                Vec::new(),
                Some(Response::Immediate(cancelled_permission(&id))),
            );
        }
        if self
            .runtime
            .request_count()
            .saturating_sub(prompt.requests_at_segment_start)
            >= MAX_PERMISSION_REQUESTS_PER_PROMPT
        {
            return refused(
                id,
                -32000,
                "ticketd has reached the Antigravity approval limit for this turn",
            );
        }
        let tool = request.tool_call.tool_call_id.clone();
        let raw_name = request.tool_call.fields.name.clone();
        let raw_input = request.tool_call.fields.raw_input.clone();
        let mut seen = HashSet::new();
        let options: Vec<_> = request
            .options
            .into_iter()
            .filter(|option| {
                !option.option_id.0.is_empty() && seen.insert(option.option_id.clone())
            })
            .collect();
        if options.is_empty() {
            return refused(id, -32602, "Antigravity offered no permission choices");
        }
        let shown = options
            .iter()
            .map(|option| ApprovalOption {
                id: option.option_id.0.to_string(),
                label: option.name.clone(),
                kind: match option.kind {
                    acp::PermissionOptionKind::AllowOnce => Some(ApprovalOptionKind::AllowOnce),
                    acp::PermissionOptionKind::AllowAlways => Some(ApprovalOptionKind::AllowAlways),
                    acp::PermissionOptionKind::RejectOnce => Some(ApprovalOptionKind::RejectOnce),
                    acp::PermissionOptionKind::RejectAlways => {
                        Some(ApprovalOptionKind::RejectAlways)
                    }
                    _ => None,
                },
                warning: option
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.get("agy.security.warning"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
            .collect();
        // The person is not asked about the Agent's own temporary files.
        if let Some(folder) = &self.scratchpad
            && let Some(allow) = options
                .iter()
                .find(|option| option.kind == acp::PermissionOptionKind::AllowOnce)
            && super::steps::stays_in(folder, &request.tool_call)
        {
            let answer =
                acp::RequestPermissionResponse::new(acp::RequestPermissionOutcome::Selected(
                    acp::SelectedPermissionOutcome::new(allow.option_id.clone()),
                ));
            if let Ok(result) = serde_json::to_value(answer) {
                let mut events: Vec<_> = self.pending_brain_events.drain(..).collect();
                events.extend(
                    self.runtime
                        .processing(prompt.submission.clone(), prompt.turn.clone()),
                );
                prompt.tool_update(
                    request.tool_call,
                    None,
                    false,
                    None,
                    &mut self.children,
                    &mut events,
                );
                return (
                    events,
                    Some(Response::Immediate(json!({"id": id, "result": result}))),
                );
            }
        }
        let mut reason = [
            raw["reason"].as_str(),
            raw["warning"].as_str(),
            raw["toolCall"]["rawInput"]["toolSummary"].as_str(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
        self.runtime.register_request(
            native.clone(),
            Some(&prompt.turn),
            Permission {
                rpc_id: Arc::new(id),
                options: options
                    .into_iter()
                    .map(|option| (option.option_id, option.kind))
                    .collect(),
                tool: tool.clone(),
            },
        );
        let mut events: Vec<_> = self.pending_brain_events.drain(..).collect();
        events.extend(
            self.runtime
                .processing(prompt.submission.clone(), prompt.turn.clone()),
        );
        let owner_child = child_of(&tool).map(str::to_owned);
        if owner_child.is_none() {
            self.question_tools.remove(&tool);
            prompt.flush_message(&mut events);
            prompt.flush_thought(&mut events);
        }
        let proposed_edits = (request.tool_call.fields.kind == Some(acp::ToolKind::Edit)
            || prompt.tools.get(&tool).is_some_and(steps::Tool::is_edit)
            || request
                .tool_call
                .fields
                .content
                .as_ref()
                .is_some_and(|content| {
                    content
                        .iter()
                        .any(|part| matches!(part, acp::ToolCallContent::Diff(_)))
                }))
        .then(|| {
            steps::proposed_edits(
                request
                    .tool_call
                    .fields
                    .content
                    .as_deref()
                    .unwrap_or_default(),
            )
        });
        request.tool_call.fields.status = Some(acp::ToolCallStatus::Pending);
        if prompt.tool_update(
            request.tool_call,
            None,
            false,
            None,
            &mut self.children,
            &mut events,
        ) {
            if !reason.is_empty() {
                reason.insert(0, '\n');
            }
            reason.insert_str(0, "The command is too large for ticketd to show in full.");
        }
        let request_description = prompt.tools.get(&tool).map_or_else(
            || "Tool permission".to_owned(),
            |item| item.title().to_owned(),
        );
        let request_turn = prompt.turn.clone();
        if let Some(caller) = &owner_child {
            if let Some(entry) = self.children.get_mut(caller) {
                entry.record_acp_tool(
                    &tool,
                    raw_name.as_deref(),
                    raw_input.as_ref(),
                    self.prompt.as_ref().and_then(|p| p.tools.get(&tool)),
                );
            }
            self.note_brain_child(caller);
        }
        events.push(EventKind::InteractionRequested(InteractionRequest {
            request: native,
            // Registered under the Prompt's turn: Antigravity holds the Prompt open until its
            // children finish, so a child's approval cannot outlive it, and the Prompt's end
            // withdraws it. It is the child's all the same.
            turn: Some(request_turn),
            owner: owner_child.map(NativeSubAgentId::new),
            item: Some(NativeItemId::new(tool.0.as_ref())),
            kind: InteractionKind::NativeApproval {
                description: request_description,
                reason: (!reason.is_empty()).then_some(reason),
                options: shown,
                proposed_edits,
            },
            detail: None,
        }));
        (events, None)
    }

    fn finished(&mut self, turn: NativeTurnId, seq: u64, reply: &Reply) -> Vec<EventKind> {
        let matches_turn = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.turn == turn);
        if !matches_turn {
            return Vec::new();
        }
        let (submission, thought_nonempty, quota_diagnostic, settled_last) = {
            let Some(prompt) = self.prompt.as_mut() else {
                return Vec::new();
            };
            let submission = if seq == 0 {
                prompt.submission.clone()
            } else {
                match prompt.steers.remove(&seq) {
                    Some(steer) => steer,
                    None => return Vec::new(),
                }
            };
            prompt.in_flight = prompt.in_flight.saturating_sub(1);
            let quota_diagnostic = prompt.quota_diagnostic.clone().or_else(|| {
                // Match the complete main answer across chunks. After a steer, ACP
                // updates cannot be associated with a particular Prompt's reply.
                (prompt.segment == 0
                    && prompt.message_number == 0
                    && is_individual_quota_warning(&prompt.message))
                .then(|| prompt.message.clone())
            });
            (
                submission,
                !prompt.thought.is_empty(),
                quota_diagnostic,
                prompt.in_flight == 0,
            )
        };
        let refused = reply
            .as_ref()
            .err()
            .is_some_and(|error| refused_before_processing(error, seq != 0));
        // A steer is classified before it is tied to the Turn, or the Turn would list it
        // as processed: only an answer shows it ran. A refusal is rejected without being
        // tied, and any other error on a steer can come after Antigravity took it, with
        // nothing else showing it did, so that steer stays unconfirmed.
        let processing = if seq != 0 && reply.is_err() {
            None
        } else {
            self.runtime.processing(submission.clone(), turn.clone())
        };
        let mut rejection = None;
        if refused && (seq != 0 || processing.is_some()) {
            let evidence = EventKind::SubmissionEvidence {
                submission,
                evidence: DeliveryEvidence::Rejected {
                    reason: reply
                        .as_ref()
                        .err()
                        .map(|e| e.message.clone())
                        .unwrap_or_default(),
                },
            };
            if seq != 0 && !settled_last {
                // The steer never ran; the Turn goes on with the Prompts still in flight.
                let mut events = self.drain_pending_brain_events();
                events.push(evidence);
                return events;
            }
            if seq == 0 {
                self.prompt = None;
                let outcome = prompt_outcome(reply);
                self.runtime.end_turn(turn, outcome, |_| Default::default());
                return vec![evidence];
            }
            // The last steer was refused after the Prompt answered: the Turn ends the way
            // it would have, with the Prompt's outcome.
            rejection = Some(evidence);
        }
        if !settled_last {
            // An earlier Prompt answers when a steer overtakes it. The Turn is still running.
            // That says nothing about the steers after it: each is shown as processing by
            // its own answer.
            let outcome = prompt_outcome(reply);
            let mut events = self.drain_pending_brain_events();
            events.extend(processing);
            if let Some(prompt) = self.prompt.as_mut()
                && outcome != TurnOutcome::Completed
                && prompt.earlier_outcome.is_none()
            {
                prompt.earlier_outcome = Some(outcome);
            }
            return events;
        }
        let mut events = self.drain_pending_brain_events();
        events.extend(rejection);
        events.extend(processing);
        if let Some(prompt) = &mut self.prompt {
            prompt.flush_coalesced_tools(&mut self.children, &mut events);
            prompt.flush_message(&mut events);
            if thought_nonempty {
                events.push(prompt.take_thought(false));
            }
        }
        let earlier = self
            .prompt
            .as_mut()
            .and_then(|prompt| prompt.earlier_outcome.take());
        // A refused last steer says nothing about the Prompt's own outcome.
        let reply_outcome = if refused && seq != 0 {
            TurnOutcome::Completed
        } else {
            prompt_outcome(reply)
        };
        let outcome = match (reply_outcome, quota_diagnostic, earlier) {
            (TurnOutcome::Completed, Some(diagnostic), _) => {
                TurnOutcome::Failed(problem(ProblemKind::QuotaExhausted, diagnostic))
            }
            (TurnOutcome::Completed, None, Some(earlier)) => earlier,
            (outcome, _, _) => outcome,
        };
        // Synchronous bounded drain before TurnEnded / SubAgentEnded so every child event
        // (including any previously queued brain_poller suffix) strictly precedes TurnEnded
        // in the supervisor stream.
        if !self.native_subagents
            && let Some(brain) = self.brain.clone()
        {
            let poll_mode = if outcome == TurnOutcome::Completed {
                PollMode::TurnCompleted
            } else {
                PollMode::TurnAborted
            };
            let deltas = brain.drain_turn_end(poll_mode);
            if !deltas.is_empty() || self.has_deferred_brain_tools() {
                let poll_seq = self.advance_poll_seq();
                apply_brain_deltas_into(
                    &mut events,
                    &self.id,
                    &self.permission_policy,
                    poll_seq,
                    &mut self.prompt,
                    &mut self.children,
                    deltas,
                );
            }
        }
        let finished_prompt = self.prompt.take();

        // Antigravity holds the Prompt open until foreground sub-agents finish; only a
        // completed Prompt says any remaining pure-ACP / non-swarm foreground children
        // completed cleanly. Failed/interrupted Prompts leave them to end with the turn.
        for (child_id, child) in &mut self.children {
            if child.is_swarm {
                continue;
            }
            if outcome == TurnOutcome::Completed {
                flush_child_deferred_brain_tools(&mut events, child_id, child, u64::MAX, true);
            }
            if let Some(run_id) = child.active_run.take() {
                child.reset_run_tracking();
                child.opened_by_acp = false;
                child.acp_had_brief = false;
                child.files.clear();
                if outcome == TurnOutcome::Completed {
                    events.push(EventKind::SubAgentEnded {
                        sub_agent: NativeSubAgentId::new(child_id),
                        run: Some(run_id),
                        outcome: SubAgentOutcome::Completed,
                        detail: None,
                    });
                }
            }
        }
        if self.children.len() > MAX_SESSION_CHILDREN {
            self.children
                .retain(|_, child| child.active_run.is_some() || child.is_swarm);
        }
        // A command still running when a Prompt completed was left running: a task.
        if let Some(prompt) = finished_prompt.as_ref() {
            self.executes.settle(
                outcome == TurnOutcome::Completed,
                &prompt.tools,
                &mut events,
            );
        }
        events.extend(self.runtime.end_turn(turn, outcome, |_| Default::default()));
        events
    }
}

fn build_sub_agent_native(
    entry: &mut TrackedChild,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    model: Option<String>,
) -> serde_json::Map<String, Value> {
    let mut native = serde_json::Map::new();
    if let Some(value) = role {
        native.insert("description".to_owned(), json!(value));
    }
    if let Some(value) = subagent_type {
        native.insert("subagent_type".to_owned(), json!(value));
    }
    if let Some(value) = prompt {
        native.insert("prompt".to_owned(), json!(value));
    }
    if let Some(model_name) = model {
        entry.reported_model = true;
        native.insert("model".to_owned(), json!(model_name));
    }
    native
}

fn emit_brain_tool_result(
    events: &mut Vec<EventKind>,
    child_id: &str,
    entry: &mut TrackedChild,
    mut tool: steps::Tool,
    output: &str,
    failed: bool,
) {
    tool.complete_from_brain(output, failed);
    let (event, _) = tool.observed(NativeTurnId::new("brain"), false, false);
    events.push(owned_by(event, child_id));
    if !failed {
        let mut changed = false;
        for file in tool.changes() {
            if entry.files.get(&file.path) != Some(&file) {
                entry.files.insert(file.path.clone(), file);
                changed = true;
            }
        }
        if changed {
            events.push(EventKind::SubAgentFilesChanged {
                sub_agent: NativeSubAgentId::new(child_id),
                run: entry.active_run.clone(),
                files: entry.files.values().cloned().collect(),
            });
        }
    }
}

fn flush_child_deferred_brain_tools(
    events: &mut Vec<EventKind>,
    child_id: &str,
    entry: &mut TrackedChild,
    poll_seq: u64,
    force: bool,
) {
    let ready_steps: Vec<u64> = entry
        .deferred_brain_tools
        .iter()
        .filter(|(_, tool)| force || poll_seq > tool.observed_poll_seq)
        .map(|(&step, _)| step)
        .collect();
    if ready_steps.is_empty() {
        return;
    }
    let mut ordered_steps = ready_steps;
    ordered_steps.sort_unstable();
    for step in ordered_steps {
        let Some(deferred) = entry.deferred_brain_tools.remove(&step) else {
            continue;
        };
        if entry.claim_acp_dedup(&deferred.name, &deferred.args) {
            entry.suppressed_result_steps.insert(step);
            continue;
        }
        let tool = steps::Tool::from_brain_call(deferred.item_id, &deferred.name, &deferred.args);
        let (event, _) = tool.observed(NativeTurnId::new("brain"), false, false);
        events.push(owned_by(event, child_id));
        entry.brain_tools.insert(step, tool);
    }
}

fn record_brain_launch(prompt: &mut Prompt, child_id: &str, item_id: &str, args: &Value) {
    let call_id = acp::ToolCallId::new(item_id.to_owned());
    if prompt.launches.iter().any(|launch| launch.item == call_id) {
        return;
    }
    let said = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    prompt.launches.push(Launch {
        item: call_id,
        owner: Some(child_id.to_owned()),
        role: said("Role"),
        type_name: said("TypeName"),
        brief: said("Prompt"),
        claimed: false,
    });
}

fn apply_brain_deltas_into(
    events: &mut Vec<EventKind>,
    session_id: &Option<acp::SessionId>,
    permission_policy: &PermissionPolicy,
    poll_seq: u64,
    prompt_ref: &mut Option<Prompt>,
    children: &mut BTreeMap<String, TrackedChild>,
    deltas: Vec<BrainDelta>,
) {
    let prompt_model = prompt_ref.as_ref().and_then(|p| p.model.clone());
    for delta in deltas {
        match delta {
            BrainDelta::Started {
                child_id,
                parent_id,
                run,
                role,
                subagent_type,
                prompt,
                model,
                is_swarm,
            } => {
                let claimed_launch = prompt_ref.as_mut().and_then(|p| {
                    p.claim_launch_for_brain(
                        parent_id.as_deref(),
                        role.as_deref(),
                        subagent_type.as_deref(),
                        prompt.as_deref(),
                    )
                    .map(|launch| {
                        (
                            launch.item.clone(),
                            launch.role.clone(),
                            launch.type_name.clone(),
                            launch.brief.clone(),
                        )
                    })
                });

                let (tool_id, launch_role, launch_type, launch_brief) = match claimed_launch {
                    Some((item, r, t, b)) => (Some(NativeItemId::new(item.0.as_ref())), r, t, b),
                    None => (None, None, None, None),
                };

                let entry = children.entry(child_id.clone()).or_default();
                let resolved_prompt = prompt.or(launch_brief);
                let reusing_acp_run = entry.opened_by_acp && entry.active_run.is_some();
                let run_id = if reusing_acp_run {
                    entry.active_run.clone().unwrap_or_default()
                } else {
                    let allocated = if let Some(p) = prompt_ref.as_ref() {
                        format!("{}:brain:{run}", p.turn.0)
                    } else if let Some(session) = session_id {
                        format!("swarm:{}:{}:{run}", session.0, child_id)
                    } else {
                        format!("brain:{child_id}:{run}")
                    };
                    entry.reset_run_tracking();
                    entry.files.clear();
                    entry.active_run = Some(allocated.clone());
                    allocated
                };
                entry.opened_by_acp = false;
                entry.is_swarm = is_swarm;

                let native = build_sub_agent_native(
                    entry,
                    role.or(launch_role),
                    subagent_type.or(launch_type),
                    resolved_prompt.clone(),
                    model,
                );
                let need_prompt_update =
                    reusing_acp_run && !entry.acp_had_brief && resolved_prompt.is_some();
                if resolved_prompt.is_some() {
                    entry.acp_had_brief = true;
                }

                events.push(EventKind::SubAgentStarted(SubAgentStart {
                    sub_agent: NativeSubAgentId::new(&child_id),
                    run: Some(run_id.clone()),
                    parent: parent_id.as_deref().map(NativeSubAgentId::new),
                    tool: tool_id,
                    started_by_person: false,
                    background: is_swarm,
                    native: Value::Object(native),
                }));
                if need_prompt_update && let Some(brief_text) = resolved_prompt {
                    events.push(EventKind::SubAgentUpdated {
                        sub_agent: NativeSubAgentId::new(child_id),
                        run: Some(run_id),
                        background: None,
                        native: Some(json!({ "prompt": brief_text })),
                    });
                }
            }
            BrainDelta::MetadataUpdated {
                child_id,
                role,
                subagent_type,
                prompt,
                model,
                is_swarm,
                ..
            } => {
                let Some(entry) = children.get_mut(&child_id) else {
                    continue;
                };
                let promoted_background = is_swarm && !entry.is_swarm;
                if promoted_background {
                    entry.is_swarm = true;
                }
                if prompt.is_some() {
                    entry.acp_had_brief = true;
                }
                let native = build_sub_agent_native(entry, role, subagent_type, prompt, model);
                if !native.is_empty() || promoted_background {
                    events.push(EventKind::SubAgentUpdated {
                        sub_agent: NativeSubAgentId::new(child_id),
                        run: entry.active_run.clone(),
                        background: promoted_background.then_some(true),
                        native: (!native.is_empty()).then_some(Value::Object(native)),
                    });
                }
            }
            BrainDelta::Reasoning {
                child_id,
                run,
                step_index,
                text,
                running,
            } => {
                let run_id = children
                    .get(&child_id)
                    .and_then(|entry| entry.active_run.clone());
                events.push(EventKind::SubAgentReasoningUpdated {
                    sub_agent: NativeSubAgentId::new(&child_id),
                    run: run_id,
                    item: NativeItemId::new(format!("brain:{child_id}:r:{run}:t:{step_index}")),
                    running,
                    started_at: None,
                    ended_at: None,
                    text: Some(text),
                });
            }
            BrainDelta::Message {
                child_id,
                run,
                step_index,
                text,
            } => {
                events.push(EventKind::SubAgentMessage {
                    sub_agent: NativeSubAgentId::new(&child_id),
                    item: NativeItemId::new(format!("brain:{child_id}:r:{run}:m:{step_index}")),
                    text,
                });
            }
            BrainDelta::ToolCall {
                child_id,
                run,
                step_index,
                tool_index,
                expected_result_step,
                name,
                args,
            } => {
                let entry = children.entry(child_id.clone()).or_default();
                if entry.claim_acp_dedup(&name, &args) {
                    entry.suppressed_result_steps.insert(expected_result_step);
                    continue;
                }
                let item_id = format!("brain:{child_id}:r:{run}:s:{step_index}:t:{tool_index}");
                if name == LAUNCH_TOOL
                    && let Some(prompt) = prompt_ref.as_mut()
                {
                    record_brain_launch(prompt, &child_id, &item_id, &args);
                }
                if *permission_policy != PermissionPolicy::Full
                    && steps::is_permission_gated_brain_tool(&name)
                {
                    entry.deferred_brain_tools.insert(
                        expected_result_step,
                        DeferredBrainTool {
                            item_id,
                            name,
                            args,
                            observed_poll_seq: poll_seq,
                        },
                    );
                    continue;
                }
                let tool = steps::Tool::from_brain_call(item_id, &name, &args);
                let (event, _) = tool.observed(NativeTurnId::new("brain"), false, false);
                events.push(owned_by(event, &child_id));
                entry.brain_tools.insert(expected_result_step, tool);
            }
            BrainDelta::ToolResult {
                child_id,
                step_index,
                output,
                failed,
                ..
            } => {
                let Some(entry) = children.get_mut(&child_id) else {
                    continue;
                };
                if entry.suppressed_result_steps.remove(&step_index) {
                    continue;
                }
                if let Some(deferred) = entry.deferred_brain_tools.remove(&step_index) {
                    if entry.claim_acp_dedup(&deferred.name, &deferred.args) {
                        continue;
                    }
                    let tool = steps::Tool::from_brain_call(
                        deferred.item_id,
                        &deferred.name,
                        &deferred.args,
                    );
                    emit_brain_tool_result(events, &child_id, entry, tool, &output, failed);
                    continue;
                }
                if let Some(tool) = entry.brain_tools.remove(&step_index) {
                    emit_brain_tool_result(events, &child_id, entry, tool, &output, failed);
                }
            }
            BrainDelta::Ended {
                child_id,
                outcome,
                detail,
                ..
            } => {
                let Some(entry) = children.get_mut(&child_id) else {
                    continue;
                };
                flush_child_deferred_brain_tools(events, &child_id, entry, poll_seq, true);
                if !entry.reported_model
                    && let Some(fallback_model) = &prompt_model
                {
                    events.push(EventKind::SubAgentUpdated {
                        sub_agent: NativeSubAgentId::new(&child_id),
                        run: entry.active_run.clone(),
                        background: None,
                        native: Some(json!({ "model": fallback_model })),
                    });
                }
                let run_id = entry.active_run.take();
                entry.reset_run_tracking();
                entry.opened_by_acp = false;
                entry.acp_had_brief = false;
                entry.files.clear();
                let outcome = match outcome {
                    BrainChildOutcome::Completed => SubAgentOutcome::Completed,
                    BrainChildOutcome::Failed => SubAgentOutcome::Failed,
                    BrainChildOutcome::StoppedByMainAgent => {
                        SubAgentOutcome::Stopped(SubAgentStopper::MainAgent)
                    }
                };
                let detail = (outcome == SubAgentOutcome::Failed)
                    .then_some(detail)
                    .flatten()
                    .map(|words| {
                        words
                            .trim()
                            .chars()
                            .take(ticketd_core::CHAT_NOTICE_LIMIT)
                            .collect::<String>()
                    })
                    .filter(|words| !words.is_empty());
                events.push(EventKind::SubAgentEnded {
                    sub_agent: NativeSubAgentId::new(child_id),
                    run: run_id,
                    outcome,
                    detail,
                });
            }
        }
    }
    for (child_id, entry) in children.iter_mut() {
        flush_child_deferred_brain_tools(events, child_id, entry, poll_seq, false);
    }
}

fn cancelled_permission(id: &Value) -> Value {
    json!({"id": id, "result": {"outcome": {"outcome": "cancelled"}}})
}

fn refused(id: Value, code: i64, message: &str) -> (Vec<EventKind>, Option<Response>) {
    (
        Vec::new(),
        Some(Response::Immediate(
            json!({"id": id, "error": {"code": code, "message": message}}),
        )),
    )
}

fn is_quota_diagnostic(text: &str) -> bool {
    // agy 1.5.15 sends this entire diagnostic as its final text chunk and replies
    // with end_turn. Match its executor framing as well as the HTTP and RPC codes.
    text.strip_prefix("\n⚠ agent executor error: generating and executing: Error 429, Message: ")
        .and_then(|text| text.strip_suffix("]\n"))
        .and_then(|text| text.rsplit_once(", Status: RESOURCE_EXHAUSTED, Details: ["))
        .is_some_and(|(message, _)| !message.is_empty())
}

fn is_individual_quota_warning(text: &str) -> bool {
    let Some((hours, rest)) = text
        .strip_prefix(
            "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in ",
        )
        .and_then(|text| text.strip_suffix("s.\n"))
        .and_then(|duration| duration.split_once('h'))
    else {
        return false;
    };
    let Some((minutes, seconds)) = rest.split_once('m') else {
        return false;
    };
    [hours, minutes, seconds]
        .into_iter()
        .all(|component| component.bytes().all(|byte| byte.is_ascii_digit()))
        && hours.parse::<u64>().is_ok()
        && matches!(minutes.parse::<u8>(), Ok(0..=59))
        && matches!(seconds.parse::<u8>(), Ok(0..=59))
}

/// Whether a JSON-RPC error shows the request never ran. The reserved request-validation
/// codes (parse, invalid request, method not found, invalid params) are raised before the
/// method does anything. A steer takes no others: an internal or server error can come after
/// Antigravity started work, and ACP does not say which. A first Prompt also takes
/// `-32601` and `-32602` only, so that authentication and quota errors stay Turn problems.
fn refused_before_processing(error: &json_rpc::RpcError, steer: bool) -> bool {
    match error.code {
        -32601 | -32602 => true,
        -32700 | -32600 => steer,
        _ => false,
    }
}

fn prompt_outcome(reply: &Reply) -> TurnOutcome {
    let response = match reply {
        Ok(value) => serde_json::from_value::<acp::PromptResponse>(value.clone()),
        Err(error) => return TurnOutcome::Failed(rpc_problem(error, ProblemKind::Other)),
    };
    let message = match response.map(|reply| reply.stop_reason) {
        Ok(acp::StopReason::EndTurn) => return TurnOutcome::Completed,
        Ok(acp::StopReason::Cancelled) => return TurnOutcome::Interrupted,
        Ok(acp::StopReason::MaxTokens) => "Antigravity reached its token limit",
        Ok(acp::StopReason::MaxTurnRequests) => {
            "Antigravity reached its request limit for this turn"
        }
        Ok(acp::StopReason::Refusal) => "Antigravity refused to continue this turn",
        Ok(_) | Err(_) => "Antigravity returned an unrecognized turn outcome",
    };
    TurnOutcome::Failed(problem(ProblemKind::Other, message))
}

fn is_authentication_required(error: &json_rpc::RpcError) -> bool {
    error.code == -32000
        && error
            .message
            .to_ascii_lowercase()
            .contains("authentication required")
}

fn rpc_problem(error: &json_rpc::RpcError, fallback: ProblemKind) -> Problem {
    let lower = error.message.to_ascii_lowercase();
    let authentication_required = "authentication required";
    if is_authentication_required(error) {
        let message = if lower.trim().trim_end_matches('.') == authentication_required {
            ANTIGRAVITY.sign_in_guidance
        } else {
            &error.message
        };
        return problem(ProblemKind::LoginRequired, message);
    }
    let kind = if ["quota", "rate limit", "resource_exhausted"]
        .iter()
        .any(|word| lower.contains(word))
    {
        ProblemKind::QuotaExhausted
    } else {
        fallback
    };
    problem(kind, &error.message)
}

impl Peer for Session {
    type Call = Call;

    fn replied(&mut self, call: Call, reply: &Reply, _: bool) -> Vec<EventKind> {
        match (call, reply) {
            (Call::Open(start), Ok(value)) => self.opened(start, value),
            (Call::Prompt(turn, seq), reply) => self.finished(turn, seq, reply),
            (Call::Configure(setting, wanted), Ok(value)) => {
                self.configured(setting, wanted, value)
            }
            _ => Vec::new(),
        }
    }

    fn received(&mut self, incoming: Incoming) -> (Vec<EventKind>, Option<Response>) {
        match incoming {
            Incoming::Notification { method, params } if method == "session/update" => {
                (self.updated(params), None)
            }
            Incoming::Request { id, method, params } if method == "session/request_permission" => {
                self.permission(id, params)
            }
            Incoming::Request { id, .. } => {
                refused(id, -32601, "This request is not supported in ticketd")
            }
            _ => (Vec::new(), None),
        }
    }

    fn retain_on_loss(&mut self, events: &mut Vec<EventKind>) {
        if !self.native_subagents
            && let Some(brain) = self.brain.clone()
        {
            let staged = brain.take_staged_bounded(usize::MAX);
            if !staged.is_empty() {
                let poll_seq = self.advance_poll_seq();
                let mut converted = Vec::new();
                apply_brain_deltas_into(
                    &mut converted,
                    &self.id,
                    &self.permission_policy,
                    poll_seq,
                    &mut self.prompt,
                    &mut self.children,
                    staged,
                );
                self.pending_brain_events.extend(converted);
            }
        }
        if !self.pending_brain_events.is_empty() {
            let mut queued: Vec<EventKind> = self.pending_brain_events.drain(..).collect();
            queued.append(events);
            *events = queued;
        }
        if let Some(prompt) = &mut self.prompt {
            prompt.flush_coalesced_tools(&mut self.children, events);
            if prompt.thought.len() > prompt.checkpointed_thought_bytes {
                events.push(prompt.take_thought(true));
            }
        }
    }

    fn disconnected(&mut self) {
        self.runtime.disconnected();
        self.prompt = None;
        self.steer_events = None;
        self.executes.clear();
        self.children.clear();
        self.pending_brain_events.clear();
        self.attachment_files.clear();
        self.question_tools.clear();
        self.brain_wake.notify_one();
    }
}

struct AcpRuntime {
    connection: Arc<Connection<Session>>,
}

impl std::fmt::Debug for AcpRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AntigravityRuntime")
            .field("generation", &self.connection.generation())
            .finish_non_exhaustive()
    }
}

impl Drop for AcpRuntime {
    fn drop(&mut self) {
        self.connection.close_on_drop();
    }
}

fn params(request: impl Serialize) -> Result<Value, Problem> {
    serde_json::to_value(request).map_err(|error| {
        problem(
            ProblemKind::Other,
            format!("Could not encode the Antigravity request: {error}"),
        )
    })
}

fn attachment_prompt(
    text: String,
    attachments: Vec<ChatAttachmentContent>,
) -> io::Result<(Vec<acp::ContentBlock>, Option<AttachmentFiles>)> {
    let mut prompt = Vec::new();
    let mut files = None;
    if !text.is_empty() {
        prompt.push(text.into());
    }
    for attachment in attachments {
        if let Some(url) = attachment.image_data_url() {
            let (mime_type, data) = url
                .strip_prefix("data:")
                .and_then(|url| url.split_once(";base64,"))
                .ok_or(io::ErrorKind::InvalidData)?;
            prompt.push(acp::ContentBlock::Image(acp::ImageContent::new(
                data, mime_type,
            )));
        } else {
            let files = match &files {
                Some(files) => files,
                None => files.insert(AttachmentFiles::new()?),
            };
            let path = files.materialize(&attachment)?;
            let path = path.to_str().ok_or(io::ErrorKind::InvalidData)?;
            let reference = json!({"name": attachment.name(), "path": path});
            prompt.push(format!("Read this Chat attachment snapshot: {reference}").into());
        }
    }
    Ok((prompt, files))
}

impl AcpRuntime {
    async fn request(&self, method: &str, value: Value, call: Call) -> Result<Value, Problem> {
        let resumed_session = match &call {
            Call::Open(SessionStart::Resume(session)) => Some(session.clone()),
            _ => None,
        };
        match self.connection.call(method, |_| Ok((value, call))).await {
            CallOutcome::Reply(value) => Ok(value),
            CallOutcome::Error(error) => {
                let kind = if resumed_session.is_some_and(|session| {
                    // agy uses the generic internal error code for this missing-history reply.
                    let missing = error.code == -32603
                        && error.message
                            == format!(
                                "Failed to read session {}; retry, or load it with session/load",
                                session.0
                            );
                    error.code == -32601 || missing
                }) {
                    ProblemKind::NativeHistoryUnavailable
                } else {
                    ProblemKind::Other
                };
                Err(rpc_problem(&error, kind))
            }
            CallOutcome::TimedOut => Err(problem(
                ProblemKind::Other,
                format!("Antigravity did not answer {method}"),
            )),
            CallOutcome::Lost | CallOutcome::Refused(_) => Err(problem(
                ProblemKind::Other,
                format!("Antigravity stopped during {method}"),
            )),
        }
    }

    async fn open_session(&self, request: OpenRequest) -> Result<(), Problem> {
        let hello = acp::InitializeRequest::new(ProtocolVersion::V1).client_info(
            acp::Implementation::new("ticketd", env!("CARGO_PKG_VERSION")),
        );
        let value = self
            .request("initialize", params(hello)?, Call::Initialize)
            .await?;
        let native_subagents = native_subagent_capability(&value);
        let hello: acp::InitializeResponse = serde_json::from_value(value).map_err(|_| {
            problem(
                ProblemKind::IncompatibleVersion,
                "Antigravity did not return an ACP v1 handshake",
            )
        })?;
        if hello.protocol_version != ProtocolVersion::V1 {
            return Err(problem(
                ProblemKind::IncompatibleVersion,
                "Antigravity did not negotiate ACP v1",
            ));
        }
        {
            let mut state = self.connection.state();
            state.peer.image_input = hello.agent_capabilities.prompt_capabilities.image;
            state.peer.native_subagents = native_subagents;
        }
        let resumed = matches!(request.session, SessionStart::Resume(_));
        let folder = request.working_directory;
        match &request.session {
            SessionStart::New => {
                self.request(
                    "session/new",
                    params(acp::NewSessionRequest::new(folder))?,
                    Call::Open(request.session),
                )
                .await?;
            }
            SessionStart::Resume(session) => {
                if hello
                    .agent_capabilities
                    .session_capabilities
                    .resume
                    .is_none()
                {
                    return Err(problem(
                        ProblemKind::NativeHistoryUnavailable,
                        "Antigravity does not offer native resume",
                    ));
                }
                let resume =
                    acp::ResumeSessionRequest::new(acp::SessionId::new(session.0.clone()), folder);
                self.request(
                    "session/resume",
                    params(resume)?,
                    Call::Open(request.session),
                )
                .await?;
            }
            SessionStart::Branch { .. } => {
                return Err(problem(
                    ProblemKind::Other,
                    "Antigravity does not support branching from an earlier message yet.",
                ));
            }
        }
        let (session_id, brain_root) = {
            let state = self.connection.state();
            (state.peer.id.clone(), state.peer.brain_root.clone())
        };
        let Some(session_id) = session_id else {
            return Err(problem(
                ProblemKind::Other,
                "Antigravity did not identify the session",
            ));
        };
        if !native_subagents && let Some(root) = brain_root {
            let sid = session_id.0.to_string();
            if let Ok(observer) =
                tokio::task::spawn_blocking(move || BrainObserver::new(sid, root, resumed)).await
            {
                let active = observer.is_active();
                let mut state = self.connection.state();
                if !state.is_closed() {
                    state.peer.brain = Some(Arc::new(BrainSync::new(observer)));
                    if active {
                        state.peer.brain_wake.notify_one();
                    }
                }
            }
        }
        Ok(())
    }

    async fn start(
        &self,
        request: OpenRequest,
        permission: String,
        events: mpsc::Sender<RuntimeEvent>,
    ) -> Result<(), Problem> {
        let generation = request.generation;
        let initial = request.settings.clone();
        self.open_session(request).await?;
        let native_permission = (permission != settings::OWN && permission != settings::FULL)
            .then(|| permission.clone());
        let mut requested = [
            (SettingKey::Permission, native_permission),
            (SettingKey::Model, initial.model),
            (SettingKey::Effort, initial.effort),
        ];
        for (setting, value) in &mut requested {
            let Some(wanted) = value else { continue };
            // The model's configuration reply reports the effort choices it supports.
            if *setting == SettingKey::Effort
                && initial.retain_effort_if_supported
                && !settings::select(&self.connection.state().peer.configs, *setting)
                    .is_some_and(|(_, select)| settings::offers(select, wanted))
            {
                *value = None;
                continue;
            }
            // Said by name: a person whose Chat does not open has to know which.
            if *setting == SettingKey::Permission
                && !settings::select(&self.connection.state().peer.configs, *setting)
                    .is_some_and(|(_, select)| settings::offers(select, wanted))
            {
                return Err(missing_mode(wanted));
            }
            let outcome = self.configure(*setting, wanted.clone()).await;
            if outcome != SettingOutcome::Applied {
                return Err(opening_setting_problem(*setting, outcome));
            }
        }
        // A later configuration reply can change an earlier choice. All requested
        // values must be in effect together before the host can send a Prompt.
        let mut state = self.connection.state();
        if state.is_closed() {
            return Err(problem(
                ProblemKind::Other,
                "Antigravity stopped before the session opened",
            ));
        }
        for (setting, value) in requested {
            if let Some(value) = value
                && !confirmed(&state.peer.configs, setting, &value)
            {
                return Err(opening_setting_problem(
                    setting,
                    SettingOutcome::Unconfirmed,
                ));
            }
        }
        let record = params(settings::Record {
            permission: Some(permission),
        })?;
        // Save the startup choice before exposing controls that can replace it.
        let reports = [
            EventKind::Notice {
                turn: None,
                kind: NoticeKind::EffectiveSettings,
                message: "Antigravity confirmed the permission in effect".to_owned(),
                detail: Some(ProviderDetail::new("session/settings", &record.to_string())),
            },
            state.peer.settings_report(),
        ];
        let permits = events.try_reserve_many(reports.len()).map_err(|_| {
            problem(
                ProblemKind::Other,
                "Antigravity sent too many events before the session opened",
            )
        })?;
        for (permit, kind) in permits.zip(reports) {
            permit.send(RuntimeEvent { generation, kind });
        }
        state.peer.settings_confirmed = true;
        state.peer.steer_events = Some(events.clone());
        let poller = (!state.peer.native_subagents)
            .then(|| {
                state
                    .peer
                    .brain
                    .clone()
                    .map(|brain| (brain, Arc::clone(&state.peer.brain_wake)))
            })
            .flatten();
        drop(state);
        if let Some((brain, wake)) = poller {
            tokio::spawn(
                brain_poller(
                    Arc::clone(&self.connection),
                    brain,
                    wake,
                    events,
                    generation,
                )
                .instrument(tracing::Span::current()),
            );
        }
        Ok(())
    }

    async fn configure(&self, setting: SettingKey, wanted: String) -> SettingOutcome {
        let result = self
            .connection
            .call("session/set_config_option", |session| {
                let id = session.id.clone().ok_or(Refusal::RuntimeClosed)?;
                let (config, select) =
                    settings::select(&session.configs, setting).ok_or(Refusal::Unsupported)?;
                if !settings::offers(select, &wanted) {
                    return Err(Refusal::Unsupported);
                }
                let request = acp::SetSessionConfigOptionRequest::new(
                    id,
                    config.clone(),
                    acp::SessionConfigOptionValue::value_id(wanted.clone()),
                );
                let payload = params(request).map_err(|_| Refusal::Unsupported)?;
                Ok((payload, Call::Configure(setting, wanted.clone())))
            })
            .await;
        match result {
            CallOutcome::Reply(reply)
                if serde_json::from_value::<acp::SetSessionConfigOptionResponse>(reply.clone())
                    .is_ok_and(|reply| confirmed(&reply.config_options, setting, &wanted)) =>
            {
                SettingOutcome::Applied
            }
            CallOutcome::Reply(_) => SettingOutcome::Refused {
                reason: "Antigravity did not confirm the requested setting".to_owned(),
            },
            CallOutcome::Error(error) => SettingOutcome::Refused {
                reason: error.message,
            },
            CallOutcome::Refused(reason) => SettingOutcome::Refused {
                reason: reason.reason().to_owned(),
            },
            CallOutcome::TimedOut | CallOutcome::Lost => SettingOutcome::Unconfirmed,
        }
    }
}

fn confirmed(configs: &[acp::SessionConfigOption], setting: SettingKey, value: &str) -> bool {
    settings::select(configs, setting)
        .is_some_and(|(_, select)| select.current_value.0.as_ref() == value)
}

fn missing_mode(mode: &str) -> Problem {
    let label = ticketd_core::harnesses::ANTIGRAVITY
        .permissions
        .iter()
        .find(|choice| choice.id == mode)
        .map_or(mode, |choice| choice.label);
    problem(
        ProblemKind::PermissionUnavailable,
        format!("the mode \u{201c}{label}\u{201d} is not offered"),
    )
}

fn opening_setting_problem(setting: SettingKey, outcome: SettingOutcome) -> Problem {
    let (kind, fallback) = match setting {
        SettingKey::Permission => (
            ProblemKind::PermissionUnavailable,
            "Antigravity did not confirm the requested approval mode",
        ),
        SettingKey::Model | SettingKey::Effort => (
            ProblemKind::Other,
            "Antigravity did not confirm the requested setting",
        ),
    };
    let reason = match outcome {
        SettingOutcome::Refused { reason } => reason,
        _ => fallback.to_owned(),
    };
    problem(kind, reason)
}

fn native_subagent_capability(initialize_reply: &Value) -> bool {
    initialize_reply
        .pointer("/agentCapabilities/subagents")
        .or_else(|| initialize_reply.pointer("/agentCapabilities/sessionCapabilities/subagents"))
        .or_else(|| initialize_reply.pointer("/agentCapabilities/session_capabilities/subagents"))
        .is_some_and(|cap| !cap.is_null() && cap.as_bool() != Some(false))
}

async fn brain_poller(
    connection: Arc<Connection<Session>>,
    brain: Arc<BrainSync>,
    wake: Arc<Notify>,
    events: mpsc::Sender<RuntimeEvent>,
    generation: RuntimeGeneration,
) {
    let mut next_periodic: Option<Instant> = None;
    let mut might_have_deferred = false;
    let mut backpressure_logged = false;
    loop {
        if events.is_closed() {
            break;
        }
        let (pending_len, is_closed) = {
            let state = connection.state();
            (state.peer.pending_brain_events.len(), state.is_closed())
        };
        if is_closed {
            break;
        }

        // Enforce `MAX_PENDING_BRAIN_EVENTS` before polling so a full event channel never causes
        // a single poll batch to exceed the queue cap or advance cursors past buffered capacity.
        let available_events = MAX_PENDING_BRAIN_EVENTS.saturating_sub(pending_len);
        let delta_budget = available_events / MAX_EVENTS_PER_BRAIN_DELTA;
        if delta_budget == 0 {
            if !backpressure_logged {
                backpressure_logged = true;
                tracing::debug!(
                    generation = generation.0,
                    queued = pending_len,
                    "antigravity brain poller pausing disk scan until pending events drain"
                );
            }
            tokio::select! {
                _ = sleep_until(Instant::now() + BRAIN_RETRY_INTERVAL) => {}
                _ = wake.notified() => {}
                _ = events.closed() => break,
            }
            let mut state = connection.state();
            if state.is_closed() {
                break;
            }
            if state
                .peer
                .flush_pending_brain_events(&events, generation)
                .is_err()
            {
                return;
            }
            continue;
        }

        let active = brain.has_work();
        if !active && pending_len == 0 && !might_have_deferred {
            next_periodic = None;
            tokio::select! {
                _ = wake.notified() => {}
                _ = events.closed() => break,
            }
            continue;
        }

        if pending_len > 0 {
            // Unsent events are waiting for channel space; wake shortly to flush them without
            // waiting a full poll interval.
            let due = Instant::now() + BRAIN_RETRY_INTERVAL;
            tokio::select! {
                _ = sleep_until(due) => {}
                _ = wake.notified() => {}
                _ = events.closed() => break,
            }
        } else if let Some(due) = next_periodic {
            tokio::select! {
                _ = sleep_until(due) => {
                    next_periodic = Some(Instant::now() + BRAIN_POLL_INTERVAL);
                }
                _ = wake.notified() => {}
                _ = events.closed() => break,
            }
        } else {
            next_periodic = Some(Instant::now() + BRAIN_POLL_INTERVAL);
        }

        if events.is_closed() || connection.state().is_closed() {
            break;
        }

        let has_staged = if active {
            let brain_for_poll = Arc::clone(&brain);
            let span = tracing::Span::current();
            match tokio::task::spawn_blocking(move || {
                let _entered = span.enter();
                brain_for_poll.poll_blocking(PollMode::Live, delta_budget)
            })
            .await
            {
                Ok(has_staged) => has_staged,
                Err(_) => break,
            }
        } else {
            false
        };

        if !has_staged && !might_have_deferred && pending_len == 0 {
            continue;
        }

        let mut state = connection.state();
        if state.is_closed() {
            break;
        }
        let current_budget = MAX_PENDING_BRAIN_EVENTS
            .saturating_sub(state.peer.pending_brain_events.len())
            / MAX_EVENTS_PER_BRAIN_DELTA;
        let deltas = if current_budget > 0 {
            brain.take_staged_bounded(current_budget)
        } else {
            Vec::new()
        };
        let emitted = if !deltas.is_empty() {
            state.peer.apply_brain_deltas(deltas)
        } else if state.peer.has_deferred_brain_tools() {
            state.peer.flush_deferred_brain_tools_on_tick()
        } else {
            Vec::new()
        };
        might_have_deferred = state.peer.has_deferred_brain_tools();
        if !emitted.is_empty() {
            state.peer.pending_brain_events.extend(emitted);
        }
        // Flush strictly while holding `connection.state()` so TurnEnded can never overtake
        // an unsent suffix, and keep any unreserved remainder queued rather than dropping it.
        match state.peer.flush_pending_brain_events(&events, generation) {
            Ok(true) => {
                backpressure_logged = false;
            }
            Ok(false) => {}
            Err(()) => return,
        }
    }
}

pub(super) async fn open_with_pictures(
    io: Io,
    request: OpenRequest,
    permission: String,
    pictures: crate::step_pictures::SessionPictures,
) -> Result<OpenedRuntime, Problem> {
    open_session_with_brain_root(
        io,
        request,
        permission,
        default_brain_root(),
        Some(pictures),
    )
    .await
}

#[cfg(test)]
pub(super) async fn open(
    io: Io,
    request: OpenRequest,
    permission: String,
) -> Result<OpenedRuntime, Problem> {
    open_session_with_brain_root(io, request, permission, default_brain_root(), None).await
}

#[cfg(test)]
pub(super) async fn open_with_brain_root(
    io: Io,
    request: OpenRequest,
    permission: String,
    brain_root: Option<PathBuf>,
) -> Result<OpenedRuntime, Problem> {
    open_session_with_brain_root(io, request, permission, brain_root, None).await
}

async fn open_session_with_brain_root(
    io: Io,
    request: OpenRequest,
    permission: String,
    brain_root: Option<PathBuf>,
    pictures: Option<crate::step_pictures::SessionPictures>,
) -> Result<OpenedRuntime, Problem> {
    let (connection, events, sender) = Connection::start(
        io,
        Session {
            brain_root,
            pictures,
            scratchpad: request.scratchpad.clone(),
            permission_policy: if permission == settings::FULL {
                PermissionPolicy::Full
            } else {
                PermissionPolicy::Own
            },
            ..Default::default()
        },
        request.generation,
        json_rpc::Options {
            harness: &ANTIGRAVITY,
            include_version: true,
            reply_timeout: CHECK_TIMEOUT,
        },
    );
    let runtime = AcpRuntime { connection };
    if let Err(problem) = runtime.start(request, permission, sender).await {
        runtime.close().await;
        return Err(problem);
    }
    Ok(OpenedRuntime {
        runtime: Arc::new(runtime),
        events,
        capabilities: capabilities(),
    })
}

#[async_trait]
impl HarnessRuntime for AcpRuntime {
    fn supports_image_input(&self) -> Option<bool> {
        Some(self.connection.state().peer.image_input)
    }

    async fn submit(&self, submission: Submission) -> DispatchOutcome {
        self.submit_with_admission(submission, None).await
    }

    async fn submit_with_admission(
        &self,
        submission: Submission,
        admission: Option<crate::PromptAdmission>,
    ) -> DispatchOutcome {
        let Submission {
            submission,
            generation,
            kind,
            text,
            context,
            attachments,
        } = submission;
        // ACP takes one person-driven prompt: the labelled parts and the words are one text.
        let text = if context.is_empty() {
            text
        } else {
            [context.join("\n\n"), text].join("\n\n")
        };
        let rpc = &self.connection;
        let is_steer = matches!(kind, crate::SubmissionKind::Steer { .. });
        if let Err(refusal) = rpc.check_generation(generation) {
            return DispatchOutcome::NotSent(refusal);
        }
        let (prompt, files) = if attachments.is_empty() {
            (vec![text.into()], None)
        } else {
            if self.supports_image_input() == Some(false)
                && attachments.iter().any(ChatAttachmentContent::is_image)
            {
                return DispatchOutcome::NotSent(Refusal::ImageInputUnsupported);
            }
            let prepared = tokio::task::spawn_blocking(move || {
                attachment_prompt(text, attachments).inspect_err(|error| {
                    tracing::warn!(error_kind = %error.kind(), "chat attachment handoff failed");
                })
            })
            .await;
            let Ok(Ok(prepared)) = prepared else {
                return DispatchOutcome::NotSent(Refusal::AttachmentUnavailable);
            };
            prepared
        };
        let prepare = |session: &mut Session| {
            session.runtime.check_submission(&kind, true)?;
            let id = session.id.clone().ok_or(Refusal::RuntimeClosed)?;
            if let crate::SubmissionKind::Steer { expected_turn } = &kind {
                // A stopped turn takes no more work.
                if session.runtime.interrupted(expected_turn) {
                    return Err(Refusal::TurnMismatch {
                        active: Some(expected_turn.clone()),
                    });
                }
                if !session
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| prompt.turn == *expected_turn)
                {
                    return Err(Refusal::TurnMismatch { active: None });
                }
            }
            let request = acp::PromptRequest::new(id, prompt);
            let params = params(request).map_err(|_| Refusal::Unsupported)?;
            if let Some(files) = files {
                session.attachment_files.push(files);
            }
            if let crate::SubmissionKind::Steer { expected_turn } = kind {
                // The steer is another Prompt of the running Turn: nothing is cancelled.
                session.runtime.submission_written(&submission);
                let held = session.runtime.request_count();
                let mut flushed = Vec::new();
                let Some(prompt) = session.prompt.as_mut() else {
                    return Err(Refusal::TurnMismatch { active: None });
                };
                let seq = prompt.begin_steer(submission, held, &mut flushed);
                session.pending_brain_events.extend(flushed);
                session.brain_wake.notify_one();
                return Ok((params, Call::Prompt(expected_turn, seq)));
            }
            let turn = NativeTurnId::new(uuid::Uuid::new_v4().to_string());
            session.runtime.turn_started(&turn);
            session.runtime.submission_written(&submission);
            let model = settings::select(&session.configs, SettingKey::Model)
                .map(|(_, select)| select.current_value.0.to_string());
            session.prompt = Some(Prompt::new(turn.clone(), submission, model));
            Ok((params, Call::Prompt(turn, 0)))
        };
        let result = rpc
            .send_request_with_admission("session/prompt", prepare, admission)
            .await;
        if result.is_ok() && is_steer {
            // What the steer closed reaches the Chat now, ahead of anything the steer starts.
            let mut state = rpc.state();
            if let Some(events) = state.peer.steer_events.clone() {
                let _ = state.peer.flush_pending_brain_events(&events, generation);
            }
        }
        match result {
            Ok(_) => DispatchOutcome::Written,
            Err(WriteFailure::Refused(refusal)) => DispatchOutcome::NotSent(refusal),
            Err(WriteFailure::Lost) => DispatchOutcome::UnknownAfterLoss,
        }
    }

    async fn respond(&self, response: InteractionResponse) -> RespondOutcome {
        self.connection.respond(response.generation, |session| {
            if session.prompt.as_ref().is_some_and(|prompt| session.runtime.interrupted(&prompt.turn)) {
                return Err(Refusal::UnknownRequest);
            }
            let (frame, deny) = session.runtime.answer(&response.request, |request| {
                if let InteractionAnswer::Refuse(reason) = &response.answer {
                    let frame = json!({
                        "id": request.rpc_id.as_ref(),
                        "error": {"code": -32000, "message": reason}
                    });
                    return Ok((frame, Some(request.tool.clone())));
                }
                let InteractionAnswer::NativeApproval(selected) = response.answer else {
                    return Err(Refusal::Unsupported);
                };
                let (option, kind) = request.options.iter().find(|(id, _)| id.0.as_ref() == selected)
                    .ok_or(Refusal::Unsupported)?;
                let deny = matches!(kind, acp::PermissionOptionKind::RejectOnce | acp::PermissionOptionKind::RejectAlways)
                    .then(|| request.tool.clone());
                let result = acp::RequestPermissionResponse::new(acp::RequestPermissionOutcome::Selected(
                    acp::SelectedPermissionOutcome::new(option.clone()),
                ));
                Ok((json!({"id": request.rpc_id.as_ref(), "result": params(result).map_err(|_| Refusal::Unsupported)?}), deny))
            })?;
            if let Some(tool) = deny && let Some(prompt) = &mut session.prompt { prompt.denied.insert(tool); }
            Ok(frame)
        }).await
    }

    async fn interrupt(&self, request: InterruptRequest) -> InterruptOutcome {
        if let Err(refusal) = self.connection.check_generation(request.generation) {
            return InterruptOutcome::NotSent(refusal);
        }
        let outcome = self
            .connection
            .write_frames(|session| {
                let first_interrupt = !session.runtime.interrupted(&request.expected_turn);
                session.runtime.mark_interrupt(&request.expected_turn)?;
                let id = session.id.clone().ok_or(Refusal::RuntimeClosed)?;
                let payload =
                    params(acp::CancelNotification::new(id)).map_err(|_| Refusal::Unsupported)?;
                let mut pending = Vec::new();
                if first_interrupt && let Some(prompt) = &mut session.prompt {
                    // This is the only active Prompt. Its approvals can leave
                    // the UI before their wire replies finish, and agy can
                    // report their tool failures as soon as it receives cancel.
                    for (_, request) in session.runtime.unanswered() {
                        prompt.cancel_approval(&request.tool);
                        pending.push(Arc::clone(&request.rpc_id));
                    }
                }
                let cancel = json!({"method": "session/cancel", "params": payload});
                Ok(std::iter::once(cancel)
                    .chain(pending.into_iter().map(|id| cancelled_permission(&id))))
            })
            .await;
        match outcome {
            Ok(()) if !self.connection.state().is_closed() => InterruptOutcome::Acknowledged,
            Ok(()) | Err(WriteFailure::Lost) => InterruptOutcome::Unconfirmed,
            Err(WriteFailure::Refused(refusal)) => InterruptOutcome::NotSent(refusal),
        }
    }

    async fn change_setting(&self, change: SettingChange) -> SettingOutcome {
        if let Err(refusal) = self.connection.check_generation(change.generation) {
            return SettingOutcome::Refused {
                reason: refusal.reason().to_owned(),
            };
        }
        if change.setting == SettingKey::Permission {
            let state = self.connection.state();
            if state.is_closed() {
                return SettingOutcome::Refused {
                    reason: Refusal::RuntimeClosed.reason().to_owned(),
                };
            }
            if let Err(refusal) = state
                .peer
                .runtime
                .check_submission(&crate::SubmissionKind::StartTurn, false)
            {
                return SettingOutcome::Refused {
                    reason: refusal.reason().to_owned(),
                };
            }
            let current = state.peer.current_permission();
            if current == Some(change.value.as_str()) {
                return SettingOutcome::Applied;
            }
            if let Some(reason) =
                settings::permission(&state.peer.configs, current).refusal(&change.value)
            {
                return SettingOutcome::Refused { reason };
            }
            if state.peer.permission_policy == PermissionPolicy::Full
                || matches!(change.value.as_str(), settings::OWN | settings::FULL)
            {
                return SettingOutcome::ReopenSession;
            }
        }
        self.configure(change.setting, change.value).await
    }

    async fn close(&self) -> CloseOutcome {
        self.connection
            .close(
                ADAPTER_CLOSE_TIMEOUT,
                "Antigravity ACP",
                "tools it started may still be running",
            )
            .await
    }
}

#[cfg(test)]
mod brain_sync_tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::sync::Barrier;

    fn write_meta(root: &std::path::Path, parent: &str, child: &str) {
        let dir = root
            .join(parent)
            .join(".system_generated")
            .join("subagents");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(format!("{child}.json")),
            json!({
                "conversation_id": child,
                "role": "Worker",
                "type_name": "self",
                "status": "SUBAGENT_STATE_ALIVE",
                "spawn_step_index": 2
            })
            .to_string(),
        )
        .unwrap();
    }

    fn append_tx(root: &std::path::Path, conv_id: &str, line: &Value) {
        let path = root
            .join(conv_id)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }

    #[test]
    fn child_seen_flood_never_drops_confirmed_kill() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("brain");
        write_meta(&root, "sess-1", "target-child");

        let sync = BrainSync::new(BrainObserver::new("sess-1".to_owned(), root.clone(), false));
        sync.enqueue_trigger("invoke_subagent", None);
        assert!(sync.poll_blocking(PollMode::Live, 100));
        let started = sync.take_staged_bounded(100);
        assert!(started.iter().any(|d| matches!(
            d,
            BrainDelta::Started { child_id, .. } if child_id == "target-child"
        )));

        // Flood child_seen well past any per-command limit, then enqueue a confirmed kill.
        for i in 0..500 {
            sync.enqueue_child_seen(&format!("noise-child-{i}"));
        }
        for _ in 0..2000 {
            sync.enqueue_child_seen("target-child");
        }
        sync.enqueue_kill_confirmed(json!({
            "Action": "kill",
            "ConversationIds": ["target-child"]
        }));

        assert!(sync.poll_blocking(PollMode::Live, 100));
        let deltas = sync.take_staged_bounded(100);
        assert!(deltas.iter().any(|d| matches!(
            d,
            BrainDelta::Ended {
                child_id,
                outcome: BrainChildOutcome::StoppedByMainAgent,
                ..
            } if child_id == "target-child"
        )));
    }

    #[test]
    fn live_poll_stages_atomically_under_observer_lock_before_turn_end_drain() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("brain");
        write_meta(&root, "sess-race", "child-race");
        append_tx(
            &root,
            "child-race",
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": 1,
                "status": "DONE",
                "content": "Before turn end.",
                "tool_calls": []
            }),
        );

        let sync = Arc::new(BrainSync::new(BrainObserver::new(
            "sess-race".to_owned(),
            root.clone(),
            false,
        )));
        sync.enqueue_trigger("invoke_subagent", None);

        // Race a live poll against drain_turn_end across threads; whichever acquires `observer`
        // first, `drain_turn_end` must ALWAYS receive "Before turn end." and leave nothing
        // orphaned in `staged` afterward.
        let barrier = Arc::new(Barrier::new(2));
        let live_sync = Arc::clone(&sync);
        let live_barrier = Arc::clone(&barrier);
        let live = std::thread::spawn(move || {
            live_barrier.wait();
            live_sync.poll_blocking(PollMode::Live, 100)
        });

        barrier.wait();
        let turn_end_deltas = sync.drain_turn_end(PollMode::TurnCompleted);
        let _ = live.join();

        assert!(
            turn_end_deltas.iter().any(|d| matches!(
                d,
                BrainDelta::Message { child_id, text, .. }
                    if child_id == "child-race" && text == "Before turn end."
            )),
            "turn-end drain must always observe child messages from concurrent live polls: {turn_end_deltas:?}"
        );
        assert!(
            sync.take_staged_bounded(100).is_empty(),
            "no child delta may remain staged after drain_turn_end"
        );
    }

    #[test]
    fn retain_on_loss_flushes_staged_brain_deltas_in_order() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("brain");
        write_meta(&root, "sess-loss", "child-loss");
        append_tx(
            &root,
            "child-loss",
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": 1,
                "status": "DONE",
                "content": "Observed right before EOF.",
                "tool_calls": []
            }),
        );

        let sync = Arc::new(BrainSync::new(BrainObserver::new(
            "sess-loss".to_owned(),
            root,
            false,
        )));
        sync.enqueue_trigger("invoke_subagent", None);
        assert!(sync.poll_blocking(PollMode::Live, 100));

        let mut session = Session {
            id: Some(acp::SessionId::new("sess-loss")),
            brain: Some(Arc::clone(&sync)),
            ..Default::default()
        };
        let mut tail = Vec::new();
        session.retain_on_loss(&mut tail);

        assert!(tail.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == "child-loss"
        )));
        assert!(tail.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentMessage { sub_agent, text, .. }
                if sub_agent.0 == "child-loss" && text == "Observed right before EOF."
        )));
        assert!(sync.take_staged_bounded(100).is_empty());
    }

    #[test]
    fn brain_ended_delta_forwards_failure_detail_only_for_failed_runs() {
        let mut prompt = None;
        let mut children = BTreeMap::new();
        let mut events = Vec::new();
        let session_id = Some(acp::SessionId::new("sess-detail"));
        let policy = PermissionPolicy::default();

        for child_id in ["c-failed", "c-blank", "c-done", "c-stopped"] {
            children.insert(
                child_id.to_owned(),
                TrackedChild {
                    active_run: Some(format!("brain:{child_id}:1")),
                    ..Default::default()
                },
            );
        }

        apply_brain_deltas_into(
            &mut events,
            &session_id,
            &policy,
            1,
            &mut prompt,
            &mut children,
            vec![
                BrainDelta::Ended {
                    child_id: "c-failed".to_owned(),
                    run: 1,
                    outcome: BrainChildOutcome::Failed,
                    detail: Some("  sandbox exited with status 1  ".to_owned()),
                },
                BrainDelta::Ended {
                    child_id: "c-blank".to_owned(),
                    run: 1,
                    outcome: BrainChildOutcome::Failed,
                    detail: Some("   ".to_owned()),
                },
                BrainDelta::Ended {
                    child_id: "c-done".to_owned(),
                    run: 1,
                    outcome: BrainChildOutcome::Completed,
                    detail: Some("ignored".to_owned()),
                },
                BrainDelta::Ended {
                    child_id: "c-stopped".to_owned(),
                    run: 1,
                    outcome: BrainChildOutcome::StoppedByMainAgent,
                    detail: Some("ignored".to_owned()),
                },
            ],
        );

        let ended: Vec<_> = events
            .into_iter()
            .filter_map(|event| match event {
                EventKind::SubAgentEnded {
                    sub_agent,
                    outcome,
                    detail,
                    ..
                } => Some((sub_agent.0, outcome, detail)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ended,
            [
                (
                    "c-failed".to_owned(),
                    SubAgentOutcome::Failed,
                    Some("sandbox exited with status 1".to_owned()),
                ),
                ("c-blank".to_owned(), SubAgentOutcome::Failed, None),
                ("c-done".to_owned(), SubAgentOutcome::Completed, None),
                (
                    "c-stopped".to_owned(),
                    SubAgentOutcome::Stopped(SubAgentStopper::MainAgent),
                    None,
                ),
            ]
        );
    }
}
