//! Claude Code's background tasks (shells, monitors, MCP tasks, workflows) as background
//! tasks of the Chat.
//!
//! The bridge classifies each non-sub-agent task and forwards its frames
//! (`background_task_started`, `_updated`, `_ended` and the level-triggered
//! `background_tasks_snapshot`); this keeps what they say about each task and turns them into
//! the host's events. Claude Code has no output stream, so the runtime polls the bridge's
//! `task_output` for a running task and [`Tasks::output`] turns what grew into output deltas.
//!
//! A task is a sub-agent's when its `parent_task_id` names a sub-agent the session knows.
//! Run IDs sort by when they opened, so a frame naming a run older than the task's current
//! one is late and dropped. A snapshot never ends a task here: the supervisor settles what
//! it stopped listing after a grace window, so a trailing `task_notification` keeps its outcome.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;

use super::session::text;
use crate::{
    BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskOutputDelta,
    BackgroundTaskProgress, BackgroundTaskStart, BackgroundTaskStopper, BackgroundTaskUpdate,
    BackgroundTaskUsage, BackgroundTasksSnapshot, EventKind, NativeBackgroundTaskId, NativeItemId,
    NativeSubAgentId, Refusal,
};

#[derive(Debug, Default)]
pub(super) struct Tasks {
    /// By task ID.
    known: HashMap<String, Task>,
}

#[derive(Debug)]
struct Task {
    run: Option<String>,
    kind: BackgroundTaskKind,
    running: bool,
    /// ticketd asked Claude Code to stop it: how it ended is then the person's doing.
    stop_asked: bool,
    /// How many bytes of its output were turned into deltas already.
    seen_bytes: u64,
    /// A `task_output` is written and not answered yet.
    polling: bool,
    /// When the open `task_output` was written.
    polled_at: Option<Instant>,
    /// Names the question that is open: a new run or a retry opens a new one, and an answer
    /// to an older one is dropped (it may be about another run's output).
    epoch: u64,
    /// Questions in a row that got no answer in time.
    unanswered: u8,
    /// Claude Code refused to give its output: it is not asked again.
    no_output: bool,
}

/// What [`Tasks::start_polls`] decided.
#[derive(Debug, Default)]
pub(super) struct Polls {
    /// `(task, question)` to write now.
    pub(super) asked: Vec<(String, u64)>,
    /// `(task, question)` given up on after its deadline.
    pub(super) expired: Vec<(String, u64)>,
}

/// Questions about one task's output left unanswered in a row before it is not asked again.
const MAX_UNANSWERED: u8 = 3;

/// Whether the SDK can give the output of a task of this kind (shells and monitors).
fn has_output(kind: BackgroundTaskKind) -> bool {
    matches!(
        kind,
        BackgroundTaskKind::Command | BackgroundTaskKind::Monitor | BackgroundTaskKind::Daemon
    )
}

fn owned(event: &Value, owner_known: &dyn Fn(&str) -> bool) -> Option<NativeSubAgentId> {
    text(event, "parent_task_id")
        .filter(|parent| owner_known(parent))
        .map(NativeSubAgentId::new)
}

fn start_of(event: &Value, task: &str, owner_known: &dyn Fn(&str) -> bool) -> BackgroundTaskStart {
    BackgroundTaskStart {
        task: NativeBackgroundTaskId::new(task),
        run: text(event, "run_id").map(str::to_owned),
        kind: kind_of(event),
        owner: owned(event, owner_known),
        tool: text(event, "tool_use_id").map(NativeItemId::new),
        title: text(event, "description").map(str::to_owned),
        command: text(event, "command").map(str::to_owned),
        output_file: None,
    }
}

fn kind_of(event: &Value) -> BackgroundTaskKind {
    text(event, "kind")
        .and_then(BackgroundTaskKind::parse)
        .unwrap_or(BackgroundTaskKind::Other)
}

impl Tasks {
    fn late(&self, task: &str, incoming: Option<&str>) -> bool {
        matches!(
            (self.known.get(task).and_then(|task| task.run.as_deref()), incoming),
            (Some(current), Some(incoming)) if incoming < current
        )
    }

    /// Notes a start the harness reported. `false` when it changes nothing: a late run, or
    /// the run of a task that already ended. A `snapshot` entry that names no run cannot
    /// restart a task that ended: only a newer named run can.
    fn observe_start(&mut self, start: &BackgroundTaskStart, snapshot: bool) -> bool {
        let task = &start.task.0;
        if self.late(task, start.run.as_deref()) {
            return false;
        }
        match self.known.get_mut(task) {
            Some(known) if snapshot && !known.running && start.run.is_none() => {
                return false;
            }
            Some(known) if !known.running && start.run.is_some() && known.run == start.run => {
                return false;
            }
            Some(known) => {
                // An event that names no run is no evidence of a new one.
                let fresh = !known.running || (start.run.is_some() && start.run != known.run);
                if fresh {
                    known.seen_bytes = 0;
                    known.stop_asked = false;
                    known.no_output = false;
                    known.polling = false;
                    known.unanswered = 0;
                    known.epoch += 1;
                    // An unnamed restart is not the run that ended.
                    if start.run.is_none() {
                        known.run = None;
                    }
                }
                // A snapshot entry does not say what kind of task a task it follows is: it
                // can only guess (it carries no tool). Only a start says, or a new run.
                if !snapshot || fresh {
                    known.kind = start.kind;
                }
                known.running = true;
                if start.run.is_some() {
                    known.run.clone_from(&start.run);
                }
            }
            None => {
                self.known.insert(
                    task.clone(),
                    Task {
                        run: start.run.clone(),
                        kind: start.kind,
                        running: true,
                        stop_asked: false,
                        seen_bytes: 0,
                        polling: false,
                        polled_at: None,
                        epoch: 0,
                        unanswered: 0,
                        no_output: false,
                    },
                );
            }
        }
        true
    }

    pub(super) fn started(
        &mut self,
        event: &Value,
        owner_known: &dyn Fn(&str) -> bool,
    ) -> Vec<EventKind> {
        let Some(task) = text(event, "task_id") else {
            return Vec::new();
        };
        let start = start_of(event, task, owner_known);
        if self.observe_start(&start, false) {
            vec![EventKind::BackgroundTaskStarted(start)]
        } else {
            Vec::new()
        }
    }

    pub(super) fn updated(&mut self, event: &Value) -> Vec<EventKind> {
        let Some(task) = text(event, "task_id") else {
            return Vec::new();
        };
        let run = text(event, "run_id").map(str::to_owned);
        if !self.known.contains_key(task) || self.late(task, run.as_deref()) {
            return Vec::new();
        }
        let mut events = Vec::new();
        let (title, tool) = (
            text(event, "description").map(str::to_owned),
            text(event, "tool_use_id").map(NativeItemId::new),
        );
        let background = event["background"].as_bool();
        if title.is_some() || tool.is_some() || background.is_some() {
            events.push(EventKind::BackgroundTaskUpdated(BackgroundTaskUpdate {
                task: NativeBackgroundTaskId::new(task),
                run: run.clone(),
                title,
                summary: None,
                tool,
                output_file: None,
                background,
            }));
        }
        let summary = text(event, "summary").map(str::to_owned);
        let usage = usage(&event["usage"]);
        if summary.is_some() || usage.is_some() {
            events.push(EventKind::BackgroundTaskProgress(BackgroundTaskProgress {
                task: NativeBackgroundTaskId::new(task),
                run,
                summary,
                usage,
            }));
        }
        events
    }

    /// `stopper` is who a stop is credited to when ticketd did not ask for this task's.
    pub(super) fn ended(
        &mut self,
        event: &Value,
        stopper: BackgroundTaskStopper,
    ) -> Vec<EventKind> {
        let Some(task) = text(event, "task_id") else {
            return Vec::new();
        };
        let run = text(event, "run_id").map(str::to_owned);
        if self.late(task, run.as_deref()) {
            return Vec::new();
        }
        let asked = match self.known.get_mut(task) {
            // The end of a task that already ended says nothing new.
            Some(known) if !known.running => return Vec::new(),
            Some(known) => {
                known.running = false;
                known.polling = false;
                known.stop_asked
            }
            None => false,
        };
        let outcome = match text(event, "status") {
            Some("completed") => BackgroundTaskOutcome::Completed,
            Some("failed") => BackgroundTaskOutcome::Failed,
            _ if asked => BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::Person),
            _ => BackgroundTaskOutcome::Stopped(stopper),
        };
        vec![EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
            task: NativeBackgroundTaskId::new(task),
            run,
            outcome,
            summary: text(event, "summary").map(str::to_owned),
            exit_code: event["exit_code"]
                .as_i64()
                .and_then(|code| i32::try_from(code).ok()),
            detail: text(event, "reason").map(str::to_owned),
            output_file: text(event, "output_file").map(str::to_owned),
        })]
    }

    /// What Claude Code says runs now. Tasks it adds are started here; none is ended: the
    /// supervisor settles the ones missing from the list, after its grace window.
    pub(super) fn snapshot(
        &mut self,
        event: &Value,
        owner_known: &dyn Fn(&str) -> bool,
    ) -> Vec<EventKind> {
        let mut running: Vec<BackgroundTaskStart> = event["running"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let task = text(entry, "task_id")?;
                Some(start_of(entry, task, owner_known))
            })
            // A task this session saw end, or an older run of one, is not running.
            .filter(|start| self.observe_start(start, true))
            .collect();
        // A snapshot cannot say what kind a task is that a start already classified.
        for start in &mut running {
            if let Some(known) = self.known.get(&start.task.0) {
                start.kind = known.kind;
            }
        }
        vec![EventKind::BackgroundTasksSnapshot(
            BackgroundTasksSnapshot { running },
        )]
    }

    /// ticketd is about to ask Claude Code to stop `task`.
    pub(super) fn stop_asked(&mut self, task: &str) -> Result<(), Refusal> {
        match self.known.get_mut(task) {
            Some(known) if known.running => {
                known.stop_asked = true;
                Ok(())
            }
            _ => Err(Refusal::UnknownBackgroundTask),
        }
    }

    /// Claude Code did not take the request: nobody asked it to stop.
    pub(super) fn stop_not_asked(&mut self, task: &str) {
        if let Some(known) = self.known.get_mut(task) {
            known.stop_asked = false;
        }
    }

    /// The running tasks whose output is asked for now; each is marked as waiting for its answer.
    ///
    /// A question still open after `deadline` is given up and asked again, as a new
    /// question (its late answer is dropped); after [`MAX_UNANSWERED`] in a row the task's
    /// output is not asked for again.
    ///
    /// Returns the questions to write and, as `(task, question)`, the ones just given up:
    /// the runtime forgets those commands, whose answers are dropped from now on.
    pub(super) fn start_polls(&mut self, now: Instant, deadline: Duration) -> Polls {
        let mut polls = Polls::default();
        for (id, task) in &mut self.known {
            if !task.running || task.no_output || !has_output(task.kind) {
                continue;
            }
            if task.polling {
                let expired = task
                    .polled_at
                    .is_some_and(|at| now.saturating_duration_since(at) >= deadline);
                if !expired {
                    continue;
                }
                polls.expired.push((id.clone(), task.epoch));
                // Whatever comes next, an answer to this question is no longer wanted.
                task.epoch += 1;
                task.unanswered += 1;
                if task.unanswered >= MAX_UNANSWERED {
                    task.polling = false;
                    task.no_output = true;
                    continue;
                }
            }
            task.polling = true;
            task.polled_at = Some(now);
            polls.asked.push((id.clone(), task.epoch));
        }
        polls
    }

    /// The question `epoch` reached the bridge: its reply deadline starts now, not when it
    /// was chosen (a write can wait for the pipe).
    pub(super) fn poll_written(&mut self, task: &str, epoch: u64, now: Instant) {
        if let Some(known) = self.known.get_mut(task)
            && known.polling
            && known.epoch == epoch
        {
            known.polled_at = Some(now);
        }
    }

    /// A `task_output` was refused or could not be written: the task's output is not asked
    /// for again. Nothing happens when `epoch` names a question that is no longer open.
    pub(super) fn output_unavailable(&mut self, task: &str, epoch: Option<u64>) {
        if let Some(known) = self.known.get_mut(task)
            && epoch.is_none_or(|epoch| epoch == known.epoch)
        {
            known.polling = false;
            known.no_output = true;
        }
    }

    /// Turns the tail Claude Code gave into the text that is new since the last one.
    pub(super) fn output(&mut self, event: &Value) -> Vec<EventKind> {
        let Some(task) = text(event, "task_id") else {
            return Vec::new();
        };
        let Some(known) = self.known.get_mut(task) else {
            return Vec::new();
        };
        // The runtime names the question this answers; one that was given up on, or asked
        // before the task's run changed, says nothing about the run now.
        if event["poll"]
            .as_u64()
            .is_some_and(|epoch| epoch != known.epoch)
        {
            return Vec::new();
        }
        known.polling = false;
        known.unanswered = 0;
        if event["outcome"] != "ok" {
            known.no_output = true;
            return Vec::new();
        }
        let tail = text(event, "output").unwrap_or_default();
        let total = event["total_bytes"].as_u64().unwrap_or(0);
        let new = total.saturating_sub(known.seen_bytes);
        if !known.running || new == 0 {
            return Vec::new();
        }
        known.seen_bytes = total;
        // The tail holds the last bytes; more than it holds was lost between two polls.
        // The loss is written into the log, so what ticketd stores (and counts) stays an
        // honest account of the stream rather than silently running short.
        let mut gap = String::new();
        let fresh = usize::try_from(new).map_or(tail, |new| {
            let mut from = tail.len().saturating_sub(new);
            while !tail.is_char_boundary(from) {
                from += 1;
            }
            if new > tail.len() {
                gap = format!("[{} bytes of output were not captured]\n", new - tail.len());
            }
            &tail[from..]
        });
        if fresh.is_empty() {
            return Vec::new();
        }
        vec![EventKind::BackgroundTaskOutputDelta(
            BackgroundTaskOutputDelta {
                task: NativeBackgroundTaskId::new(task),
                run: known.run.clone(),
                text: format!("{gap}{fresh}"),
            },
        )]
    }
}

fn usage(usage: &Value) -> Option<BackgroundTaskUsage> {
    Some(BackgroundTaskUsage {
        total_tokens: usage["total_tokens"].as_u64()?,
        tool_uses: usage["tool_uses"].as_u64(),
        duration_ms: usage["duration_ms"].as_u64(),
    })
}
