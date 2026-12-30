//! Stateful, bounded observer for Antigravity local `brain/` sub-agent and swarm transcripts.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use serde_json::Value;

use super::codec::{
    ByteTailer, MAX_TICK_READ_BYTES, MetadataState, SwarmMemberState, TranscriptEntry,
    parse_idle_notice, parse_message_sender_and_body, parse_spawn_conversation_id,
    parse_subagent_metadata, parse_swarm_members, parse_transcript_line,
};
use super::paths::{
    CanonicalRoot, FileStat, MAX_SUBAGENT_CANDIDATES_PER_POLL, MAX_SUBAGENT_DIR_ENTRIES_PER_POLL,
    MAX_SUBAGENT_META_BYTES, MAX_SWARM_MEMBERS_BYTES, ReadIfChanged,
    is_safe_regular_file_under_root, is_valid_conversation_id, list_subagent_ids_bounded,
    read_bounded_file_if_changed, read_bounded_file_under_root, subagent_meta_path,
    swarm_members_path, transcript_path,
};

/// Maximum concurrently tracked active sub-agents and swarm members per session.
pub(crate) const MAX_ACTIVE_CHILDREN: usize = 64;
/// Maximum retired child cursors retained in FIFO order for potential wakeups.
pub(crate) const MAX_RETIRED_CURSORS: usize = 256;
/// Maximum unmatched `invoke_subagent` launch labels buffered per parent conversation.
pub(crate) const MAX_PENDING_LAUNCHES_PER_PARENT: usize = 64;
/// Maximum recent reasoning step signatures retained per conversation for deduplication.
const MAX_RETAINED_THINKING_STEPS: usize = 16;
/// Maximum recent step keys retained per deduplication set before advancing the floor watermark.
const MAX_RETAINED_DEDUP_KEYS: usize = 512;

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
        /// Failure reason when the source reports one; `None` until captured.
        detail: Option<String>,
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

#[derive(Debug, Clone)]
struct PendingKill {
    expected_step_index: u64,
    targets: Vec<String>,
    kill_all_parent: Option<String>,
}

#[derive(Debug, Default)]
struct ConversationLogState {
    tailer: ByteTailer,
    buffered_lines: VecDeque<String>,
    pending_launches: VecDeque<PendingLaunch>,
    pending_kills: VecDeque<PendingKill>,
    model: Option<String>,
    has_seen_run_activity: bool,
    latest_planner_final: bool,
    last_planner_had_tool_calls: bool,
    last_planner_running: bool,
    pending_tool_steps: BTreeSet<u64>,
    emitted_tool_calls_floor: Option<(u64, usize)>,
    emitted_tool_calls: BTreeSet<(u64, usize)>,
    emitted_tool_results_floor: Option<u64>,
    emitted_tool_results: BTreeSet<u64>,
    emitted_messages_floor: Option<u64>,
    emitted_messages: BTreeSet<u64>,
    /// Bounded `(fnv1a_64_hash, byte_len, is_done)` signatures keyed by `step_index`.
    emitted_thinking: BTreeMap<u64, (u64, usize, bool)>,
}

impl ConversationLogState {
    fn reset_step_tracking(&mut self) {
        self.buffered_lines.clear();
        self.pending_launches.clear();
        self.pending_kills.clear();
        self.has_seen_run_activity = false;
        self.latest_planner_final = false;
        self.last_planner_had_tool_calls = false;
        self.last_planner_running = false;
        self.pending_tool_steps.clear();
        self.emitted_tool_calls_floor = None;
        self.emitted_tool_calls.clear();
        self.emitted_tool_results_floor = None;
        self.emitted_tool_results.clear();
        self.emitted_messages_floor = None;
        self.emitted_messages.clear();
        self.emitted_thinking.clear();
    }

    fn record_emitted_message(&mut self, step: u64) -> bool {
        if self
            .emitted_messages_floor
            .is_some_and(|floor| step <= floor)
        {
            return false;
        }
        if !self.emitted_messages.insert(step) {
            return false;
        }
        while self.emitted_messages.len() > MAX_RETAINED_DEDUP_KEYS {
            if let Some(oldest) = self.emitted_messages.pop_first() {
                self.emitted_messages_floor = Some(
                    self.emitted_messages_floor
                        .map_or(oldest, |floor| floor.max(oldest)),
                );
            }
        }
        true
    }

    fn record_emitted_tool_call(&mut self, key: (u64, usize)) -> bool {
        if self
            .emitted_tool_calls_floor
            .is_some_and(|floor| key <= floor)
        {
            return false;
        }
        if !self.emitted_tool_calls.insert(key) {
            return false;
        }
        while self.emitted_tool_calls.len() > MAX_RETAINED_DEDUP_KEYS {
            if let Some(oldest) = self.emitted_tool_calls.pop_first() {
                self.emitted_tool_calls_floor = Some(
                    self.emitted_tool_calls_floor
                        .map_or(oldest, |floor| floor.max(oldest)),
                );
            }
        }
        true
    }

    fn record_emitted_tool_result(&mut self, step: u64) -> bool {
        if self
            .emitted_tool_results_floor
            .is_some_and(|floor| step <= floor)
        {
            return false;
        }
        if !self.emitted_tool_results.insert(step) {
            return false;
        }
        while self.emitted_tool_results.len() > MAX_RETAINED_DEDUP_KEYS {
            if let Some(oldest) = self.emitted_tool_results.pop_first() {
                self.emitted_tool_results_floor = Some(
                    self.emitted_tool_results_floor
                        .map_or(oldest, |floor| floor.max(oldest)),
                );
            }
        }
        true
    }

    fn reset_run_boundary(&mut self) {
        self.has_seen_run_activity = false;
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

    fn push_pending_kill(&mut self, kill: PendingKill) {
        while self.pending_kills.len() >= MAX_PENDING_LAUNCHES_PER_PARENT {
            self.pending_kills.pop_front();
        }
        self.pending_kills.push_back(kill);
    }

    fn has_pending_kill_at(&self, step_index: Option<u64>) -> bool {
        let Some(step) = step_index else {
            return false;
        };
        self.pending_kills
            .iter()
            .any(|kill| kill.expected_step_index == step)
    }

    fn take_pending_kill(&mut self, step_index: Option<u64>) -> Option<PendingKill> {
        let step = step_index?;
        let pos = self
            .pending_kills
            .iter()
            .position(|kill| kill.expected_step_index == step)?;
        self.pending_kills.remove(pos)
    }

    fn record_thinking_signature(&mut self, step_index: u64, signature: (u64, usize, bool)) {
        self.emitted_thinking.insert(step_index, signature);
        while self.emitted_thinking.len() > MAX_RETAINED_THINKING_STEPS {
            self.emitted_thinking.pop_first();
        }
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
    spawn_step_index: Option<u64>,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    is_swarm: bool,
    log: ConversationLogState,
    last_hit_tick_cap: bool,
    /// True once `drain_one_child` has executed for this child during the current poll tick.
    drained_in_current_poll: bool,
    /// True once the current run encountered the next run's parent wake `SYSTEM_MESSAGE` and
    /// pushed it back into `buffered_lines`, allowing run 1 to retire even if the read was capped.
    reached_run_boundary: bool,
    awaiting_wakeup_boundary: bool,
    /// True once metadata has confirmed this run is alive (always true for run 1; requires an
    /// `ALIVE` observation or changed/distinct terminal metadata on resumed runs).
    metadata_confirmed_alive: bool,
    /// Metadata state, content fingerprint, and terminal outcome from the previous run, used to
    /// distinguish stale terminal metadata from a fresh failure/completion on a resumed run.
    previous_run_outcome: Option<BrainChildOutcome>,
    stale_metadata_fingerprint: Option<(u64, usize)>,
    last_metadata_fingerprint: Option<(u64, usize)>,
    last_metadata_stat: Option<FileStat>,
    pending_idle_end: bool,
    pending_message_end: bool,
    /// True when a `send_message` wakeup arrived while run 1 still had capped unread output.
    pending_wakeup_after_retire: bool,
    pending_outcome: Option<BrainChildOutcome>,
}

impl ActiveChild {
    fn parent_conversation<'a>(&'a self, root_session_id: &'a str) -> &'a str {
        self.parent_id.as_deref().unwrap_or(root_session_id)
    }

    fn ready_to_complete(&self) -> bool {
        if self.reached_run_boundary {
            return true;
        }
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
    spawn_step_index: Option<u64>,
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    is_swarm: bool,
    permanently_killed: bool,
    retired_awaiting_wrapup: bool,
    last_outcome: Option<BrainChildOutcome>,
    last_metadata_fingerprint: Option<(u64, usize)>,
    log: ConversationLogState,
}

#[derive(Debug, Default)]
struct ChildMeta {
    role: Option<String>,
    subagent_type: Option<String>,
    prompt: Option<String>,
    model: Option<String>,
    spawn_step_index: Option<u64>,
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
    swarm_members_stat: Option<FileStat>,
    root_log: ConversationLogState,
    root_hit_tick_cap: bool,
    active_children: BTreeMap<String, ActiveChild>,
    acp_seen_children: HashSet<String>,
    retired: HashMap<String, RetiredCursor>,
    retired_order: VecDeque<String>,
    /// EOF-seeded tailers for swarm members that were already working at session resume.
    resumed_working_tailers: HashMap<String, ByteTailer>,
    /// Parent conversation IDs that have evicted at least one retired cursor past `MAX_RETIRED_CURSORS`.
    evicted_parents: HashSet<String>,
    /// Parent conversation IDs that evicted a retired cursor without a known `spawn_step_index`.
    evicted_unstepped_parents: HashSet<String>,
    /// Highest `spawn_step_index` seen on an evicted cursor per parent conversation ID.
    evicted_spawn_watermark: HashMap<String, u64>,
    /// Persistent round-robin directory offset per parent for bounded `subagents/` discovery.
    subagent_scan_offsets: HashMap<String, usize>,
    /// Cached `subagents/` directory stat per parent to skip `read_dir` when unchanged.
    subagent_dir_stats: HashMap<String, FileStat>,
    pending_reactivations: VecDeque<String>,
    pending_kills: HashSet<String>,
    pending_kill_all_parents: HashSet<String>,
    deferred_idle_ends: HashSet<String>,
    deferred_message_ends: HashSet<(String, String)>,
}

#[derive(Clone, Copy)]
enum ParentLog<'a> {
    Root(&'a str),
    Child(&'a str),
}

impl<'a> ParentLog<'a> {
    fn conv_id(self) -> &'a str {
        match self {
            Self::Root(id) | Self::Child(id) => id,
        }
    }

    fn is_root(self) -> bool {
        matches!(self, Self::Root(_))
    }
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
            swarm_members_stat: None,
            root_log: ConversationLogState::default(),
            root_hit_tick_cap: false,
            active_children: BTreeMap::new(),
            acp_seen_children: HashSet::new(),
            retired: HashMap::new(),
            retired_order: VecDeque::new(),
            resumed_working_tailers: HashMap::new(),
            evicted_parents: HashSet::new(),
            evicted_unstepped_parents: HashSet::new(),
            evicted_spawn_watermark: HashMap::new(),
            subagent_scan_offsets: HashMap::new(),
            subagent_dir_stats: HashMap::new(),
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
        let Some(root) = CanonicalRoot::resolve(&self.brain_root) else {
            return;
        };
        if let Some(path) = transcript_path(&self.brain_root, &self.root_session_id) {
            self.root_log.tailer.seed_eof(&root, &path);
        }
        // Bound startup seeding to `MAX_RETIRED_CURSORS` so session resume never opens an
        // unbounded historical directory; if more entries exist on disk, mark the root parent as
        // having unstepped historical entries so stale completed metadata cannot replay later.
        let scan = list_subagent_ids_bounded(
            &root,
            &self.root_session_id,
            0,
            MAX_RETIRED_CURSORS,
            MAX_RETIRED_CURSORS,
            None,
            |_| false,
        );
        for child_id in scan.ids {
            self.seed_retired_child(&root, &child_id, None, false);
        }
        if scan.next_offset != 0 {
            self.evicted_parents.insert(self.root_session_id.clone());
            self.evicted_unstepped_parents
                .insert(self.root_session_id.clone());
        } else if let Some(stat) = scan.stat {
            self.subagent_dir_stats
                .insert(self.root_session_id.clone(), stat);
        }
        if let Some(members_path) = swarm_members_path(&self.brain_root, &self.root_session_id)
            && let Some(raw) =
                read_bounded_file_under_root(&root, &members_path, MAX_SWARM_MEMBERS_BYTES)
            && let Some(members) = parse_swarm_members(&raw)
            && !members.is_empty()
        {
            self.active = true;
            self.swarm_enabled = true;
            for member in members {
                if member.state != SwarmMemberState::Working {
                    self.seed_retired_child(&root, &member.conversation_id, None, true);
                } else if is_valid_conversation_id(&member.conversation_id)
                    && member.conversation_id != self.root_session_id
                    && !self.retired.contains_key(&member.conversation_id)
                    && self.resumed_working_tailers.len() < MAX_ACTIVE_CHILDREN
                {
                    let mut tailer = ByteTailer::default();
                    if let Some(path) = transcript_path(&self.brain_root, &member.conversation_id) {
                        tailer.seed_eof(&root, &path);
                    }
                    self.resumed_working_tailers
                        .insert(member.conversation_id, tailer);
                }
            }
        }
    }

    fn seed_retired_child(
        &mut self,
        root: &CanonicalRoot,
        child_id: &str,
        parent_id: Option<String>,
        is_swarm: bool,
    ) {
        if !is_valid_conversation_id(child_id) || child_id == self.root_session_id {
            return;
        }
        let mut log = ConversationLogState::default();
        if let Some(path) = transcript_path(&self.brain_root, child_id) {
            log.tailer.seed_eof(root, &path);
        }
        self.insert_retired(
            child_id.to_owned(),
            RetiredCursor {
                parent_id,
                run: 0,
                spawn_step_index: None,
                role: None,
                subagent_type: None,
                prompt: None,
                is_swarm,
                permanently_killed: false,
                retired_awaiting_wrapup: false,
                last_outcome: None,
                last_metadata_fingerprint: None,
                log,
            },
        );
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active && !self.invalid_session
    }

    /// Returns true when foreground (non-swarm) transcripts or root orchestration still have
    /// unread or buffered output that should finish draining before `TurnEnded`.
    pub(crate) fn has_pending_foreground_work(&self) -> bool {
        if !self.is_active() {
            return false;
        }
        if self.root_hit_tick_cap
            || !self.root_log.buffered_lines.is_empty()
            || !self.pending_reactivations.is_empty()
            || !self.subagent_scan_offsets.is_empty()
        {
            return true;
        }
        self.active_children.values().any(|child| {
            !child.is_swarm
                && (child.last_hit_tick_cap
                    || !child.log.buffered_lines.is_empty()
                    || child.pending_wakeup_after_retire)
        })
    }

    #[cfg(test)]
    pub(crate) fn activate(&mut self) {
        if !self.invalid_session {
            self.active = true;
        }
    }

    /// Inspects an ACP tool call from the root session and activates/triggers updates as needed.
    ///
    /// Stop directives from `manage_subagents` are not applied here because the harness may still
    /// reject or fail the call; call [`Self::note_acp_kill_confirmed`] once ACP confirms success.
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
        }
    }

    /// Queues confirmed stop directives once an ACP `manage_subagents` call has completed.
    pub(crate) fn note_acp_kill_confirmed(&mut self, raw_input: &Value) {
        if self.invalid_session {
            return;
        }
        self.active = true;
        let root = self.root_session_id.clone();
        collect_kill_directives(
            raw_input,
            &root,
            &mut self.pending_kills,
            &mut self.pending_kill_all_parents,
        );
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
    #[cfg(test)]
    pub(crate) fn poll(&mut self, mode: PollMode) -> Vec<BrainDelta> {
        self.poll_with_delta_limit(mode, usize::MAX)
    }

    /// Reads newly appended local `brain/` state, stopping before exceeding `max_deltas` so
    /// callers can enforce bounded pending-event queues without advancing past unread output.
    pub(crate) fn poll_with_delta_limit(
        &mut self,
        mode: PollMode,
        max_deltas: usize,
    ) -> Vec<BrainDelta> {
        if !self.is_active() || max_deltas == 0 {
            return Vec::new();
        }
        for child in self.active_children.values_mut() {
            child.drained_in_current_poll = false;
        }
        let canonical_root = CanonicalRoot::resolve(&self.brain_root);
        let root = canonical_root.as_ref();
        let mut deltas = Vec::new();
        let mut budgets: HashMap<String, usize> = HashMap::new();

        // Flush any ACP-initiated reactivations or confirmed kills queued since the last poll.
        while deltas.len() < max_deltas {
            let Some(child_id) = self.pending_reactivations.pop_front() else {
                break;
            };
            self.reactivate_if_retired(
                root,
                &child_id,
                false,
                &mut budgets,
                max_deltas,
                &mut deltas,
            );
        }
        let queued_kills: Vec<String> = self.pending_kills.drain().collect();
        let queued_kill_parents: Vec<String> = self.pending_kill_all_parents.drain().collect();
        // If ACP confirmed `kill_all` before the first scan discovered existing children on disk,
        // discover them first so `kill_all` covers already-existing children without touching any
        // launches parsed later from the root transcript.
        if !queued_kill_parents.is_empty() && deltas.len() < max_deltas {
            self.scan_subagents_tree(root, max_deltas, &mut deltas);
        }
        for target in &queued_kills {
            self.mark_subtree_outcome(target, BrainChildOutcome::StoppedByMainAgent);
        }
        for parent in &queued_kill_parents {
            self.mark_direct_children_stopped(parent);
        }

        // 1. Poll the root conversation transcript cleanly (including inline retire + wakeup ordering).
        self.poll_root_transcript(root, &mut budgets, max_deltas, &mut deltas);

        // 2. Poll `/swarm/members.json` BEFORE scanning `subagents/` when swarm tools were seen or
        // resumed with a swarm, so swarm members keep their roster names, `"swarm"` type, and
        // background flag without `subagents/<id>.json` overwriting them.
        if self.swarm_enabled && deltas.len() < max_deltas {
            self.poll_swarm_members(root, &mut budgets, max_deltas, &mut deltas);
        }

        // 3. Drain already-known active transcripts BEFORE scanning `subagents/` so any
        // `invoke_subagent` prompt logged by a child populates its `pending_launches` before its
        // own grandchildren are discovered, iterating until no new children appear.
        while deltas.len() < max_deltas {
            let before = self.active_children.len();
            self.drain_active_children(root, &mut budgets, max_deltas, &mut deltas);
            if deltas.len() >= max_deltas {
                break;
            }
            self.scan_subagents_tree(root, max_deltas, &mut deltas);
            if self.active_children.len() == before {
                break;
            }
        }

        // 4. Bootstrap any ACP-seen child not yet discovered from root/subagents/swarm once its
        // own transcript appears on disk (deferred so parent metadata/tool links take precedence).
        if !self.acp_seen_children.is_empty() && deltas.len() < max_deltas {
            let candidates: Vec<String> = self.acp_seen_children.drain().collect();
            let mut bootstrapped = false;
            for child_id in candidates {
                if deltas.len() >= max_deltas {
                    if self.acp_seen_children.len() < MAX_ACTIVE_CHILDREN {
                        self.acp_seen_children.insert(child_id);
                    }
                    continue;
                }
                if self.active_children.contains_key(&child_id)
                    || self.retired.contains_key(&child_id)
                {
                    continue;
                }
                if let Some(root) = root
                    && transcript_path(&self.brain_root, &child_id)
                        .is_some_and(|path| is_safe_regular_file_under_root(root, &path))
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
            if bootstrapped && deltas.len() < max_deltas {
                self.drain_active_children(root, &mut budgets, max_deltas, &mut deltas);
            }
        }

        // Re-apply targeted confirmed kills after discovery so a kill confirmed before a child's
        // first scan still stops that child and its subtree in the same poll.
        for target in &queued_kills {
            self.mark_subtree_outcome(target, BrainChildOutcome::StoppedByMainAgent);
        }

        // 5. Finalize ended/killed children and handle Turn end cleanup.
        if mode != PollMode::Live && !self.has_pending_foreground_work() {
            self.root_log.pending_launches.clear();
            self.root_log.pending_kills.clear();
            self.acp_seen_children.clear();
        }
        self.retire_finished_children(mode, max_deltas, &mut deltas);

        // If retiring a capped run 1 released a deferred `send_message` wakeup, open run 2 now
        // (and drain it within the remaining budget) so the wake is never dropped.
        if mode != PollMode::TurnAborted
            && !self.pending_reactivations.is_empty()
            && deltas.len() < max_deltas
        {
            while deltas.len() < max_deltas {
                let Some(child_id) = self.pending_reactivations.pop_front() else {
                    break;
                };
                self.reactivate_if_retired(
                    root,
                    &child_id,
                    false,
                    &mut budgets,
                    max_deltas,
                    &mut deltas,
                );
            }
            if deltas.len() < max_deltas {
                self.drain_active_children(root, &mut budgets, max_deltas, &mut deltas);
            }
            self.retire_finished_children(mode, max_deltas, &mut deltas);
        }

        deltas
    }

    fn poll_root_transcript(
        &mut self,
        root: Option<&CanonicalRoot>,
        budgets: &mut HashMap<String, usize>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let Some(path) = transcript_path(&self.brain_root, &self.root_session_id) else {
            return;
        };
        let root_id = self.root_session_id.clone();
        let mut attempted_disk_read = false;
        loop {
            if deltas.len() >= max_deltas {
                self.root_hit_tick_cap = true;
                break;
            }
            if self.root_log.buffered_lines.is_empty() {
                if attempted_disk_read {
                    break;
                }
                attempted_disk_read = true;
                let Some(root) = root else {
                    break;
                };
                let budget = remaining_budget(budgets, &root_id);
                let (tail, bytes_read) = self
                    .root_log
                    .tailer
                    .read_lines_budgeted(root, &path, budget);
                consume_budget(budgets, &root_id, bytes_read);
                if tail.reset {
                    self.root_log.reset_step_tracking();
                }
                self.root_hit_tick_cap = tail.hit_tick_cap;
                if tail.file_missing || tail.lines.is_empty() {
                    break;
                }
                self.root_log.buffered_lines.extend(tail.lines);
            }
            let Some(line) = self.root_log.buffered_lines.pop_front() else {
                break;
            };
            let Some(entry) = parse_transcript_line(&line) else {
                continue;
            };
            self.apply_parent_entry(
                root,
                ParentLog::Root(&root_id),
                &entry,
                budgets,
                max_deltas,
                deltas,
            );
        }
    }

    fn apply_parent_entry(
        &mut self,
        root: Option<&CanonicalRoot>,
        parent: ParentLog<'_>,
        entry: &TranscriptEntry,
        budgets: &mut HashMap<String, usize>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let (parent_conv_id, parent_is_root) = (parent.conv_id(), parent.is_root());
        let mut reactivations = VecDeque::new();
        match entry {
            TranscriptEntry::PlannerResponse {
                step_index,
                tool_calls,
                ..
            } => {
                let mut enable_swarm = false;
                if let Some(log) = self.log_mut(parent_conv_id, parent_is_root) {
                    for (tool_index, call) in tool_calls.iter().enumerate() {
                        let expected_step_index = step_index
                            .saturating_add(1)
                            .saturating_add(tool_index as u64);
                        if call.name == "invoke_subagent" {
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
                                reactivations.push_back(recipient.to_owned());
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
                            if !kills.is_empty() || kill_all.contains(parent_conv_id) {
                                log.push_pending_kill(PendingKill {
                                    expected_step_index,
                                    targets: kills.into_iter().collect(),
                                    kill_all_parent: kill_all
                                        .contains(parent_conv_id)
                                        .then(|| parent_conv_id.to_owned()),
                                });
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
                status,
                content,
            } => {
                let has_pending_kill = self
                    .log_mut(parent_conv_id, parent_is_root)
                    .is_some_and(|log| log.has_pending_kill_at(*step_index));
                if has_pending_kill {
                    match classify_generic_status(status.as_deref()) {
                        GenericStatus::TerminalFailure => {
                            let _ = self
                                .log_mut(parent_conv_id, parent_is_root)
                                .and_then(|log| log.take_pending_kill(*step_index));
                        }
                        GenericStatus::TerminalSuccess => {
                            if let Some(pending_kill) = self
                                .log_mut(parent_conv_id, parent_is_root)
                                .and_then(|log| log.take_pending_kill(*step_index))
                            {
                                for target in pending_kill.targets {
                                    self.mark_subtree_outcome(
                                        &target,
                                        BrainChildOutcome::StoppedByMainAgent,
                                    );
                                }
                                if let Some(parent) = pending_kill.kill_all_parent {
                                    self.mark_direct_children_stopped(&parent);
                                }
                            }
                        }
                        GenericStatus::NonTerminal => {}
                    }
                    return;
                }
                if let Some(child_id) = parse_spawn_conversation_id(content) {
                    let launch = self
                        .log_mut(parent_conv_id, parent_is_root)
                        .and_then(|log| log.take_launch_for_spawn(*step_index));
                    let parent = (!parent_is_root).then(|| parent_conv_id.to_owned());
                    let spawn_step_index = launch
                        .as_ref()
                        .map(|item| item.expected_step_index)
                        .or(*step_index);
                    let meta = match launch {
                        Some(launch) => ChildMeta {
                            role: launch.role,
                            subagent_type: launch.subagent_type,
                            prompt: launch.prompt,
                            model: None,
                            spawn_step_index,
                        },
                        None => ChildMeta {
                            spawn_step_index,
                            ..Default::default()
                        },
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
                        self.drain_one_child(root, &idle_child, budgets, max_deltas, deltas);
                        if let Some(outcome) = self
                            .active_children
                            .get(&idle_child)
                            .filter(|child| child.ready_to_complete())
                            .map(inline_retire_outcome)
                        {
                            self.retire_child(&idle_child, outcome, deltas);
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
                        self.drain_one_child(root, &sender_id, budgets, max_deltas, deltas);
                        if let Some(outcome) = self
                            .active_children
                            .get(&sender_id)
                            .filter(|child| child.ready_to_complete())
                            .map(inline_retire_outcome)
                        {
                            self.retire_child(&sender_id, outcome, deltas);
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

        for target in reactivations {
            self.reactivate_if_retired(root, &target, false, budgets, max_deltas, deltas);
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

    fn scan_subagents_tree(
        &mut self,
        root: Option<&CanonicalRoot>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let Some(root) = root else {
            return;
        };
        // 1. Refresh metadata for already-active non-swarm children directly so status updates
        // are never delayed behind a large historical `subagents/` directory prefix.
        let active_checks: Vec<(String, String, Option<FileStat>)> = self
            .active_children
            .iter()
            .filter(|(_, child)| !child.is_swarm)
            .map(|(id, child)| {
                (
                    id.clone(),
                    child.parent_conversation(&self.root_session_id).to_owned(),
                    child.last_metadata_stat,
                )
            })
            .collect();
        for (child_id, parent_conv_id, cached_stat) in active_checks {
            let Some(meta_path) = subagent_meta_path(&self.brain_root, &parent_conv_id, &child_id)
            else {
                continue;
            };
            let (raw, next_stat) = match read_bounded_file_if_changed(
                root,
                &meta_path,
                MAX_SUBAGENT_META_BYTES,
                cached_stat,
            ) {
                ReadIfChanged::Unchanged => continue,
                ReadIfChanged::Missing => {
                    if let Some(child) = self.active_children.get_mut(&child_id) {
                        child.last_metadata_stat = None;
                    }
                    continue;
                }
                ReadIfChanged::Changed { content, stat } => (content, stat),
            };
            let fp = metadata_fingerprint(&raw);
            let Some(meta) = parse_subagent_metadata(&raw) else {
                continue;
            };
            if meta.conversation_id != child_id {
                continue;
            }
            if let Some(child) = self.active_children.get_mut(&child_id)
                && !child.is_swarm
            {
                child.last_metadata_stat = next_stat;
                if child.spawn_step_index.is_none() {
                    child.spawn_step_index = meta.spawn_step_index;
                }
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
                apply_metadata_state(child, meta.state, fp);
            }
        }

        // 2. Discover unseen children across the root and active sub-agents under a bounded
        // per-parent directory budget, keeping scan progress across polls.
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back((self.root_session_id.clone(), true));
        for active_id in self.active_children.keys() {
            queue.push_back((active_id.clone(), false));
        }

        while let Some((parent_conv_id, is_root)) = queue.pop_front() {
            if deltas.len() >= max_deltas {
                break;
            }
            if !visited.insert(parent_conv_id.clone()) {
                continue;
            }
            let skip_offset = self
                .subagent_scan_offsets
                .get(&parent_conv_id)
                .copied()
                .unwrap_or(0);
            let cached_dir_stat = if skip_offset == 0 {
                self.subagent_dir_stats.get(&parent_conv_id).copied()
            } else {
                None
            };
            let scan = list_subagent_ids_bounded(
                root,
                &parent_conv_id,
                skip_offset,
                MAX_SUBAGENT_DIR_ENTRIES_PER_POLL,
                MAX_SUBAGENT_CANDIDATES_PER_POLL,
                cached_dir_stat,
                |id| {
                    id == self.root_session_id
                        || id == parent_conv_id
                        || self.active_children.contains_key(id)
                        || self.retired.contains_key(id)
                },
            );
            if scan.next_offset == 0 {
                self.subagent_scan_offsets.remove(&parent_conv_id);
            } else {
                self.subagent_scan_offsets
                    .insert(parent_conv_id.clone(), scan.next_offset);
                self.subagent_dir_stats.remove(&parent_conv_id);
            }

            let mut can_cache_dir = skip_offset == 0 && scan.next_offset == 0;
            for child_id in scan.ids {
                if deltas.len() >= max_deltas {
                    can_cache_dir = false;
                    break;
                }
                let Some(meta_path) =
                    subagent_meta_path(&self.brain_root, &parent_conv_id, &child_id)
                else {
                    continue;
                };
                let ReadIfChanged::Changed {
                    content: raw,
                    stat: meta_stat,
                } = read_bounded_file_if_changed(root, &meta_path, MAX_SUBAGENT_META_BYTES, None)
                else {
                    can_cache_dir = false;
                    continue;
                };
                let fp = metadata_fingerprint(&raw);
                let Some(meta) = parse_subagent_metadata(&raw) else {
                    can_cache_dir = false;
                    continue;
                };
                if meta.conversation_id != child_id {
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
                // Scope historical eviction filtering strictly to parents that evicted a cursor.
                // Parents with a known watermark admit any strictly newer child (even if already
                // terminal); parents that evicted unstepped cursors require an `ALIVE` newer step
                // or a fresh `PendingLaunch`.
                if self.evicted_parents.contains(&parent_conv_id) && provisional.is_none() {
                    let newer_than_watermark = meta.spawn_step_index.is_some_and(|step| {
                        self.evicted_spawn_watermark
                            .get(&parent_conv_id)
                            .is_none_or(|&wm| step > wm)
                    });
                    let admissible = if self.evicted_unstepped_parents.contains(&parent_conv_id) {
                        meta.state == MetadataState::Alive && newer_than_watermark
                    } else {
                        newer_than_watermark
                    };
                    if !admissible {
                        continue;
                    }
                }
                let child_meta = match provisional {
                    Some((launch_role, launch_type, prompt)) => ChildMeta {
                        role: meta.role.or(launch_role),
                        subagent_type: meta.type_name.or(launch_type),
                        prompt,
                        model: None,
                        spawn_step_index: meta.spawn_step_index,
                    },
                    None => ChildMeta {
                        role: meta.role,
                        subagent_type: meta.type_name,
                        prompt: None,
                        model: None,
                        spawn_step_index: meta.spawn_step_index,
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
                        child.last_metadata_stat = meta_stat;
                        apply_metadata_state(child, meta.state, fp);
                    }
                    queue.push_back((child_id, false));
                } else {
                    can_cache_dir = false;
                }
            }
            if can_cache_dir {
                if scan.stat != cached_dir_stat {
                    if let Some(stat) = scan.stat {
                        self.subagent_dir_stats.insert(parent_conv_id.clone(), stat);
                    } else {
                        self.subagent_dir_stats.remove(&parent_conv_id);
                    }
                }
            } else {
                self.subagent_dir_stats.remove(&parent_conv_id);
            }
        }

        let root_id = &self.root_session_id;
        let active = &self.active_children;
        self.subagent_scan_offsets
            .retain(|parent_id, _| parent_id == root_id || active.contains_key(parent_id));
        self.subagent_dir_stats
            .retain(|parent_id, _| parent_id == root_id || active.contains_key(parent_id));
    }

    fn poll_swarm_members(
        &mut self,
        root: Option<&CanonicalRoot>,
        budgets: &mut HashMap<String, usize>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let Some(root) = root else {
            return;
        };
        let Some(path) = swarm_members_path(&self.brain_root, &self.root_session_id) else {
            return;
        };
        let (raw, next_stat) = match read_bounded_file_if_changed(
            root,
            &path,
            MAX_SWARM_MEMBERS_BYTES,
            self.swarm_members_stat,
        ) {
            ReadIfChanged::Unchanged => return,
            ReadIfChanged::Missing => {
                self.swarm_members_stat = None;
                return;
            }
            ReadIfChanged::Changed { content, stat } => (content, stat),
        };
        let Some(members) = parse_swarm_members(&raw) else {
            self.swarm_members_stat = None;
            return;
        };

        let mut can_cache = true;
        let mut seen_ids = HashSet::with_capacity(members.len());
        for member in members {
            let id = member.conversation_id;
            if id == self.root_session_id {
                continue;
            }
            seen_ids.insert(id.clone());
            if deltas.len() >= max_deltas {
                can_cache = false;
                continue;
            }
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
                        self.reactivate_if_retired(
                            Some(root),
                            &id,
                            true,
                            budgets,
                            max_deltas,
                            deltas,
                        );
                    } else {
                        self.ensure_child_active(
                            id,
                            None,
                            ChildMeta {
                                role: Some(member.role),
                                subagent_type: Some("swarm".to_owned()),
                                prompt: None,
                                model: member.model,
                                spawn_step_index: None,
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
                        self.drain_one_child(Some(root), &id, budgets, max_deltas, deltas);
                        if let Some(outcome) = self
                            .active_children
                            .get(&id)
                            .filter(|child| !child.last_hit_tick_cap)
                            .map(inline_retire_outcome)
                        {
                            self.retire_child(&id, outcome, deltas);
                        } else if self.active_children.contains_key(&id) {
                            can_cache = false;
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
                                spawn_step_index: None,
                            },
                            true,
                            false,
                            deltas,
                        ) {
                            self.drain_one_child(Some(root), &id, budgets, max_deltas, deltas);
                            if let Some(outcome) = self
                                .active_children
                                .get(&id)
                                .filter(|child| !child.last_hit_tick_cap)
                                .map(inline_retire_outcome)
                            {
                                self.retire_child(&id, outcome, deltas);
                            } else if self.active_children.contains_key(&id) {
                                can_cache = false;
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
        self.swarm_members_stat = can_cache.then_some(next_stat).flatten();
    }

    fn drain_active_children(
        &mut self,
        root: Option<&CanonicalRoot>,
        budgets: &mut HashMap<String, usize>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let mut drained: HashMap<String, u32> = HashMap::new();
        loop {
            if deltas.len() >= max_deltas {
                break;
            }
            let pending: Vec<(String, u32)> = self
                .active_children
                .iter()
                .filter(|(id, child)| {
                    !child.drained_in_current_poll && drained.get(id.as_str()) != Some(&child.run)
                })
                .map(|(id, child)| (id.clone(), child.run))
                .collect();
            if pending.is_empty() {
                break;
            }
            for (child_id, run) in pending {
                if deltas.len() >= max_deltas {
                    break;
                }
                drained.insert(child_id.clone(), run);
                self.drain_one_child(root, &child_id, budgets, max_deltas, deltas);
            }
        }
    }

    fn drain_one_child(
        &mut self,
        root: Option<&CanonicalRoot>,
        child_id: &str,
        budgets: &mut HashMap<String, usize>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        let Some(path) = transcript_path(&self.brain_root, child_id) else {
            return;
        };
        let (run, parent_id) = {
            let Some(child) = self.active_children.get(child_id) else {
                return;
            };
            (
                child.run,
                child.parent_conversation(&self.root_session_id).to_owned(),
            )
        };

        let mut attempted_disk_read = false;
        loop {
            if deltas.len() >= max_deltas {
                if let Some(child) = self.active_children.get_mut(child_id) {
                    child.last_hit_tick_cap = true;
                }
                break;
            }
            let next_line = {
                let Some(child) = self.active_children.get_mut(child_id) else {
                    return;
                };
                if child.log.buffered_lines.is_empty() {
                    if attempted_disk_read {
                        break;
                    }
                    attempted_disk_read = true;
                    let Some(root) = root else {
                        child.drained_in_current_poll = true;
                        break;
                    };
                    let budget = remaining_budget(budgets, child_id);
                    let (tail, bytes_read) =
                        child.log.tailer.read_lines_budgeted(root, &path, budget);
                    consume_budget(budgets, child_id, bytes_read);
                    if tail.reset {
                        child.log.reset_step_tracking();
                        child.awaiting_wakeup_boundary = false;
                        child.reached_run_boundary = false;
                    }
                    child.last_hit_tick_cap = tail.hit_tick_cap;
                    child.drained_in_current_poll = true;
                    if tail.file_missing || tail.lines.is_empty() {
                        break;
                    }
                    child.log.buffered_lines.extend(tail.lines);
                } else {
                    child.drained_in_current_poll = true;
                }
                child.log.buffered_lines.pop_front()
            };
            let Some(line) = next_line else {
                break;
            };
            let Some(entry) = parse_transcript_line(&line) else {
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
            } else if let TranscriptEntry::SystemMessage {
                sender, content, ..
            } = &entry
            {
                let (parsed_sender, _) = parse_message_sender_and_body(sender.as_deref(), content);
                let hit_next_wake_boundary = parsed_sender.as_deref() == Some(parent_id.as_str())
                    && parse_idle_notice(content).is_none()
                    && self.active_children.get(child_id).is_some_and(|child| {
                        !child.is_swarm
                            && (child.pending_idle_end || child.pending_message_end)
                            && child.log.has_seen_run_activity
                    });
                if hit_next_wake_boundary {
                    if let Some(child) = self.active_children.get_mut(child_id) {
                        child.log.buffered_lines.push_front(line);
                        child.reached_run_boundary = true;
                    }
                    break;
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
                        child.log.has_seen_run_activity = true;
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
                            let signature = (fnv1a_64(thought.as_bytes()), thought.len(), is_done);
                            let already_same = child
                                .log
                                .emitted_thinking
                                .get(step_index)
                                .is_some_and(|prev| *prev == signature);
                            if !already_same {
                                child.log.record_thinking_signature(*step_index, signature);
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
                            && child.log.record_emitted_message(*step_index)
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
                                .record_emitted_tool_call((*step_index, tool_index))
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
                    self.apply_parent_entry(
                        root,
                        ParentLog::Child(child_id),
                        &entry,
                        budgets,
                        max_deltas,
                        deltas,
                    );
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
                        child.log.has_seen_run_activity = true;
                        let generic_status = classify_generic_status(status.as_deref());
                        let is_terminal = matches!(
                            generic_status,
                            GenericStatus::TerminalSuccess | GenericStatus::TerminalFailure
                        );
                        if is_terminal && let Some(step) = step_index {
                            child.log.pending_tool_steps.remove(step);
                            if child.log.record_emitted_tool_result(*step) {
                                let failed = generic_status == GenericStatus::TerminalFailure;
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
                    self.apply_parent_entry(
                        root,
                        ParentLog::Child(child_id),
                        &entry,
                        budgets,
                        max_deltas,
                        deltas,
                    );
                }
                TranscriptEntry::SystemMessage {
                    sender, content, ..
                } => {
                    let (parsed_sender, body) =
                        parse_message_sender_and_body(sender.as_deref(), content);
                    if parsed_sender.as_deref() == Some(parent_id.as_str())
                        && let Some(child) = self.active_children.get_mut(child_id)
                    {
                        child.log.has_seen_run_activity = true;
                        if let Some(prompt_text) = body
                            && child.prompt.is_none()
                        {
                            child.prompt = Some(prompt_text);
                            deltas.push(meta_updated_delta(child));
                        }
                    }
                    self.apply_parent_entry(
                        root,
                        ParentLog::Child(child_id),
                        &entry,
                        budgets,
                        max_deltas,
                        deltas,
                    );
                }
            }
        }
    }

    fn retire_finished_children(
        &mut self,
        mode: PollMode,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        if deltas.len() >= max_deltas {
            return;
        }
        let candidates: Vec<(String, Option<BrainChildOutcome>, bool)> = self
            .active_children
            .iter()
            .filter_map(|(id, child)| {
                let finished_reading = child.reached_run_boundary
                    || (child.drained_in_current_poll && !child.last_hit_tick_cap);
                if let Some(outcome) = child.pending_outcome {
                    return Some((id.clone(), Some(outcome), finished_reading));
                }
                if finished_reading && child.ready_to_complete() {
                    return Some((id.clone(), Some(BrainChildOutcome::Completed), true));
                }
                if !child.is_swarm && finished_reading {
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
            if deltas.len() >= max_deltas {
                break;
            }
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
            spawn_step_index,
        } = meta;
        if let Some(existing) = self.active_children.get_mut(&child_id) {
            let mut changed =
                apply_meta_updates(existing, role, subagent_type, prompt, authoritative_prompt);
            if existing.parent_id.is_none() && parent_id.is_some() {
                existing.parent_id = parent_id;
            }
            if existing.spawn_step_index.is_none() {
                existing.spawn_step_index = spawn_step_index;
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
            if cursor.spawn_step_index.is_none() {
                cursor.spawn_step_index = spawn_step_index;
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
                    spawn_step_index: cursor.spawn_step_index,
                    role: cursor.role,
                    subagent_type: cursor.subagent_type,
                    prompt: cursor.prompt,
                    is_swarm: cursor.is_swarm,
                    log: cursor.log,
                    last_hit_tick_cap: false,
                    drained_in_current_poll: false,
                    reached_run_boundary: false,
                    awaiting_wakeup_boundary,
                    metadata_confirmed_alive: false,
                    previous_run_outcome: cursor.last_outcome,
                    stale_metadata_fingerprint: cursor.last_metadata_fingerprint,
                    last_metadata_fingerprint: cursor.last_metadata_fingerprint,
                    last_metadata_stat: None,
                    pending_idle_end: false,
                    pending_message_end: false,
                    pending_wakeup_after_retire: false,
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

        let mut log = ConversationLogState {
            model: model.clone(),
            ..Default::default()
        };
        if let Some(seeded_tailer) = self.resumed_working_tailers.remove(&child_id) {
            log.tailer = seeded_tailer;
        }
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
                spawn_step_index,
                role,
                subagent_type,
                prompt,
                is_swarm,
                log,
                last_hit_tick_cap: false,
                drained_in_current_poll: false,
                reached_run_boundary: false,
                awaiting_wakeup_boundary: false,
                metadata_confirmed_alive: true,
                previous_run_outcome: None,
                stale_metadata_fingerprint: None,
                last_metadata_fingerprint: None,
                last_metadata_stat: None,
                pending_idle_end,
                pending_message_end,
                pending_wakeup_after_retire: false,
                pending_outcome: None,
            },
        );
        true
    }

    fn reactivate_if_retired(
        &mut self,
        root: Option<&CanonicalRoot>,
        child_id: &str,
        is_swarm: bool,
        budgets: &mut HashMap<String, usize>,
        max_deltas: usize,
        deltas: &mut Vec<BrainDelta>,
    ) {
        if !is_swarm
            && self.active_children.get(child_id).is_some_and(|child| {
                !child.is_swarm
                    && (child.pending_idle_end
                        || child.pending_message_end
                        || child.last_hit_tick_cap)
            })
        {
            self.drain_one_child(root, child_id, budgets, max_deltas, deltas);
            if let Some(outcome) = self
                .active_children
                .get(child_id)
                .filter(|child| {
                    child.ready_to_complete()
                        || (child.pending_message_end && !child.last_hit_tick_cap)
                })
                .map(inline_retire_outcome)
            {
                self.retire_child(child_id, outcome, deltas);
            } else if let Some(child) = self.active_children.get_mut(child_id) {
                // Run 1 still has unread output beyond the shared tick budget; keep the wake
                // pending so run 2 opens once run 1 finishes draining and retires.
                child.pending_wakeup_after_retire = true;
                return;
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
                detail: None,
            });
        }
        let wake_after_retire = child.pending_wakeup_after_retire
            && outcome == Some(BrainChildOutcome::Completed)
            && !child.is_swarm;
        let retired_id = child.id.clone();
        let retired_awaiting_wrapup = !child.is_swarm
            && !child.reached_run_boundary
            && (child.log.last_planner_had_tool_calls
                || child.log.last_planner_running
                || !child.log.pending_tool_steps.is_empty());
        self.insert_retired(
            child.id,
            RetiredCursor {
                parent_id: child.parent_id,
                run: child.run,
                spawn_step_index: child.spawn_step_index,
                role: child.role,
                subagent_type: child.subagent_type,
                prompt: child.prompt,
                is_swarm: child.is_swarm,
                permanently_killed: outcome == Some(BrainChildOutcome::StoppedByMainAgent),
                retired_awaiting_wrapup,
                last_outcome: outcome,
                last_metadata_fingerprint: child.last_metadata_fingerprint,
                log: child.log,
            },
        );
        if wake_after_retire
            && !self
                .pending_reactivations
                .iter()
                .any(|id| id == &retired_id)
        {
            self.pending_reactivations.push_back(retired_id);
        }
    }

    fn insert_retired(&mut self, child_id: String, cursor: RetiredCursor) {
        if let Some(pos) = self.retired_order.iter().position(|id| id == &child_id) {
            self.retired_order.remove(pos);
        }
        self.retired.insert(child_id.clone(), cursor);
        self.retired_order.push_back(child_id);
        while self.retired_order.len() > MAX_RETIRED_CURSORS {
            if let Some(evicted) = self.retired_order.pop_front()
                && let Some(evicted_cursor) = self.retired.remove(&evicted)
            {
                let parent = evicted_cursor
                    .parent_id
                    .unwrap_or_else(|| self.root_session_id.clone());
                self.evicted_parents.insert(parent.clone());
                if let Some(step) = evicted_cursor.spawn_step_index {
                    let entry = self.evicted_spawn_watermark.entry(parent).or_insert(step);
                    if step > *entry {
                        *entry = step;
                    }
                } else {
                    self.evicted_unstepped_parents.insert(parent);
                }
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
    #[cfg(test)]
    pub(crate) fn thinking_entries_for(&self, child_id: &str) -> Option<usize> {
        self.active_children
            .get(child_id)
            .map(|child| child.log.emitted_thinking.len())
            .or_else(|| {
                self.retired
                    .get(child_id)
                    .map(|cursor| cursor.log.emitted_thinking.len())
            })
    }

    #[cfg(test)]
    pub(crate) fn dedup_set_lens_for(&self, child_id: &str) -> Option<(usize, usize, usize)> {
        self.active_children
            .get(child_id)
            .map(|child| {
                (
                    child.log.emitted_messages.len(),
                    child.log.emitted_tool_calls.len(),
                    child.log.emitted_tool_results.len(),
                )
            })
            .or_else(|| {
                self.retired.get(child_id).map(|cursor| {
                    (
                        cursor.log.emitted_messages.len(),
                        cursor.log.emitted_tool_calls.len(),
                        cursor.log.emitted_tool_results.len(),
                    )
                })
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenericStatus {
    TerminalSuccess,
    TerminalFailure,
    NonTerminal,
}

fn classify_generic_status(status: Option<&str>) -> GenericStatus {
    let Some(st) = status else {
        return GenericStatus::NonTerminal;
    };
    if st.eq_ignore_ascii_case("DONE")
        || st.eq_ignore_ascii_case("COMPLETED")
        || st.eq_ignore_ascii_case("SUCCESS")
        || st.eq_ignore_ascii_case("SUCCEEDED")
    {
        GenericStatus::TerminalSuccess
    } else if st.eq_ignore_ascii_case("ERROR")
        || st.eq_ignore_ascii_case("FAILED")
        || st.eq_ignore_ascii_case("CANCELLED")
        || st.eq_ignore_ascii_case("CANCELED")
        || st.eq_ignore_ascii_case("REJECTED")
    {
        GenericStatus::TerminalFailure
    } else {
        GenericStatus::NonTerminal
    }
}

fn inline_retire_outcome(child: &ActiveChild) -> BrainChildOutcome {
    child
        .pending_outcome
        .unwrap_or(BrainChildOutcome::Completed)
}

fn remaining_budget(budgets: &HashMap<String, usize>, conversation_id: &str) -> usize {
    budgets
        .get(conversation_id)
        .copied()
        .unwrap_or(MAX_TICK_READ_BYTES)
}

fn consume_budget(budgets: &mut HashMap<String, usize>, conversation_id: &str, bytes_read: usize) {
    let entry = budgets
        .entry(conversation_id.to_owned())
        .or_insert(MAX_TICK_READ_BYTES);
    *entry = entry.saturating_sub(bytes_read);
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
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

fn metadata_fingerprint(raw: &str) -> (u64, usize) {
    (fnv1a_64(raw.as_bytes()), raw.len())
}

fn apply_metadata_state(child: &mut ActiveChild, state: MetadataState, fp: (u64, usize)) {
    let metadata_changed = child
        .stale_metadata_fingerprint
        .is_some_and(|prev_fp| prev_fp != fp);
    child.last_metadata_fingerprint = Some(fp);
    match state {
        MetadataState::Alive => {
            child.metadata_confirmed_alive = true;
        }
        MetadataState::Completed => {
            let fresh_completion = child.metadata_confirmed_alive
                || metadata_changed
                || matches!(child.previous_run_outcome, Some(BrainChildOutcome::Failed));
            if fresh_completion {
                child.pending_idle_end = true;
            }
        }
        MetadataState::Failed => {
            let fresh_failure = child.metadata_confirmed_alive
                || metadata_changed
                || matches!(
                    child.previous_run_outcome,
                    Some(BrainChildOutcome::Completed)
                );
            if fresh_failure {
                child.pending_outcome = Some(BrainChildOutcome::Failed);
            }
        }
        MetadataState::Stopped => {
            child.pending_outcome = Some(BrainChildOutcome::StoppedByMainAgent);
        }
        MetadataState::Unknown => {}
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
