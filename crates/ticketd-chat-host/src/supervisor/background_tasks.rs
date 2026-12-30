//! Background tasks of one Chat: the harness's non-agent work (a shell command, a monitor,
//! a backgrounded MCP call, a workflow, a long-running process) beside a turn.
//!
//! The Chat's history keeps the records (core owns run ordering and bounded output); this
//! side keeps only what the supervisor needs to act on: which tasks run now and who they
//! belong to, who asked each to stop (so its end is worded right), and which ones a
//! snapshot stopped listing. The runtime starts with the store's retained run IDs and
//! applies the same run rules to incoming frames without a Workspace checkout.
//!
//! Logging is by count and kind only: never a title, a command or output.
use std::collections::HashSet;
use std::time::Duration;

use ticketd_core::{
    BACKGROUND_TASK_OUTPUT_LIMIT, BackgroundTaskKind, BackgroundTaskState, BackgroundTaskStopper,
    ChatBackgroundTask, ChatObservation,
};
use tokio::time::{Instant, timeout, timeout_at};

use super::{HARNESS_CALL_TIMEOUT, Supervisor, TEXT_CHECKPOINT_INTERVAL};
use crate::host::{CLOSE_TIMEOUT, HostError};
use crate::{
    BackgroundTaskEnd, BackgroundTaskOutcome, BackgroundTaskOutputDelta, BackgroundTaskProgress,
    BackgroundTaskStart, BackgroundTaskStopper as HostStopper, BackgroundTaskUpdate,
    BackgroundTasksSnapshot, NativeBackgroundTaskId, NativeSubAgentId, Refusal,
    StopBackgroundTaskOutcome, StopBackgroundTaskRequest, StopReason,
};

/// How long a task that a snapshot stopped listing waits for its own end to arrive. The
/// harness reports a task leaving the list and its outcome as separate frames, in either
/// order; settling inside the same batch would replace the real outcome.
pub(super) const SNAPSHOT_GRACE: Duration = Duration::from_secs(3);

/// Pending task output (text bytes) past which it is written without waiting for the
/// checkpoint. JSON escaping can multiply text several times over, and a batch must stay far
/// under the journal's 32 MiB.
const PENDING_OUTPUT_FLUSH_BYTES: usize = 2 * 1024 * 1024;

/// Fixed-capacity UTF-8 tail buffer that avoids O(N) front drains on every push.
#[derive(Debug, Default)]
pub(super) struct BoundedTail {
    buf: String,
    start: usize,
}

impl BoundedTail {
    fn from_bounded(text: String, limit: usize) -> (Self, u64) {
        let mut tail = Self {
            buf: text,
            start: 0,
        };
        let dropped = tail.trim(limit);
        (tail, dropped)
    }

    fn push_str(&mut self, text: &str, limit: usize) -> u64 {
        self.buf.push_str(text);
        self.trim(limit)
    }

    fn trim(&mut self, limit: usize) -> u64 {
        let live = self.buf.len() - self.start;
        if live <= limit {
            return 0;
        }
        let old_start = self.start;
        let mut new_start = self.buf.len() - limit;
        while !self.buf.is_char_boundary(new_start) {
            new_start += 1;
        }
        let dropped = (new_start - old_start) as u64;
        self.start = new_start;
        if self.start >= limit {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        dropped
    }

    pub(super) fn len(&self) -> usize {
        self.buf.len() - self.start
    }

    fn into_string(mut self) -> String {
        if self.start > 0 {
            self.buf.drain(..self.start);
        }
        self.buf
    }
}

/// Who asked the harness to stop a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskStop {
    /// The person (one task, Stop on the Chat, Stop on its sub-agent).
    Person,
    /// ticketd closing the harness for this reason.
    Ticketd(&'static str),
}

/// A task that runs now.
#[derive(Debug, Clone)]
pub(super) struct LiveTask {
    pub kind: BackgroundTaskKind,
    pub owner: Option<String>,
    /// The run the harness last reported, so a late end of an older run is not this task's.
    pub run: Option<String>,
    pub stop: Option<TaskStop>,
    /// Since when the harness's snapshots no longer list it.
    pub missing_since: Option<Instant>,
    /// The harness never answered the last request to stop it: the mark stays (its end
    /// is still ticketd's ask) but a new Stop may ask again.
    pub stop_unanswered: bool,
}

/// The words after "From ticketd:" in the note the next message carries.
pub(crate) fn lost_background_tasks_text(titles: &[String]) -> String {
    let (these, were, are) = if titles.len() == 1 {
        ("this background task", "was", "is")
    } else {
        ("these background tasks", "were", "are")
    };
    format!(
        "From ticketd: {these} {were} running when ticketd quit and {are} not running now: {}.",
        titles.join(", ")
    )
}

/// What a lost task is called in the note: its title, else its command, else its kind.
pub(crate) fn task_label(task: &ChatBackgroundTask) -> String {
    let named = |text: &Option<String>| {
        text.as_deref()
            .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|text| !text.is_empty())
            .map(|text| {
                if text.chars().count() > 120 {
                    format!("{}…", text.chars().take(120).collect::<String>())
                } else {
                    text
                }
            })
    };
    named(&task.title)
        .or_else(|| named(&task.command))
        .unwrap_or_else(|| {
            match task.kind {
                BackgroundTaskKind::Command => "a shell command",
                BackgroundTaskKind::Monitor => "a monitor",
                BackgroundTaskKind::McpTask => "an MCP task",
                BackgroundTaskKind::Workflow => "a workflow",
                BackgroundTaskKind::Daemon => "a long-running process",
                BackgroundTaskKind::Other => "a background task",
            }
            .to_owned()
        })
}

/// Asks the harness to stop each task; those it refuses (or that cannot be sent) are
/// reported back so they take back their mark. Unanswered ones keep it: they may stop.
pub(super) async fn ask_task_stops(
    handle: &std::sync::Arc<dyn crate::HarnessRuntime>,
    generation: crate::RuntimeGeneration,
    done: &tokio::sync::mpsc::UnboundedSender<super::Done>,
    requests: Vec<StopBackgroundTaskRequest>,
) {
    let mut refused = Vec::new();
    let deadline = Instant::now() + CLOSE_TIMEOUT;
    for request in requests {
        let native = request.task.0.clone();
        if matches!(
            timeout_at(deadline, handle.stop_background_task(request)).await,
            Ok(StopBackgroundTaskOutcome::Refused { .. } | StopBackgroundTaskOutcome::NotSent(_))
        ) {
            refused.push(native);
        }
    }
    if !refused.is_empty() {
        let _ = done.send(super::Done::TaskStopsRefused {
            generation,
            tasks: refused,
        });
    }
}

impl Supervisor {
    fn task_tool_id(run: &str, item: &crate::NativeItemId) -> String {
        format!("{run}:{}", item.0)
    }

    pub(super) fn task_started(&mut self, start: BackgroundTaskStart, run: &str) {
        let native = start.task.0.clone();
        let turn_id = self.active.as_ref().map(|active| active.turn_id.clone());
        let owner = start.owner.map(|owner| owner.0);
        self.task_ends_before_start.remove(&native);
        let announced_run = start.run.clone();
        self.record(vec![ChatObservation::BackgroundTaskStarted {
            native_id: native.clone(),
            run_id: start.run,
            kind: start.kind,
            owner: owner.clone(),
            tool_id: start.tool.map(|item| Self::task_tool_id(run, &item)),
            turn_id,
            title: start.title.or_else(|| start.command.clone()),
            command: start.command,
            output_file: start.output_file,
        }]);
        let run_state = self.task_runs.entry(native.clone()).or_default();
        let previous_run = run_state.run_id().map(str::to_owned);
        if !run_state.start(announced_run) {
            return;
        }
        let current_run = run_state.run_id().map(str::to_owned);
        let task = self
            .background_tasks
            .entry(native.clone())
            .or_insert_with(|| LiveTask {
                kind: start.kind,
                owner: owner.clone(),
                run: current_run.clone(),
                stop: None,
                missing_since: None,
                stop_unanswered: false,
            });
        if previous_run.is_some() && previous_run != current_run {
            task.stop = None;
            task.stop_unanswered = false;
            task.owner = owner.clone();
        } else if task.owner.is_none() {
            task.owner = owner.clone();
        }
        task.kind = start.kind;
        task.run = current_run;
        task.missing_since = None;
        // A task that appears while the person's Stop is under way (a turn's end promotes
        // what it left running) is asked to stop too.
        if self.stop.is_some() && !self.closing {
            let requests = self.stop_requests_for(None, TaskStop::Person);
            if !requests.is_empty()
                && let Some(runtime) = &self.runtime
            {
                let (handle, generation, done) = (
                    runtime.handle.clone(),
                    runtime.generation,
                    self.done.clone(),
                );
                tokio::spawn(async move {
                    ask_task_stops(&handle, generation, &done, requests).await;
                });
            }
        }
        tracing::debug!(chat_id = %self.chat_id, running = self.background_tasks.len(), "background task started");
    }

    pub(super) fn task_updated(&mut self, update: BackgroundTaskUpdate, run: &str) {
        let native = update.task.0;
        self.learn_task_run(&native, update.run.as_deref());
        self.record(vec![ChatObservation::BackgroundTaskUpdated {
            native_id: native,
            run_id: update.run,
            title: update.title,
            summary: update.summary,
            tool_id: update.tool.map(|item| Self::task_tool_id(run, &item)),
            output_file: update.output_file,
        }]);
    }

    pub(super) fn task_progress(&mut self, progress: BackgroundTaskProgress) {
        // Token and tool counts have no record; a summary does.
        if progress.summary.is_none() {
            return;
        }
        self.learn_task_run(&progress.task.0, progress.run.as_deref());
        self.record(vec![ChatObservation::BackgroundTaskUpdated {
            native_id: progress.task.0,
            run_id: progress.run,
            title: None,
            summary: progress.summary,
            tool_id: None,
            output_file: None,
        }]);
    }

    fn learn_task_run(&mut self, native: &str, run: Option<&str>) {
        if let Some(known) = self.task_runs.get_mut(native) {
            known.observe_run(run);
            if let Some(task) = self.background_tasks.get_mut(native)
                && task.run.is_none()
            {
                task.run = known.run_id().map(str::to_owned);
            }
        }
    }

    /// Output is kept in order and written in batches (with the streamed text's
    /// checkpoint), not row by row. Returns `false` when purely buffered below the
    /// immediate-flush threshold so the supervisor loop can skip `pump`/`publish`.
    pub(super) fn task_output(&mut self, delta: BackgroundTaskOutputDelta) -> bool {
        if delta.text.is_empty() {
            return false;
        }
        if self.task_output.is_empty() {
            self.pending_task_output_bytes = 0;
        }
        let native = delta.task.0;
        // Whatever one task would not keep is not worth holding here either; the count of
        // what was dropped goes along, so the total stays right.
        match self
            .task_output
            .last_mut()
            .filter(|(task, run, _, _)| *task == native && *run == delta.run)
        {
            Some((_, _, text, dropped)) => {
                let old_len = text.len();
                let cut = text.push_str(&delta.text, BACKGROUND_TASK_OUTPUT_LIMIT);
                *dropped += cut;
                self.pending_task_output_bytes =
                    self.pending_task_output_bytes.saturating_sub(old_len) + text.len();
            }
            None => {
                let (tail, dropped) =
                    BoundedTail::from_bounded(delta.text, BACKGROUND_TASK_OUTPUT_LIMIT);
                self.pending_task_output_bytes += tail.len();
                self.task_output.push((native, delta.run, tail, dropped));
            }
        }
        // Different tasks never merge, so the whole buffer is bounded too: past this, it
        // is written at the next turn of the loop rather than at the checkpoint, long
        // before one batch could near the journal's limit.
        if self.pending_task_output_bytes >= PENDING_OUTPUT_FLUSH_BYTES {
            self.checkpoint_at = Some(Instant::now());
            true
        } else {
            self.checkpoint_at
                .get_or_insert(Instant::now() + TEXT_CHECKPOINT_INTERVAL);
            false
        }
    }

    /// Output waiting to be written, as observations, in order.
    pub(super) fn drain_task_output(&mut self) -> Vec<ChatObservation> {
        self.pending_task_output_bytes = 0;
        self.task_output
            .drain(..)
            .map(
                |(native_id, run_id, text, dropped_bytes)| ChatObservation::BackgroundTaskOutput {
                    native_id,
                    run_id,
                    text: text.into_string(),
                    dropped_bytes,
                },
            )
            .collect()
    }

    pub(super) fn task_ended(&mut self, end: BackgroundTaskEnd) {
        let native = end.task.0;
        let end_run = end.run.clone();
        let attributed = self
            .background_tasks
            .get(&native)
            .and_then(|task| task.stop);
        let (state, stopped_by, stop_reason) = match end.outcome {
            BackgroundTaskOutcome::Completed => (BackgroundTaskState::Completed, None, None),
            BackgroundTaskOutcome::Failed => (BackgroundTaskState::Failed, None, None),
            // ticketd asked: the harness's "stopped" is that stop, whoever it names.
            BackgroundTaskOutcome::Stopped(by) => match attributed {
                Some(TaskStop::Person) => (
                    BackgroundTaskState::Stopped,
                    Some(BackgroundTaskStopper::Person),
                    None,
                ),
                Some(TaskStop::Ticketd(reason)) => (
                    BackgroundTaskState::Stopped,
                    Some(BackgroundTaskStopper::Ticketd),
                    Some(reason.to_owned()),
                ),
                None => (
                    BackgroundTaskState::Stopped,
                    Some(match by {
                        HostStopper::Person => BackgroundTaskStopper::Person,
                        HostStopper::MainAgent => BackgroundTaskStopper::MainAgent,
                        HostStopper::Harness => BackgroundTaskStopper::Harness,
                    }),
                    None,
                ),
            },
        };
        self.record(vec![ChatObservation::BackgroundTaskEnded {
            native_id: native.clone(),
            run_id: end.run,
            state,
            stopped_by,
            stop_reason,
            summary: end.summary,
            detail: end.detail,
            exit_code: end.exit_code,
            output_file: end.output_file,
        }]);
        // The store drops the end of a run that is no longer the latest; so does this side.
        let settled = self.background_tasks.get(&native).map_or_else(
            || Some(end_run.clone()),
            |task| {
                (end_run.is_none() || task.run.is_none() || task.run == end_run)
                    .then(|| task.run.clone().or_else(|| end_run.clone()))
            },
        );
        if let Some(run) = settled {
            self.background_tasks.remove(&native);
            // Until the end is written, a list taken before it still names the task.
            if let Some(known) = self.task_runs.get_mut(&native) {
                known.end(run);
            } else {
                self.task_ends_before_start.insert(native, run);
            }
        }
    }

    /// The harness's full list of what runs now. It adds what was never told, and starts
    /// the clock on what it no longer lists; that is settled by [`Self::settle_stale_tasks`]
    /// only after the grace window, so a trailing end keeps its outcome.
    pub(super) fn task_snapshot(&mut self, snapshot: BackgroundTasksSnapshot, run: &str) {
        let listed: HashSet<String> = snapshot
            .running
            .iter()
            .map(|start| start.task.0.clone())
            .collect();
        for start in snapshot.running {
            if self.background_tasks.contains_key(&start.task.0) {
                if let Some(task) = self.background_tasks.get_mut(&start.task.0) {
                    task.missing_since = None;
                }
            } else if !self
                .task_runs
                .get(&start.task.0)
                .is_some_and(|stored| stored.ignores_snapshot(start.run.as_deref()))
                && !self
                    .task_ends_before_start
                    .get(&start.task.0)
                    .is_some_and(|ended| {
                        start
                            .run
                            .as_ref()
                            .is_none_or(|run| ended.as_ref() == Some(run))
                    })
            {
                self.task_started(start, run);
            }
        }
        let now = Instant::now();
        for (native, task) in &mut self.background_tasks {
            if listed.contains(native) {
                task.missing_since = None;
            } else {
                task.missing_since.get_or_insert(now);
            }
        }
    }

    /// When the earliest unlisted task is due to be settled.
    pub(super) fn stale_tasks_due(&self) -> Option<Instant> {
        self.background_tasks
            .values()
            .filter_map(|task| task.missing_since)
            .map(|since| since + SNAPSHOT_GRACE)
            .min()
    }

    /// Tasks unlisted for the whole grace window ended without the harness saying how:
    /// recorded completed, the likeliest and least alarming reading.
    pub(super) fn settle_stale_tasks(&mut self, now: Instant) {
        let mut stale: Vec<String> = self
            .background_tasks
            .iter()
            .filter(|(_, task)| {
                task.missing_since
                    .is_some_and(|since| since + SNAPSHOT_GRACE <= now)
            })
            .map(|(native, _)| native.clone())
            .collect();
        stale.sort();
        for native in stale {
            self.record(vec![ChatObservation::BackgroundTaskEnded {
                native_id: native.clone(),
                run_id: None,
                state: BackgroundTaskState::Completed,
                stopped_by: None,
                stop_reason: None,
                summary: None,
                detail: None,
                exit_code: None,
                output_file: None,
            }]);
            // Settled whether or not the store took it: it must not be settled again.
            self.background_tasks.remove(&native);
            self.task_runs.entry(native).or_default().end(None);
        }
    }

    // ------------------------------------------------------------------
    // Stop
    // ------------------------------------------------------------------

    fn harness_stops_tasks(&self) -> bool {
        self.adapter
            .as_ref()
            .is_some_and(|adapter| adapter.harness().background_tasks.stop)
    }

    /// Running tasks the harness can be asked to stop that nobody asked yet, with their
    /// owner: all of them, or only those under `owners`.
    fn stoppable_tasks(&self, owners: Option<&HashSet<String>>) -> Vec<(String, Option<String>)> {
        if !self.harness_stops_tasks() {
            return Vec::new();
        }
        let mut tasks: Vec<(String, Option<String>)> = self
            .background_tasks
            .iter()
            .filter(|(_, task)| task.stop.is_none() || task.stop_unanswered)
            .filter(|(_, task)| {
                owners.is_none_or(|owners| {
                    task.owner
                        .as_ref()
                        .is_some_and(|owner| owners.contains(owner))
                })
            })
            .map(|(native, task)| (native.clone(), task.owner.clone()))
            .collect();
        tasks.sort();
        tasks
    }

    /// Notes who is stopping these tasks, so their ends are worded right.
    fn mark_stopping(&mut self, tasks: &[(String, Option<String>)], by: TaskStop) {
        for (native, _) in tasks {
            if let Some(task) = self.background_tasks.get_mut(native) {
                task.stop = Some(by);
                task.stop_unanswered = false;
            }
        }
    }

    /// Takes back the mark of tasks whose stop was refused.
    pub(super) fn unmark_stopping(&mut self, tasks: &[String]) {
        for native in tasks {
            if let Some(task) = self.background_tasks.get_mut(native) {
                task.stop = None;
            }
        }
    }

    /// Whether the harness can be asked to stop each running task alone.
    pub(super) fn tasks_all_stoppable(&self) -> bool {
        self.harness_stops_tasks()
    }

    /// The person's Stop for one task. Its record changes when the harness reports the end.
    pub(super) async fn stop_background_task(&mut self, native_id: &str) -> Result<(), HostError> {
        let Some(task) = self.background_tasks.get(native_id) else {
            return Err(HostError::BackgroundTaskGone);
        };
        let owner = task.owner.clone();
        if !self.harness_stops_tasks() {
            return Err(HostError::BackgroundTaskNotStopped(
                "this harness can't stop one task alone".to_owned(),
            ));
        }
        let Some(runtime) = &self.runtime else {
            return Err(HostError::BackgroundTaskGone);
        };
        let (handle, generation) = (runtime.handle.clone(), runtime.generation);
        let previous = task.stop;
        self.mark_stopping(&[(native_id.to_owned(), owner.clone())], TaskStop::Person);
        let request = StopBackgroundTaskRequest {
            generation,
            task: NativeBackgroundTaskId::new(native_id),
            owner: owner.map(NativeSubAgentId::new),
        };
        let undo = |this: &mut Self| {
            if let Some(task) = this.background_tasks.get_mut(native_id) {
                task.stop = previous;
            }
        };
        let outcome = self
            .drive_individual_stop(timeout(
                HARNESS_CALL_TIMEOUT,
                handle.stop_background_task(request),
            ))
            .await;
        if outcome.is_none()
            && let Some(task) = self.background_tasks.get_mut(native_id)
        {
            // Whole-Chat control can ask again when the individual call yielded.
            task.stop_unanswered = true;
        }
        match outcome
            .and_then(Result::ok)
            .unwrap_or(StopBackgroundTaskOutcome::Unconfirmed)
        {
            StopBackgroundTaskOutcome::Asked => Ok(()),
            StopBackgroundTaskOutcome::NotRunning => {
                undo(self);
                Err(HostError::BackgroundTaskGone)
            }
            StopBackgroundTaskOutcome::NotSent(Refusal::Unsupported) => {
                undo(self);
                Err(HostError::BackgroundTaskNotStopped(
                    "this harness can't stop one task alone".to_owned(),
                ))
            }
            StopBackgroundTaskOutcome::NotSent(refusal) => {
                undo(self);
                Err(HostError::BackgroundTaskNotStopped(
                    refusal.reason().to_owned(),
                ))
            }
            StopBackgroundTaskOutcome::Refused { reason } => {
                undo(self);
                Err(HostError::BackgroundTaskNotStopped(reason))
            }
            // It may stop anyway: its end still reads as asked.
            StopBackgroundTaskOutcome::Unconfirmed => Err(HostError::BackgroundTaskUnconfirmed),
        }
    }

    /// The requests for a cascade: marks every stoppable task not yet asked as stopped by
    /// `by`, and returns what to send. Run them with [`stop_requests`].
    pub(super) fn stop_requests_for(
        &mut self,
        owners: Option<&HashSet<String>>,
        by: TaskStop,
    ) -> Vec<StopBackgroundTaskRequest> {
        let Some(generation) = self.runtime.as_ref().map(|runtime| runtime.generation) else {
            return Vec::new();
        };
        let tasks = self.stoppable_tasks(owners);
        self.mark_stopping(&tasks, by);
        tasks
            .into_iter()
            .map(|(native, owner)| StopBackgroundTaskRequest {
                generation,
                task: NativeBackgroundTaskId::new(native),
                owner: owner.map(NativeSubAgentId::new),
            })
            .collect()
    }

    /// Stop one sub-agent: the tasks it owns, and those of what it started, stop with it.
    pub(super) fn stop_tasks_of_sub_agent(
        &mut self,
        sub_agent: &str,
    ) -> Vec<StopBackgroundTaskRequest> {
        let owners = self.sub_agents.descendants(sub_agent);
        self.stop_requests_for(Some(&owners), TaskStop::Person)
    }

    /// Asks the harness to stop each; the ends arrive as events. A request the harness
    /// refused (or that could not be sent) takes back its mark, so a later Stop asks again,
    /// and the first such reason is returned. An unanswered one keeps its mark: it may stop.
    pub(super) async fn send_task_stops(
        &mut self,
        requests: Vec<StopBackgroundTaskRequest>,
    ) -> Option<HostError> {
        let handle = self
            .runtime
            .as_ref()
            .map(|runtime| runtime.handle.clone())?;
        let mut failed = None;
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        for request in requests {
            let native = request.task.0.clone();
            let outcome = self
                .drive(timeout_at(deadline, handle.stop_background_task(request)))
                .await;
            let error = match outcome {
                Ok(StopBackgroundTaskOutcome::Refused { reason }) => {
                    HostError::BackgroundTaskNotStopped(reason)
                }
                Ok(StopBackgroundTaskOutcome::NotSent(refusal)) => {
                    HostError::BackgroundTaskNotStopped(refusal.reason().to_owned())
                }
                // It may stop anyway, so its end still reads as asked; a new Stop may ask again.
                Ok(StopBackgroundTaskOutcome::Unconfirmed) | Err(_) => {
                    if let Some(task) = self.background_tasks.get_mut(&native) {
                        task.stop_unanswered = true;
                    }
                    failed.get_or_insert(HostError::BackgroundTaskUnconfirmed);
                    continue;
                }
                _ => continue,
            };
            if let Some(task) = self.background_tasks.get_mut(&native) {
                task.stop = None;
            }
            // A definite refusal outranks an unanswered request.
            if !matches!(failed, Some(HostError::BackgroundTaskNotStopped(_))) {
                failed = Some(error);
            }
        }
        failed
    }

    /// ticketd is closing the harness for `why` (or the person stopped the Chat): every
    /// task still running ends as stopped, by the person or by ticketd with the reason.
    /// After a storage failure nothing more can be written, and an unconfirmed close
    /// leaves them to the loss that follows.
    pub(super) fn end_tasks_by_ticketd(&mut self, why: StopReason, by_person: bool) {
        if why == StopReason::StorageFailed {
            return;
        }
        let (stopped_by, stop_reason) = if by_person {
            (BackgroundTaskStopper::Person, None)
        } else {
            (
                BackgroundTaskStopper::Ticketd,
                Some(why.marker().to_owned()),
            )
        };
        let mut running: Vec<String> = self.background_tasks.keys().cloned().collect();
        running.sort();
        self.background_tasks.clear();
        let mut observations = self.drain_task_output();
        observations.extend(running.into_iter().map(|native_id| {
            ChatObservation::BackgroundTaskEnded {
                native_id,
                run_id: None,
                state: BackgroundTaskState::Stopped,
                stopped_by: Some(stopped_by),
                stop_reason: stop_reason.clone(),
                summary: None,
                detail: None,
                exit_code: None,
                output_file: None,
            }
        }));
        self.record(observations);
    }

    /// Nothing more is observed from the runtime: forget what ran; the store marks what
    /// was left as lost contact.
    pub(super) fn forget_tasks(&mut self) {
        if !self.task_output.is_empty() {
            self.record(Vec::new());
        }
        self.background_tasks.clear();
        self.task_runs.clear();
        self.task_ends_before_start.clear();
        self.task_output.clear();
        self.pending_task_output_bytes = 0;
    }
}
