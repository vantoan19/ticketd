//! Stateful, bounded observer for Antigravity local `brain/` sub-agent and swarm transcripts.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use serde_json::Value;

use super::codec::{
    ByteTailer, MetadataState, SwarmMemberState, TranscriptEntry, parse_idle_notice,
    parse_message_sender_and_body, parse_spawn_conversation_id, parse_subagent_metadata,
    parse_swarm_members, parse_transcript_line,
};
use super::paths::{
    MAX_SUBAGENT_META_BYTES, MAX_SWARM_MEMBERS_BYTES, is_safe_regular_file,
    is_valid_conversation_id, list_subagent_ids, read_bounded_file, subagent_meta_path,
    swarm_members_path, transcript_path,
};

/// Maximum concurrently tracked active sub-agents and swarm members per session.
pub(crate) const MAX_ACTIVE_CHILDREN: usize = 64;
/// Maximum retired child cursors retained in FIFO order for potential wakeups.
pub(crate) const MAX_RETIRED_CURSORS: usize = 256;
/// Maximum unmatched `invoke_subagent` launch labels buffered per parent conversation.
pub(crate) const MAX_PENDING_LAUNCHES_PER_PARENT: usize = 64;

/// Antigravity tool names that activate local `brain/` observation.
pub(crate) const TRIGGER_TOOLS: &[&str] = &[
    "invoke_subagent",
    "swarm",
    "send_message",
    "manage_subagents",
    "post_message",
    "swarm_wait",
];

const SWARM_TOOLS: &[&str] = &["swarm", "post_message", "swarm_wait"];

/// Polling lifecycle mode passed to [`BrainObserver::poll`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PollMode {
    /// Periodic or mid-turn trigger poll.
    Live,
    /// Synchronous drain right as the Prompt completed (`EndTurn`).
    TurnCompleted,
    /// Synchronous drain right as the Prompt failed or was interrupted.
    TurnAborted,
}

/// Terminal outcome reported by the `brain/` observer for one child run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrainChildOutcome {
    Completed,
    Failed,
    StoppedByMainAgent,
}

/// Normalized lifecycle and transcript deltas produced by [`BrainObserver::poll`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BrainDelta {
    Started {
        child_id: String,
        /// `None` for direct children of the root session; `Some(parent)` for nested grandchildren.
        parent_id: Option<String>,
        run: u32,
        role: Option<String>,
        subagent_type: Option<String>,
        prompt: Option<String>,
        model: Option<String>,
        is_swarm: bool,
    },
    MetadataUpdated {
        child_id: String,
        run: u32,
        role: Option<String>,
        subagent_type: Option<String>,
        prompt: Option<String>,
        model: Option<String>,
        is_swarm: bool,
    },
    Reasoning {
        child_id: String,
        run: u32,
        step_index: u64,
        text: String,
        running: bool,
    },
    Message {
        child_id: String,
        run: u32,
        step_index: u64,
        text: String,
    },
    ToolCall {
        child_id: String,
        run: u32,
        step_index: u64,
        tool_index: usize,
        expected_result_step: u64,
        name: String,
        args: Value,
    },
    ToolResult {
        child_id: String,
        run: u32,
        step_index: u64,
        output: String,
        failed: bool,
    },
    Ended {
        child_id: String,
        run: u32,
        outcome: BrainChildOutcome,
    },
}

#[derive(Debug, Clone)]
struct PendingLaunch {
    step_index: u64,
    expected_step_index: u64,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    provisional_child: Option<String>,
}

#[derive(Debug, Default)]
struct ConversationLogState {
    tailer: ByteTailer,
    pending_launches: VecDeque<PendingLaunch>,
    model: Option<String>,
    latest_planner_final: bool,
    last_planner_had_tool_calls: bool,
    last_planner_running: bool,
    pending_tool_steps: BTreeSet<u64>,
    emitted_tool_calls: BTreeSet<(u64, usize)>,
    emitted_tool_results: BTreeSet<u64>,
    emitted_messages: BTreeSet<u64>,
    emitted_thinking: HashMap<u64, (String, bool)>,
}

impl ConversationLogState {
    fn reset_step_tracking(&mut self) {
        self.pending_launches.clear();
        self.latest_planner_final = false;
        self.last_planner_had_tool_calls = false;
        self.last_planner_running = false;
        self.pending_tool_steps.clear();
        self.emitted_tool_calls.clear();
        self.emitted_tool_results.clear();
        self.emitted_messages.clear();
        self.emitted_thinking.clear();
    }

    fn reset_run_boundary(&mut self) {
        self.latest_planner_final = false;
        self.last_planner_had_tool_calls = false;
        self.last_planner_running = false;
        self.pending_tool_steps.clear();
    }

    fn push_pending_launch(&mut self, launch: PendingLaunch) {
        while self.pending_launches.len() >= MAX_PENDING_LAUNCHES_PER_PARENT {
            self.pending_launches.pop_front();
        }
        self.pending_launches.push_back(launch);
    }

    fn take_launch_for_spawn(&mut self, step_index: Option<u64>) -> Option<PendingLaunch> {
        if let Some(step) = step_index
            && let Some(pos) = self
                .pending_launches
                .iter()
                .position(|launch| launch.expected_step_index == step)
        {
            return self.pending_launches.remove(pos);
        }
        if self.pending_launches.len() == 1 {
            return self.pending_launches.pop_front();
        }
        None
    }

    fn prune_failed_launch(&mut self, step_index: Option<u64>) {
        if let Some(step) = step_index
            && let Some(pos) = self
                .pending_launches
                .iter()
                .position(|launch| launch.expected_step_index == step)
        {
            self.pending_launches.remove(pos);
        }
    }

    fn claim_provisional_for_metadata(
        &mut self,
        child_id: &str,
        role: Option<&str>,
        type_name: Option<&str>,
        spawn_step_index: Option<u64>,
    ) -> Option<(Option<String>, Option<String>, Option<String>)> {
        let idx = if let Some(spawn_step) = spawn_step_index {
            self.pending_launches
                .iter()
                .position(|launch| {
                    launch.provisional_child.is_none()
                        && launch.expected_step_index == spawn_step
                        && role_matches(launch.role.as_deref(), role)
                        && type_matches(launch.subagent_type.as_deref(), type_name)
                })
                .or_else(|| {
                    self.pending_launches.iter().position(|launch| {
                        launch.provisional_child.is_none()
                            && launch.step_index == spawn_step
                            && role_matches(launch.role.as_deref(), role)
                            && type_matches(launch.subagent_type.as_deref(), type_name)
                    })
                })
        } else {
            None
        }
        .or_else(|| {
            let mut candidates = self
                .pending_launches
                .iter()
                .enumerate()
                .filter(|(_, launch)| {
                    launch.provisional_child.is_none()
                        && role_matches(launch.role.as_deref(), role)
                        && type_matches(launch.subagent_type.as_deref(), type_name)
                });
            let first = candidates.next()?;
            Some(first.0)
        });
        let launch = self.pending_launches.get_mut(idx?)?;
        launch.provisional_child = Some(child_id.to_owned());
        Some((
            launch.role.clone(),
            launch.subagent_type.clone(),
            launch.prompt.clone(),
        ))
    }
}

fn role_matches(launch_role: Option<&str>, meta_role: Option<&str>) -> bool {
    match (launch_role, meta_role) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

fn type_matches(launch_type: Option<&str>, meta_type: Option<&str>) -> bool {
    match (launch_type, meta_type) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

#[derive(Debug)]
struct ActiveChild {
    id: String,
    /// Root-relative parent ID (`None` for direct children of `root_session_id`).
    parent_id: Option<String>,
    run: u32,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    is_swarm: bool,
    log: ConversationLogState,
    last_hit_tick_cap: bool,
    awaiting_wakeup_boundary: bool,
    pending_idle_end: bool,
    pending_message_end: bool,
    pending_outcome: Option<BrainChildOutcome>,
}

impl ActiveChild {
    fn parent_conversation<'a>(&'a self, root_session_id: &'a str) -> &'a str {
        self.parent_id.as_deref().unwrap_or(root_session_id)
    }

    fn ready_to_complete(&self) -> bool {
        if self.last_hit_tick_cap {
            return false;
        }
        if self.pending_outcome.is_some() || self.pending_idle_end {
            return true;
        }
        self.pending_message_end
            && self.log.latest_planner_final
            && self.log.pending_tool_steps.is_empty()
    }
}

#[derive(Debug)]
struct RetiredCursor {
    parent_id: Option<String>,
    run: u32,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    is_swarm: bool,
    permanently_killed: bool,
    retired_awaiting_wrapup: bool,
    log: ConversationLogState,
}

#[derive(Debug, Default)]
struct PendingOrchestration {
    reactivations: VecDeque<String>,
    kills: Vec<(String, BrainChildOutcome)>,
    kill_all_parent: Option<String>,
}

#[derive(Debug, Default)]
struct ChildMeta {
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    model: Option<String>,
}

/// On-demand, bounded reader for Antigravity's local `brain/<sessionId>/.system_generated` tree.
#[derive(Debug)]
pub(crate) struct BrainObserver {
    root_session_id: String,
    brain_root: PathBuf,
    invalid_session: bool,
    active: bool,
    active_cap_logged: bool,
    swarm_enabled: bool,
    root_log: ConversationLogState,
    active_children: BTreeMap<String, ActiveChild>,
    acp_seen_children: HashSet<String>,
    retired: HashMap<String, RetiredCursor>,
    retired_order: VecDeque<String>,
    pending_reactivations: VecDeque<String>,
    pending_kills: HashSet<String>,
    pending_kill_all_parents: HashSet<String>,
    deferred_idle_ends: HashSet<String>,
    deferred_message_ends: HashSet<(String, String)>,
}

impl BrainObserver {
    /// Creates a new observer rooted at `brain_root` for `root_session_id`.
    ///
    /// When `resumed` is `false`, starts completely dormant with zero disk I/O until triggered.
    /// When `resumed` is `true`, seeds the parent transcript and existing `subagents/` at EOF
    /// so prior history is never replayed, and performs a single stat/read of `swarm/members.json`.
    pub(crate) fn new(root_session_id: String, brain_root: PathBuf, resumed: bool) -> Self {
        let valid = is_valid_conversation_id(&root_session_id);
        let mut observer = Self {
            root_session_id,
            brain_root,
            invalid_session: !valid,
            active: false,
            active_cap_logged: false,
            swarm_enabled: false,
            root_log: ConversationLogState::default(),
            active_children: BTreeMap::new(),
            acp_seen_children: HashSet::new(),
            retired: HashMap::new(),
            retired_order: VecDeque::new(),
            pending_reactivations: VecDeque::new(),
            pending_kills: HashSet::new(),
            pending_kill_all_parents: HashSet::new(),
            deferred_idle_ends: HashSet::new(),
            deferred_message_ends: HashSet::new(),
        };
        if valid && resumed {
            observer.seed_on_resume();
        }
        observer
    }

    fn seed_on_resume(&mut self) {
        if let Some(path) = transcript_path(&self.brain_root, &self.root_session_id) {
            self.root_log.tailer.seed_eof(&self.brain_root, &path);
        }
        for child_id in list_subagent_ids(&self.brain_root, &self.root_session_id) {
            self.seed_retired_child(&child_id, None, false);
        }
        if let Some(members_path) = swarm_members_path(&self.brain_root, &self.root_session_id)
            && let Some(raw) =
                read_bounded_file(&self.brain_root, &members_path, MAX_SWARM_MEMBERS_BYTES)
            && let Some(members) = parse_swarm_members(&raw)
            && !members.is_empty()
        {
            self.active = true;
            self.swarm_enabled = true;
            for member in members {
                if member.state != SwarmMemberState::Working {
                    self.seed_retired_child(&member.conversation_id, None, true);
                }
            }
        }
    }

    fn seed_retired_child(&mut self, child_id: &str, parent_id: Option<String>, is_swarm: bool) {
        if !is_valid_conversation_id(child_id) || child_id == self.root_session_id {
            return;
        }
        let mut log = ConversationLogState::default();
        if let Some(path) = transcript_path(&self.brain_root, child_id) {
            log.tailer.seed_eof(&self.brain_root, &path);
        }
        self.insert_retired(
            child_id.to_owned(),
            RetiredCursor {
                parent_id,
                run: 0,
                role: None,
                subagent_type: None,
                prompt: None,
                is_swarm,
                permanently_killed: false,
                retired_awaiting_wrapup: false,
                log,
            },
        );
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active && !self.invalid_session
    }

    #[cfg(test)]
    pub(crate) fn activate(&mut self) {
        if !self.invalid_session {
            self.active = true;
        }
    }

    /// Inspects an ACP tool call from the root session and activates/triggers updates as needed.
    pub(crate) fn note_acp_trigger(&mut self, tool_name: &str, raw_input: Option<&Value>) {
        if self.invalid_session {
            return;
        }
        if TRIGGER_TOOLS.contains(&tool_name) {
            self.active = true;
        }
        if SWARM_TOOLS.contains(&tool_name) {
            self.swarm_enabled = true;
        }
        let Some(input) = raw_input else {
            return;
        };
        if tool_name == "send_message"
            && let Some(recipient) = arg_str(input, &["Recipient", "recipient"])
                .filter(|id| is_valid_conversation_id(id))
        {
            self.pending_reactivations.push_back(recipient.to_owned());
        } else if tool_name == "manage_subagents" {
            let root = self.root_session_id.clone();
            collect_kill_directives(
                input,
                &root,
                &mut self.pending_kills,
                &mut self.pending_kill_all_parents,
            );
        }
    }

    /// Records that a `<childId>:<callId>` ACP frame was observed directly.
    pub(crate) fn note_acp_child_seen(&mut self, child_id: &str) {
        if self.invalid_session || !is_valid_conversation_id(child_id) {
            return;
        }
        self.active = true;
        if child_id != self.root_session_id
            && !self.active_children.contains_key(child_id)
            && !self.retired.contains_key(child_id)
            && self.acp_seen_children.len() < MAX_ACTIVE_CHILDREN
        {
            self.acp_seen_children.insert(child_id.to_owned());
        }
    }

    /// Reads newly appended local `brain/` state and emits normalized deltas.
    ///
    /// Returns immediately with zero disk I/O when dormant.
    pub(crate) fn poll(&mut self, mode: PollMode) -> Vec<BrainDelta> {
        if !self.is_active() {
            return Vec::new();
        }
        let mut deltas = Vec::new();

        // Flush any ACP-initiated reactivations or kills queued since the last poll.
        while let Some(child_id) = self.pending_reactivations.pop_front() {
            self.reactivate_if_retired(&child_id, false, &mut deltas);
        }
        let queued_kills: Vec<String> = self.pending_kills.drain().collect();
        for target in queued_kills {
            self.mark_subtree_outcome(&target, BrainChildOutcome::StoppedByMainAgent);
        }
        let queued_kill_parents: Vec<String> = self.pending_kill_all_parents.drain().collect();
        for parent in queued_kill_parents {
            self.mark_direct_children_stopped(&parent);
        }

        // 1. Poll the root conversation transcript cleanly (including inline retire + wakeup ordering).
        self.poll_root_transcript(&mut deltas);

        // 2. Poll `/swarm/members.json` BEFORE scanning `subagents/` when swarm tools were seen or
        // resumed with a swarm, so swarm members keep their roster names, `"swarm"` type, and
        // background flag without `subagents/<id>.json` overwriting them.
        if self.swarm_enabled {
            self.poll_swarm_members(&mut deltas);
            self.drain_active_children(&mut deltas);
        }

        // 3. Drain already-known active transcripts BEFORE scanning `subagents/` so any
        // `invoke_subagent` prompt logged by a child populates its `pending_launches` before its
        // own grandchildren are discovered, iterating until no new children appear.
        loop {
            let before = self.active_children.len();
            self.drain_active_children(&mut deltas);
            self.scan_subagents_tree(&mut deltas);
            if self.active_children.len() == before {
                break;
            }
        }
        self.drain_active_children(&mut deltas);

        // 4. Bootstrap any ACP-seen child not yet discovered from root/subagents/swarm once its
        // own transcript appears on disk (deferred so parent metadata/tool links take precedence).
        if !self.acp_seen_children.is_empty() {
            let candidates: Vec<String> = self.acp_seen_children.drain().collect();
            let mut bootstrapped = false;
            for child_id in candidates {
                if self.active_children.contains_key(&child_id)
                    || self.retired.contains_key(&child_id)
                {
                    continue;
                }
                if transcript_path(&self.brain_root, &child_id)
                    .is_some_and(|path| is_safe_regular_file(&self.brain_root, &path))
                {
                    bootstrapped |= self.ensure_child_active(
                        child_id,
                        None,
                        ChildMeta::default(),
                        false,
                        false,
                        &mut deltas,
                    );
                } else if mode == PollMode::Live
                    && self.acp_seen_children.len() < MAX_ACTIVE_CHILDREN
                {
                    self.acp_seen_children.insert(child_id);
                }
            }
            if bootstrapped {
                self.drain_active_children(&mut deltas);
            }
        }

        // 5. Finalize ended/killed children and handle Turn end cleanup.
        if mode != PollMode::Live {
            self.root_log.pending_launches.clear();
            self.acp_seen_children.clear();
        }
        self.retire_finished_children(mode, &mut deltas);

        deltas
    }

    fn poll_root_transcript(&mut self, deltas: &mut Vec<BrainDelta>) {
        let Some(path) = transcript_path(&self.brain_root, &self.root_session_id) else {
            return;
        };
        let tail = self.root_log.tailer.read_lines(&self.brain_root, &path);
        if tail.reset {
            self.root_log.reset_step_tracking();
        }
        if tail.file_missing || tail.lines.is_empty() {
            return;
        }
        let root_id = self.root_session_id.clone();
        for line in &tail.lines {
            let Some(entry) = parse_transcript_line(line) else {
                continue;
            };
            self.apply_parent_entry(&root_id, true, &entry, deltas);
        }
    }

    fn apply_parent_entry(
        &mut self,
        parent_conv_id: &str,
        parent_is_root: bool,
        entry: &TranscriptEntry,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let mut orchestration = PendingOrchestration::default();
        match entry {
            TranscriptEntry::PlannerResponse {
                step_index,
                tool_calls,
                ..
            } => {
                let mut enable_swarm = false;
                if let Some(log) = self.log_mut(parent_conv_id, parent_is_root) {
                    for (tool_index, call) in tool_calls.iter().enumerate() {
                        if call.name == "invoke_subagent" {
                            let expected_step_index = step_index
                                .saturating_add(1)
                                .saturating_add(tool_index as u64);
                            log.push_pending_launch(PendingLaunch {
                                step_index: *step_index,
                                expected_step_index,
                                role: arg_str(&call.args, &["Role", "role"]).map(str::to_owned),
                                subagent_type: arg_str(
                                    &call.args,
                                    &["TypeName", "typeName", "type_name"],
                                )
                                .map(str::to_owned),
                                prompt: arg_str(&call.args, &["Prompt", "prompt"])
                                    .map(str::to_owned),
                                provisional_child: None,
                            });
                        } else if call.name == "send_message" {
                            if let Some(recipient) =
                                arg_str(&call.args, &["Recipient", "recipient"])
                                    .filter(|id| is_valid_conversation_id(id))
                            {
                                orchestration.reactivations.push_back(recipient.to_owned());
                            }
                        } else if call.name == "manage_subagents" {
                            let mut kills = HashSet::new();
                            let mut kill_all = HashSet::new();
                            collect_kill_directives(
                                &call.args,
                                parent_conv_id,
                                &mut kills,
                                &mut kill_all,
                            );
                            for target in kills {
                                orchestration
                                    .kills
                                    .push((target, BrainChildOutcome::StoppedByMainAgent));
                            }
                            if kill_all.contains(parent_conv_id) {
                                orchestration.kill_all_parent = Some(parent_conv_id.to_owned());
                            }
                        } else if SWARM_TOOLS.contains(&call.name.as_str()) {
                            enable_swarm = true;
                        }
                    }
                } else {
                    return;
                }
                if enable_swarm {
                    self.swarm_enabled = true;
                }
            }
            TranscriptEntry::Generic {
                step_index,
                content,
                ..
            } => {
                if let Some(child_id) = parse_spawn_conversation_id(content) {
                    let launch = self
                        .log_mut(parent_conv_id, parent_is_root)
                        .and_then(|log| log.take_launch_for_spawn(*step_index));
                    let parent = (!parent_is_root).then(|| parent_conv_id.to_owned());
                    let meta = match launch {
                        Some(launch) => ChildMeta {
                            role: launch.role,
                            subagent_type: launch.subagent_type,
                            prompt: launch.prompt,
                            model: None,
                        },
                        None => ChildMeta::default(),
                    };
                    self.ensure_child_active(child_id, parent, meta, false, true, deltas);
                } else if let Some(log) = self.log_mut(parent_conv_id, parent_is_root) {
                    log.prune_failed_launch(*step_index);
                }
                return;
            }
            TranscriptEntry::SystemMessage {
                sender, content, ..
            } => {
                if let Some(idle_child) = parse_idle_notice(content) {
                    if self
                        .active_children
                        .get(&idle_child)
                        .is_some_and(|child| !child.is_swarm)
                    {
                        // Drain and retire immediately so a subsequent `send_message` in the same
                        // parent transcript cleanly starts run 2 rather than colliding with run 1.
                        if let Some(child) = self.active_children.get_mut(&idle_child) {
                            child.pending_idle_end = true;
                        }
                        self.drain_one_child(&idle_child, deltas);
                        if self
                            .active_children
                            .get(&idle_child)
                            .is_some_and(ActiveChild::ready_to_complete)
                        {
                            self.retire_child(&idle_child, BrainChildOutcome::Completed, deltas);
                        }
                    } else if !self.active_children.contains_key(&idle_child)
                        && !self.retired.contains_key(&idle_child)
                        && self.deferred_idle_ends.len() < MAX_ACTIVE_CHILDREN
                    {
                        self.deferred_idle_ends.insert(idle_child);
                    }
                }
                let (parsed_sender, _) = parse_message_sender_and_body(sender.as_deref(), content);
                if let Some(sender_id) = parsed_sender {
                    if self
                        .active_children
                        .get(&sender_id)
                        .is_some_and(|child| !child.is_swarm)
                    {
                        if let Some(child) = self.active_children.get_mut(&sender_id) {
                            child.pending_message_end = true;
                        }
                        self.drain_one_child(&sender_id, deltas);
                        if self
                            .active_children
                            .get(&sender_id)
                            .is_some_and(ActiveChild::ready_to_complete)
                        {
                            self.retire_child(&sender_id, BrainChildOutcome::Completed, deltas);
                        }
                    } else if sender_id != self.root_session_id
                        && sender_id != parent_conv_id
                        && !self.active_children.contains_key(&sender_id)
                        && !self.retired.contains_key(&sender_id)
                        && self.deferred_message_ends.len() < MAX_ACTIVE_CHILDREN
                    {
                        self.deferred_message_ends
                            .insert((parent_conv_id.to_owned(), sender_id));
                    }
                }
                return;
            }
        }

        for target in orchestration.reactivations {
            self.reactivate_if_retired(&target, false, deltas);
        }
        for (target, outcome) in orchestration.kills {
            self.mark_subtree_outcome(&target, outcome);
        }
        if let Some(parent) = orchestration.kill_all_parent {
            self.mark_direct_children_stopped(&parent);
        }
    }

    fn log_mut(
        &mut self,
        conversation_id: &str,
        is_root: bool,
    ) -> Option<&mut ConversationLogState> {
        if is_root {
            Some(&mut self.root_log)
        } else {
            self.active_children
                .get_mut(conversation_id)
                .map(|child| &mut child.log)
        }
    }

    fn scan_subagents_tree(&mut self, deltas: &mut Vec<BrainDelta>) {
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back((self.root_session_id.clone(), true));
        for active_id in self.active_children.keys() {
            queue.push_back((active_id.clone(), false));
        }

        while let Some((parent_conv_id, is_root)) = queue.pop_front() {
            if !visited.insert(parent_conv_id.clone()) {
                continue;
            }
            let child_ids = list_subagent_ids(&self.brain_root, &parent_conv_id);
            for child_id in child_ids {
                if child_id == self.root_session_id || child_id == parent_conv_id {
                    continue;
                }
                let Some(meta_path) =
                    subagent_meta_path(&self.brain_root, &parent_conv_id, &child_id)
                else {
                    continue;
                };
                let Some(raw) =
                    read_bounded_file(&self.brain_root, &meta_path, MAX_SUBAGENT_META_BYTES)
                else {
                    continue;
                };
                let Some(meta) = parse_subagent_metadata(&raw) else {
                    continue;
                };
                if meta.conversation_id != child_id {
                    continue;
                }

                if self.active_children.contains_key(&child_id) {
                    if let Some(child) = self.active_children.get_mut(&child_id)
                        && !child.is_swarm
                    {
                        let updated_meta = apply_meta_updates(
                            child,
                            meta.role.clone(),
                            meta.type_name.clone(),
                            None,
                            false,
                        );
                        if updated_meta {
                            deltas.push(meta_updated_delta(child));
                        }
                        apply_metadata_state(child, meta.state);
                    }
                    queue.push_back((child_id, false));
                    continue;
                }

                if self.retired.contains_key(&child_id) {
                    continue;
                }

                let provisional = self.log_mut(&parent_conv_id, is_root).and_then(|log| {
                    log.claim_provisional_for_metadata(
                        &child_id,
                        meta.role.as_deref(),
                        meta.type_name.as_deref(),
                        meta.spawn_step_index,
                    )
                });
                let child_meta = match provisional {
                    Some((launch_role, launch_type, prompt)) => ChildMeta {
                        role: meta.role.or(launch_role),
                        subagent_type: meta.type_name.or(launch_type),
                        prompt,
                        model: None,
                    },
                    None => ChildMeta {
                        role: meta.role,
                        subagent_type: meta.type_name,
                        prompt: None,
                        model: None,
                    },
                };
                let parent = (!is_root).then(|| parent_conv_id.clone());
                if self.ensure_child_active(
                    child_id.clone(),
                    parent,
                    child_meta,
                    false,
                    false,
                    deltas,
                ) {
                    if let Some(child) = self.active_children.get_mut(&child_id) {
                        apply_metadata_state(child, meta.state);
                    }
                    queue.push_back((child_id, false));
                }
            }
        }
    }

    fn poll_swarm_members(&mut self, deltas: &mut Vec<BrainDelta>) {
        let Some(path) = swarm_members_path(&self.brain_root, &self.root_session_id) else {
            return;
        };
        let Some(raw) = read_bounded_file(&self.brain_root, &path, MAX_SWARM_MEMBERS_BYTES) else {
            return;
        };
        let Some(members) = parse_swarm_members(&raw) else {
            return;
        };

        let mut seen_ids = HashSet::with_capacity(members.len());
        for member in members {
            let id = member.conversation_id;
            if id == self.root_session_id {
                continue;
            }
            seen_ids.insert(id.clone());
            match member.state {
                SwarmMemberState::Working => {
                    if let Some(child) = self.active_children.get_mut(&id) {
                        let promoted = !child.is_swarm;
                        child.is_swarm = true;
                        let mut changed = apply_meta_updates(
                            child,
                            Some(member.role),
                            Some("swarm".to_owned()),
                            None,
                            false,
                        );
                        if let Some(model) = member.model
                            && child.log.model.as_deref() != Some(model.as_str())
                        {
                            child.log.model = Some(model);
                            changed = true;
                        }
                        if promoted || changed {
                            deltas.push(meta_updated_delta(child));
                        }
                    } else if self.retired.contains_key(&id) {
                        if let Some(cursor) = self.retired.get_mut(&id) {
                            if cursor.permanently_killed {
                                continue;
                            }
                            cursor.role = Some(member.role);
                            cursor.subagent_type = Some("swarm".to_owned());
                            cursor.is_swarm = true;
                            if member.model.is_some() {
                                cursor.log.model = member.model;
                            }
                        }
                        self.reactivate_if_retired(&id, true, deltas);
                    } else {
                        self.ensure_child_active(
                            id,
                            None,
                            ChildMeta {
                                role: Some(member.role),
                                subagent_type: Some("swarm".to_owned()),
                                prompt: None,
                                model: member.model,
                            },
                            true,
                            false,
                            deltas,
                        );
                    }
                }
                SwarmMemberState::Idle => {
                    if let Some(child) = self.active_children.get_mut(&id) {
                        let promoted = !child.is_swarm;
                        child.is_swarm = true;
                        let mut changed = apply_meta_updates(
                            child,
                            Some(member.role),
                            Some("swarm".to_owned()),
                            None,
                            false,
                        );
                        if let Some(model) = member.model
                            && child.log.model.as_deref() != Some(model.as_str())
                        {
                            child.log.model = Some(model);
                            changed = true;
                        }
                        if promoted || changed {
                            deltas.push(meta_updated_delta(child));
                        }
                        self.drain_one_child(&id, deltas);
                        if self
                            .active_children
                            .get(&id)
                            .is_some_and(|child| !child.last_hit_tick_cap)
                        {
                            self.retire_child(&id, BrainChildOutcome::Completed, deltas);
                        }
                    } else if let Some(cursor) = self.retired.get_mut(&id) {
                        if !cursor.permanently_killed {
                            cursor.is_swarm = true;
                            cursor.role = Some(member.role);
                            cursor.subagent_type = Some("swarm".to_owned());
                            if member.model.is_some() {
                                cursor.log.model = member.model;
                            }
                        }
                    } else {
                        // A swarm member spawned and went idle between two polls: emit its run so
                        // the UI still surfaces its transcript before retiring.
                        if self.ensure_child_active(
                            id.clone(),
                            None,
                            ChildMeta {
                                role: Some(member.role),
                                subagent_type: Some("swarm".to_owned()),
                                prompt: None,
                                model: member.model,
                            },
                            true,
                            false,
                            deltas,
                        ) {
                            self.drain_one_child(&id, deltas);
                            if self
                                .active_children
                                .get(&id)
                                .is_some_and(|child| !child.last_hit_tick_cap)
                            {
                                self.retire_child(&id, BrainChildOutcome::Completed, deltas);
                            }
                        }
                    }
                }
                SwarmMemberState::Stopped => {
                    if let Some(child) = self.active_children.get_mut(&id) {
                        child.is_swarm = true;
                        child.pending_outcome = Some(BrainChildOutcome::StoppedByMainAgent);
                    } else if let Some(cursor) = self.retired.get_mut(&id) {
                        cursor.permanently_killed = true;
                    }
                }
            }
        }

        // Any active swarm member absent from a validly parsed members.json was removed/killed.
        let vanished: Vec<String> = self
            .active_children
            .iter()
            .filter(|(id, child)| child.is_swarm && !seen_ids.contains(*id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in vanished {
            if let Some(child) = self.active_children.get_mut(&id) {
                child.pending_outcome = Some(BrainChildOutcome::StoppedByMainAgent);
            }
        }
    }

    fn drain_active_children(&mut self, deltas: &mut Vec<BrainDelta>) {
        let mut drained = HashSet::new();
        loop {
            let pending: Vec<String> = self
                .active_children
                .keys()
                .filter(|id| !drained.contains(*id))
                .cloned()
                .collect();
            if pending.is_empty() {
                break;
            }
            for child_id in pending {
                drained.insert(child_id.clone());
                self.drain_one_child(&child_id, deltas);
            }
        }
    }

    fn drain_one_child(&mut self, child_id: &str, deltas: &mut Vec<BrainDelta>) {
        let Some(path) = transcript_path(&self.brain_root, child_id) else {
            return;
        };
        let (tail, run, parent_id) = {
            let Some(child) = self.active_children.get_mut(child_id) else {
                return;
            };
            let tail = child.log.tailer.read_lines(&self.brain_root, &path);
            if tail.reset {
                child.log.reset_step_tracking();
                child.awaiting_wakeup_boundary = false;
            }
            child.last_hit_tick_cap = tail.hit_tick_cap;
            (
                tail,
                child.run,
                child.parent_conversation(&self.root_session_id).to_owned(),
            )
        };
        if tail.file_missing || tail.lines.is_empty() {
            return;
        }

        for line in &tail.lines {
            let Some(entry) = parse_transcript_line(line) else {
                continue;
            };
            let awaiting_wakeup = self
                .active_children
                .get(child_id)
                .is_some_and(|child| child.awaiting_wakeup_boundary);
            if awaiting_wakeup {
                match &entry {
                    TranscriptEntry::SystemMessage { .. } => {
                        if let Some(child) = self.active_children.get_mut(child_id) {
                            child.awaiting_wakeup_boundary = false;
                        }
                    }
                    _ => continue,
                }
            }
            match &entry {
                TranscriptEntry::PlannerResponse {
                    step_index,
                    status,
                    model,
                    thinking,
                    content,
                    tool_calls,
                } => {
                    let is_done = status
                        .as_deref()
                        .is_some_and(|value| value.eq_ignore_ascii_case("DONE"));
                    let is_explicit_running = status.is_some() && !is_done;
                    {
                        let Some(child) = self.active_children.get_mut(child_id) else {
                            return;
                        };
                        child.log.latest_planner_final = is_done && tool_calls.is_empty();
                        child.log.last_planner_had_tool_calls = !tool_calls.is_empty();
                        child.log.last_planner_running = is_explicit_running;

                        if let Some(model_name) = model
                            && child.log.model.as_deref() != Some(model_name.as_str())
                        {
                            child.log.model = Some(model_name.clone());
                            deltas.push(meta_updated_delta(child));
                        }

                        if let Some(thought) = thinking
                            && !thought.trim().is_empty()
                        {
                            let already_same =
                                child.log.emitted_thinking.get(step_index).is_some_and(
                                    |(prev, prev_done)| prev == thought && *prev_done == is_done,
                                );
                            if !already_same {
                                child
                                    .log
                                    .emitted_thinking
                                    .insert(*step_index, (thought.clone(), is_done));
                                deltas.push(BrainDelta::Reasoning {
                                    child_id: child.id.clone(),
                                    run,
                                    step_index: *step_index,
                                    text: thought.clone(),
                                    running: !is_done,
                                });
                            }
                        }

                        if let Some(message) = content
                            && !message.trim().is_empty()
                            && child.log.emitted_messages.insert(*step_index)
                        {
                            deltas.push(BrainDelta::Message {
                                child_id: child.id.clone(),
                                run,
                                step_index: *step_index,
                                text: message.clone(),
                            });
                        }

                        for (tool_index, call) in tool_calls.iter().enumerate() {
                            if child
                                .log
                                .emitted_tool_calls
                                .insert((*step_index, tool_index))
                            {
                                let expected_result_step = step_index
                                    .saturating_add(1)
                                    .saturating_add(tool_index as u64);
                                child.log.pending_tool_steps.insert(expected_result_step);
                                deltas.push(BrainDelta::ToolCall {
                                    child_id: child.id.clone(),
                                    run,
                                    step_index: *step_index,
                                    tool_index,
                                    expected_result_step,
                                    name: call.name.clone(),
                                    args: call.args.clone(),
                                });
                            }
                        }
                    }

                    // Also inspect tool calls made by this child in case it launched grandchildren.
                    self.apply_parent_entry(child_id, false, &entry, deltas);
                }
                TranscriptEntry::Generic {
                    step_index,
                    status,
                    content,
                } => {
                    {
                        let Some(child) = self.active_children.get_mut(child_id) else {
                            return;
                        };
                        if let Some(step) = step_index {
                            child.log.pending_tool_steps.remove(step);
                            if child.log.emitted_tool_results.insert(*step) {
                                let failed = status.as_deref().is_some_and(|st| {
                                    st.eq_ignore_ascii_case("ERROR")
                                        || st.eq_ignore_ascii_case("FAILED")
                                });
                                deltas.push(BrainDelta::ToolResult {
                                    child_id: child.id.clone(),
                                    run,
                                    step_index: *step,
                                    output: content.clone(),
                                    failed,
                                });
                            }
                        }
                    }
                    self.apply_parent_entry(child_id, false, &entry, deltas);
                }
                TranscriptEntry::SystemMessage {
                    sender, content, ..
                } => {
                    let (parsed_sender, body) =
                        parse_message_sender_and_body(sender.as_deref(), content);
                    if parsed_sender.as_deref() == Some(parent_id.as_str())
                        && let Some(prompt_text) = body
                        && let Some(child) = self.active_children.get_mut(child_id)
                        && child.prompt.is_none()
                    {
                        child.prompt = Some(prompt_text);
                        deltas.push(meta_updated_delta(child));
                    }
                    self.apply_parent_entry(child_id, false, &entry, deltas);
                }
            }
        }
    }

    fn retire_finished_children(&mut self, mode: PollMode, deltas: &mut Vec<BrainDelta>) {
        let candidates: Vec<(String, Option<BrainChildOutcome>, bool)> = self
            .active_children
            .iter()
            .filter_map(|(id, child)| {
                if let Some(outcome) = child.pending_outcome {
                    return Some((id.clone(), Some(outcome), !child.last_hit_tick_cap));
                }
                if child.ready_to_complete() {
                    return Some((id.clone(), Some(BrainChildOutcome::Completed), true));
                }
                if !child.is_swarm && !child.last_hit_tick_cap {
                    match mode {
                        PollMode::Live => {}
                        PollMode::TurnCompleted => {
                            return Some((id.clone(), Some(BrainChildOutcome::Completed), true));
                        }
                        PollMode::TurnAborted => {
                            return Some((id.clone(), None, true));
                        }
                    }
                }
                None
            })
            .collect();

        for (id, outcome, can_retire) in candidates {
            if can_retire {
                // Keep every ended/killed/aborted child in `retired` so `subagents/<id>.json`
                // files left on disk cannot resurrect the child without an explicit wakeup.
                self.archive_child(&id, outcome, deltas);
            }
        }
    }

    fn ensure_child_active(
        &mut self,
        child_id: String,
        parent_id: Option<String>,
        meta: ChildMeta,
        is_swarm: bool,
        authoritative_prompt: bool,
        deltas: &mut Vec<BrainDelta>,
    ) -> bool {
        if !is_valid_conversation_id(&child_id) || child_id == self.root_session_id {
            return false;
        }
        let ChildMeta {
            role,
            subagent_type,
            prompt,
            model,
        } = meta;
        if let Some(existing) = self.active_children.get_mut(&child_id) {
            let mut changed =
                apply_meta_updates(existing, role, subagent_type, prompt, authoritative_prompt);
            if existing.parent_id.is_none() && parent_id.is_some() {
                existing.parent_id = parent_id;
            }
            if is_swarm {
                existing.is_swarm = true;
            }
            if let Some(model_name) = model
                && existing.log.model.as_deref() != Some(model_name.as_str())
            {
                existing.log.model = Some(model_name);
                changed = true;
            }
            if changed {
                deltas.push(meta_updated_delta(existing));
            }
            return true;
        }

        if let Some(mut cursor) = self.remove_retired(&child_id) {
            if cursor.permanently_killed || self.active_children.len() >= MAX_ACTIVE_CHILDREN {
                self.insert_retired(child_id, cursor);
                return false;
            }
            let next_run = cursor.run.saturating_add(1);
            if let Some(value) = role {
                cursor.role = Some(value);
            }
            if let Some(value) = subagent_type {
                cursor.subagent_type = Some(value);
            }
            if let Some(value) = prompt {
                cursor.prompt = Some(value);
            }
            if let Some(value) = model {
                cursor.log.model = Some(value);
            }
            if cursor.parent_id.is_none() {
                cursor.parent_id = parent_id;
            }
            cursor.is_swarm |= is_swarm;
            cursor.log.reset_run_boundary();
            let awaiting_wakeup_boundary = !cursor.is_swarm && cursor.retired_awaiting_wrapup;
            let started = BrainDelta::Started {
                child_id: child_id.clone(),
                parent_id: cursor.parent_id.clone(),
                run: next_run,
                role: cursor.role.clone(),
                subagent_type: cursor.subagent_type.clone(),
                prompt: cursor.prompt.clone(),
                model: cursor.log.model.clone(),
                is_swarm: cursor.is_swarm,
            };
            self.active_children.insert(
                child_id.clone(),
                ActiveChild {
                    id: child_id,
                    parent_id: cursor.parent_id,
                    run: next_run,
                    role: cursor.role,
                    subagent_type: cursor.subagent_type,
                    prompt: cursor.prompt,
                    is_swarm: cursor.is_swarm,
                    log: cursor.log,
                    last_hit_tick_cap: false,
                    awaiting_wakeup_boundary,
                    pending_idle_end: false,
                    pending_message_end: false,
                    pending_outcome: None,
                },
            );
            deltas.push(started);
            return true;
        }

        if self.active_children.len() >= MAX_ACTIVE_CHILDREN {
            if !self.active_cap_logged {
                self.active_cap_logged = true;
                tracing::debug!(
                    conversation_id = %self.root_session_id,
                    cap = MAX_ACTIVE_CHILDREN,
                    "antigravity brain observer reached active child cap"
                );
            }
            return false;
        }

        let pending_idle_end = !is_swarm && self.deferred_idle_ends.remove(&child_id);
        let parent_lookup = parent_id
            .as_deref()
            .unwrap_or(self.root_session_id.as_str());
        let pending_message_end = !is_swarm
            && self
                .deferred_message_ends
                .remove(&(parent_lookup.to_owned(), child_id.clone()));

        let log = ConversationLogState {
            model: model.clone(),
            ..Default::default()
        };
        deltas.push(BrainDelta::Started {
            child_id: child_id.clone(),
            parent_id: parent_id.clone(),
            run: 1,
            role: role.clone(),
            subagent_type: subagent_type.clone(),
            prompt: prompt.clone(),
            model,
            is_swarm,
        });
        self.active_children.insert(
            child_id.clone(),
            ActiveChild {
                id: child_id,
                parent_id,
                run: 1,
                role,
                subagent_type,
                prompt,
                is_swarm,
                log,
                last_hit_tick_cap: false,
                awaiting_wakeup_boundary: false,
                pending_idle_end,
                pending_message_end,
                pending_outcome: None,
            },
        );
        true
    }

    fn reactivate_if_retired(
        &mut self,
        child_id: &str,
        is_swarm: bool,
        deltas: &mut Vec<BrainDelta>,
    ) {
        if !is_swarm
            && self
                .active_children
                .get(child_id)
                .is_some_and(|child| !child.is_swarm && child.pending_message_end)
        {
            self.drain_one_child(child_id, deltas);
            if self.active_children.contains_key(child_id) {
                self.retire_child(child_id, BrainChildOutcome::Completed, deltas);
            }
        }
        if self.active_children.contains_key(child_id) || !self.retired.contains_key(child_id) {
            return;
        }
        let _ = self.ensure_child_active(
            child_id.to_owned(),
            None,
            ChildMeta::default(),
            is_swarm,
            false,
            deltas,
        );
    }

    fn retire_child(
        &mut self,
        child_id: &str,
        outcome: BrainChildOutcome,
        deltas: &mut Vec<BrainDelta>,
    ) {
        self.archive_child(child_id, Some(outcome), deltas);
    }

    fn archive_child(
        &mut self,
        child_id: &str,
        outcome: Option<BrainChildOutcome>,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let Some(child) = self.active_children.remove(child_id) else {
            return;
        };
        if self.active_children.len() < MAX_ACTIVE_CHILDREN {
            self.active_cap_logged = false;
        }
        if let Some(outcome) = outcome {
            deltas.push(BrainDelta::Ended {
                child_id: child.id.clone(),
                run: child.run,
                outcome,
            });
        }
        let retired_awaiting_wrapup = !child.is_swarm
            && (child.log.last_planner_had_tool_calls
                || child.log.last_planner_running
                || !child.log.pending_tool_steps.is_empty());
        self.insert_retired(
            child.id,
            RetiredCursor {
                parent_id: child.parent_id,
                run: child.run,
                role: child.role,
                subagent_type: child.subagent_type,
                prompt: child.prompt,
                is_swarm: child.is_swarm,
                permanently_killed: outcome == Some(BrainChildOutcome::StoppedByMainAgent),
                retired_awaiting_wrapup,
                log: child.log,
            },
        );
    }

    fn insert_retired(&mut self, child_id: String, cursor: RetiredCursor) {
        if let Some(pos) = self.retired_order.iter().position(|id| id == &child_id) {
            self.retired_order.remove(pos);
        }
        self.retired.insert(child_id.clone(), cursor);
        self.retired_order.push_back(child_id);
        while self.retired_order.len() > MAX_RETIRED_CURSORS {
            if let Some(evicted) = self.retired_order.pop_front() {
                self.retired.remove(&evicted);
            }
        }
    }

    fn remove_retired(&mut self, child_id: &str) -> Option<RetiredCursor> {
        let cursor = self.retired.remove(child_id)?;
        if let Some(pos) = self.retired_order.iter().position(|id| id == child_id) {
            self.retired_order.remove(pos);
        }
        Some(cursor)
    }

    fn mark_subtree_outcome(&mut self, target_id: &str, outcome: BrainChildOutcome) {
        let mut to_mark = VecDeque::new();
        to_mark.push_back(target_id.to_owned());
        let mut seen = HashSet::new();
        while let Some(id) = to_mark.pop_front() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(child) = self.active_children.get_mut(&id) {
                child.pending_outcome = Some(outcome);
            }
            for (descendant_id, descendant) in &self.active_children {
                if descendant.parent_id.as_deref() == Some(id.as_str()) {
                    to_mark.push_back(descendant_id.clone());
                }
            }
        }
    }

    fn mark_direct_children_stopped(&mut self, parent_conv_id: &str) {
        let expected_parent = (parent_conv_id != self.root_session_id).then_some(parent_conv_id);
        let direct_targets: Vec<String> = self
            .active_children
            .iter()
            .filter(|(_, child)| !child.is_swarm && child.parent_id.as_deref() == expected_parent)
            .map(|(id, _)| id.clone())
            .collect();
        for target in direct_targets {
            self.mark_subtree_outcome(&target, BrainChildOutcome::StoppedByMainAgent);
        }
    }

    #[cfg(test)]
    pub(crate) fn retired_len(&self) -> usize {
        self.retired.len()
    }

    #[cfg(test)]
    pub(crate) fn active_len(&self) -> usize {
        self.active_children.len()
    }

    #[cfg(test)]
    pub(crate) fn contains_retired(&self, child_id: &str) -> bool {
        self.retired.contains_key(child_id)
    }
}

fn meta_updated_delta(child: &ActiveChild) -> BrainDelta {
    BrainDelta::MetadataUpdated {
        child_id: child.id.clone(),
        run: child.run,
        role: child.role.clone(),
        subagent_type: child.subagent_type.clone(),
        prompt: child.prompt.clone(),
        model: child.log.model.clone(),
        is_swarm: child.is_swarm,
    }
}

fn apply_metadata_state(child: &mut ActiveChild, state: MetadataState) {
    match state {
        MetadataState::Completed => child.pending_idle_end = true,
        MetadataState::Failed => child.pending_outcome = Some(BrainChildOutcome::Failed),
        MetadataState::Stopped => {
            child.pending_outcome = Some(BrainChildOutcome::StoppedByMainAgent);
        }
        MetadataState::Alive | MetadataState::Unknown => {}
    }
}

fn apply_meta_updates(
    child: &mut ActiveChild,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    authoritative_prompt: bool,
) -> bool {
    let mut changed = false;
    if let Some(value) = role
        && child.role.as_deref() != Some(value.as_str())
    {
        child.role = Some(value);
        changed = true;
    }
    if let Some(value) = subagent_type
        && child.subagent_type.as_deref() != Some(value.as_str())
    {
        child.subagent_type = Some(value);
        changed = true;
    }
    if let Some(value) = prompt
        && (child.prompt.is_none()
            || (authoritative_prompt && child.prompt.as_deref() != Some(value.as_str())))
    {
        child.prompt = Some(value);
        changed = true;
    }
    changed
}

fn arg_str<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn collect_kill_directives(
    args: &Value,
    parent_conv_id: &str,
    kills: &mut HashSet<String>,
    kill_all_parents: &mut HashSet<String>,
) {
    let Some(action) = arg_str(args, &["Action", "action"]) else {
        return;
    };
    if action.eq_ignore_ascii_case("kill_all") {
        kill_all_parents.insert(parent_conv_id.to_owned());
        return;
    }
    if !action.eq_ignore_ascii_case("kill") {
        return;
    }
    for key in ["ConversationIds", "conversationIds", "conversation_ids"] {
        if let Some(array) = args.get(key).and_then(Value::as_array) {
            for item in array {
                if let Some(id) = item.as_str().map(str::trim)
                    && is_valid_conversation_id(id)
                {
                    kills.insert(id.to_owned());
                }
            }
        } else if let Some(single) = args.get(key).and_then(Value::as_str).map(str::trim)
            && is_valid_conversation_id(single)
        {
            kills.insert(single.to_owned());
        }
    }
}
