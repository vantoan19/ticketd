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

use serde_json::Value;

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
    /// Claude Code refused to give its output: it is not asked again.
    no_output: bool,
}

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
    /// the run of a task that already ended.
    fn observe_start(&mut self, start: &BackgroundTaskStart) -> bool {
        let task = &start.task.0;
        if self.late(task, start.run.as_deref()) {
            return false;
        }
        match self.known.get_mut(task) {
            Some(known) if !known.running && start.run.is_some() && known.run == start.run => {
                return false;
            }
            Some(known) => {
                if !known.running || start.run != known.run {
                    known.seen_bytes = 0;
                    known.stop_asked = false;
                    known.no_output = false;
                }
                known.running = true;
                known.kind = start.kind;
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
        if self.observe_start(&start) {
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
        let running = event["running"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let task = text(entry, "task_id")?;
                Some(start_of(entry, task, owner_known))
            })
            // A task this session saw end, or an older run of one, is not running.
            .filter(|start| self.observe_start(start))
            .collect();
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
    pub(super) fn start_polls(&mut self) -> Vec<String> {
        self.known
            .iter_mut()
            .filter(|(_, task)| {
                task.running && !task.polling && !task.no_output && has_output(task.kind)
            })
            .map(|(id, task)| {
                task.polling = true;
                id.clone()
            })
            .collect()
    }

    /// A `task_output` was refused or never answered: the task's output is not asked for again.
    pub(super) fn output_unavailable(&mut self, task: &str) {
        if let Some(known) = self.known.get_mut(task) {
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
        known.polling = false;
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
