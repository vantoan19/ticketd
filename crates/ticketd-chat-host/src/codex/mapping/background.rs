//! Codex's background terminals as background tasks.
//!
//! Codex runs a long command as a unified-exec process: its `commandExecution` item has a
//! `processId` and stays `inProgress` while the process lives, and the process can outlive the
//! turn that started it, on the Chat's thread or on a sub-agent's thread. Such a process is a
//! background task of kind `command`: the task id is the thread and item id (a `processId` can be
//! reused by a later command or app-server, an item id cannot), the tool is the item id,
//! the owner is the sub-agent whose thread it runs on (`None` for the Chat's own thread).
//!
//! What makes one:
//! - a command with a process still running when its turn completes, fails or is interrupted
//!   on the Chat's thread (an interrupt does not end Codex's terminals), or completes or
//!   fails on a sub-agent's (a stopped one has its terminals cleaned, and `list` settles
//!   the rest);
//! - a process `terminalInteraction` names after its own turn is over, or one ticketd never
//!   saw start;
//! - a terminal `thread/backgroundTerminals/list` reports.
//!
//! The list is the level-triggered truth. One round asks for the Chat's thread and every
//! known child thread (following `nextCursor`), and reports a single
//! `BackgroundTasksSnapshot` once every page arrived, because a snapshot names everything
//! the harness runs: a partial one would make the host settle the other threads' tasks. A
//! round runs at a turn's end (main or child) when some process is tracked, and after a
//! sub-agent's terminals were cleaned. It is not run on resume: ticketd opens its own
//! `codex app-server` per Chat, so no terminal survives a restart (the host marks what it
//! had as lost). A failed or incomplete round reports nothing.
//!
//! The requests are queued here and written by the connection after the frame that queued
//! them (`Peer::follow_ups`), since the mapping is synchronous.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{Call, EventKind, NativeItemId, NativeSubAgentId, Reply, Session, text};
use crate::contract::{
    BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskOutputDelta,
    BackgroundTaskStart, BackgroundTaskStopper, BackgroundTasksSnapshot, NativeBackgroundTaskId,
};

/// Output kept for a command before it becomes a task, so its log starts at the beginning.
const MAX_BUFFERED_OUTPUT_BYTES: usize = 64 * 1024;

/// Pages of a thread's list followed before the round is given up.
const MAX_LIST_PAGES: u32 = 20;

/// Fixed-capacity UTF-8 tail buffer that avoids O(N) front drains on every push.
#[derive(Debug, Default)]
struct BoundedTail {
    buf: String,
    start: usize,
}

impl BoundedTail {
    fn push_str(&mut self, words: &str, limit: usize) {
        self.buf.push_str(words);
        let live = self.buf.len() - self.start;
        if live > limit {
            let mut new_start = self.buf.len() - limit;
            while !self.buf.is_char_boundary(new_start) {
                new_start += 1;
            }
            self.start = new_start;
            if self.start >= limit {
                self.buf.drain(..self.start);
                self.start = 0;
            }
        }
    }

    fn as_str(&self) -> &str {
        &self.buf[self.start..]
    }

    fn into_string(mut self) -> String {
        if self.start > 0 {
            self.buf.drain(..self.start);
        }
        self.buf
    }
}

/// A `commandExecution` item with a process that has not completed.
#[derive(Debug)]
struct Command {
    item: String,
    thread: String,
    turn: String,
    process: String,
    command: String,
    output: BoundedTail,
}

/// A process reported to the host as a background task.
#[derive(Debug)]
struct Task {
    thread: String,
    item: String,
    /// What `terminate` names; not the task id, since Codex may reuse it.
    process: String,
}

#[derive(Debug)]
struct Round {
    id: u64,
    /// Chains of pages not yet finished.
    pending: usize,
    /// What the pages listed, held back until every page is in: a failed round registers
    /// nothing, and a command that ends meanwhile is dropped from it.
    found: Vec<(BackgroundTaskStart, Task, BoundedTail)>,
    /// Tasks and threads that ended since the round began: a page that names one is stale.
    ended: Vec<String>,
    ended_threads: Vec<String>,
    failed: bool,
}

#[derive(Debug, Default)]
pub(in crate::codex) struct Tracker {
    /// Whether the connection may write `thread/backgroundTerminals/list`. Off in unit tests
    /// of the mapping and in fixtures that play no list requests.
    pub(in crate::codex) reconcile: bool,
    commands: Vec<Command>,
    /// By task id (see [`task_id`]).
    tasks: HashMap<String, Task>,
    rounds: u64,
    round: Option<Round>,
    outbox: Vec<(String, Value, Call)>,
}

impl Tracker {
    pub(super) fn clear(&mut self) {
        self.commands.clear();
        self.tasks.clear();
        self.round = None;
        self.outbox.clear();
    }

    fn track(&mut self, id: String, task: Task) {
        self.tasks.insert(id, task);
    }

    /// A task ended: a round still collecting must not publish it as running.
    fn forget_task(&mut self, id: &str) {
        if let Some(round) = self.round.as_mut() {
            round.found.retain(|(start, ..)| start.task.0 != id);
            round.ended.push(id.to_owned());
        }
    }

    fn forget_thread(&mut self, thread: &str) {
        if let Some(round) = self.round.as_mut() {
            round.found.retain(|(_, task, _)| task.thread != thread);
            round.ended_threads.push(thread.to_owned());
        }
    }

    fn task_of_item(&self, item: &str) -> Option<&str> {
        self.tasks
            .iter()
            .find(|(_, task)| task.item == item)
            .map(|(id, _)| id.as_str())
    }
}

/// The task's id: one per command, whatever `processId` Codex gave it.
fn task_id(thread: &str, item: &str) -> String {
    format!("{thread}:{item}")
}

fn started(
    thread: &str,
    item: &str,
    owner: Option<NativeSubAgentId>,
    command: Option<&str>,
) -> BackgroundTaskStart {
    BackgroundTaskStart {
        task: NativeBackgroundTaskId::new(task_id(thread, item)),
        run: None,
        kind: BackgroundTaskKind::Command,
        owner,
        tool: Some(NativeItemId::new(item)),
        title: None,
        command: command.map(str::to_owned),
        output_file: None,
    }
}

impl Session {
    /// The owner of a thread's tasks: the sub-agent, `None` for the Chat's own thread.
    fn task_owner(&self, thread: &str) -> Option<NativeSubAgentId> {
        (self.thread() != Some(thread)).then(|| NativeSubAgentId::new(thread))
    }

    fn start_event(&self, command: &Command) -> BackgroundTaskStart {
        started(
            &command.thread,
            &command.item,
            self.task_owner(&command.thread),
            Some(&command.command),
        )
    }

    /// A `commandExecution` item started or completed on `thread`.
    pub(super) fn track_command(
        &mut self,
        thread: &str,
        turn: Option<&str>,
        item: &Value,
        completed: bool,
    ) -> Vec<EventKind> {
        let Some(id) = text(item, &["id"]) else {
            return Vec::new();
        };
        // A completion may omit the process id: it still ends what the item started.
        let process = text(item, &["processId"]).filter(|process| !process.is_empty());
        if !completed {
            let Some(process) = process else {
                return Vec::new();
            };
            let tracker = &mut self.background;
            if !tracker.commands.iter().any(|command| command.item == id) {
                tracker.commands.push(Command {
                    item: id.to_owned(),
                    thread: thread.to_owned(),
                    turn: turn.unwrap_or_default().to_owned(),
                    process: process.to_owned(),
                    command: text(item, &["command"]).unwrap_or_default().to_owned(),
                    output: BoundedTail::default(),
                });
            }
            return Vec::new();
        }
        let tracker = &mut self.background;
        tracker.commands.retain(|command| command.item != id);
        let task = task_id(thread, id);
        tracker.forget_task(&task);
        if tracker.tasks.remove(&task).is_none() {
            return Vec::new();
        }
        let exit_code = item
            .get("exitCode")
            .and_then(Value::as_i64)
            .and_then(|code| i32::try_from(code).ok());
        let failed = text(item, &["status"]) == Some("failed")
            || exit_code.is_some_and(|code| code != 0)
            || text(item, &["status"]) == Some("declined");
        vec![EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
            task: NativeBackgroundTaskId::new(task),
            run: None,
            outcome: if failed {
                BackgroundTaskOutcome::Failed
            } else {
                BackgroundTaskOutcome::Completed
            },
            summary: None,
            exit_code,
            detail: None,
            output_file: None,
        })]
    }

    /// Live output of a command: kept while it runs in the turn, and streamed to its task
    /// once it is one. The Step's own output is the caller's.
    pub(super) fn command_output(&mut self, item: &str, delta: &str) -> Option<EventKind> {
        let tracker = &mut self.background;
        if let Some(command) = tracker
            .commands
            .iter_mut()
            .find(|command| command.item == item)
        {
            command.output.push_str(delta, MAX_BUFFERED_OUTPUT_BYTES);
        }
        if let Some(round) = tracker.round.as_mut() {
            for (_, task, output) in &mut round.found {
                if task.item == item {
                    output.push_str(delta, MAX_BUFFERED_OUTPUT_BYTES);
                }
            }
        }
        let process = tracker.task_of_item(item)?;
        Some(EventKind::BackgroundTaskOutputDelta(
            BackgroundTaskOutputDelta {
                task: NativeBackgroundTaskId::new(process),
                run: None,
                text: delta.to_owned(),
            },
        ))
    }

    /// A turn of `thread` ended without being interrupted: the commands it started that still
    /// run become background tasks. Said before the turn's end, so the host never sees a
    /// moment with the turn over and its tasks unknown.
    pub(super) fn promote(&mut self, thread: &str, turn: &str) -> Vec<EventKind> {
        let due: Vec<usize> = self
            .background
            .commands
            .iter()
            .enumerate()
            .filter(|(_, command)| {
                command.thread == thread
                    && command.turn == turn
                    && !self
                        .background
                        .tasks
                        .contains_key(&task_id(&command.thread, &command.item))
            })
            .map(|(index, _)| index)
            .collect();
        let mut events = Vec::new();
        for index in due {
            let command = &self.background.commands[index];
            let start = self.start_event(command);
            let output = command.output.as_str().to_owned();
            let task = start.task.clone();
            self.background.track(
                task.0.clone(),
                Task {
                    thread: command.thread.clone(),
                    item: command.item.clone(),
                    process: command.process.clone(),
                },
            );
            events.push(EventKind::BackgroundTaskStarted(start));
            if !output.is_empty() {
                events.push(EventKind::BackgroundTaskOutputDelta(
                    BackgroundTaskOutputDelta {
                        task,
                        run: None,
                        text: output,
                    },
                ));
            }
        }
        events
    }

    /// `item/commandExecution/terminalInteraction`: the agent wrote to a process. One still
    /// running after its own turn, or one never seen, is a background task.
    pub(super) fn terminal_interaction(&mut self, params: &Value) -> Vec<EventKind> {
        let (Some(process), Some(item)) = (
            text(params, &["processId"]).filter(|process| !process.is_empty()),
            text(params, &["itemId"]),
        ) else {
            return Vec::new();
        };
        let thread = text(params, &["threadId"])
            .or_else(|| self.thread())
            .unwrap_or_default()
            .to_owned();
        let turn = text(params, &["turnId"]).unwrap_or_default();
        let tracker = &self.background;
        if tracker.tasks.contains_key(&task_id(&thread, item)) {
            return Vec::new();
        }
        let known = tracker.commands.iter().find(|command| command.item == item);
        let unknown = known.is_none();
        let start = match known {
            // Still in the turn that started it: the turn's end decides.
            Some(command) if command.turn == turn => return Vec::new(),
            Some(command) => self.start_event(command),
            None => started(&thread, item, self.task_owner(&thread), None),
        };
        self.background.track(
            start.task.0.clone(),
            Task {
                thread,
                item: item.to_owned(),
                process: process.to_owned(),
            },
        );
        if unknown {
            self.request_reconcile(true);
        }
        vec![EventKind::BackgroundTaskStarted(start)]
    }

    // -- reconciliation -------------------------------------------------------------

    /// Asks the harness what runs: the Chat's thread and every child thread. Unless `forced`,
    /// only when some process is tracked.
    pub(super) fn request_reconcile(&mut self, forced: bool) {
        let tracker = &self.background;
        if !tracker.reconcile
            || (!forced && tracker.commands.is_empty() && tracker.tasks.is_empty())
        {
            return;
        }
        let Some(main) = self.thread().map(str::to_owned) else {
            return;
        };
        let mut threads = vec![main];
        threads.extend(self.child_threads());
        let tracker = &mut self.background;
        tracker.rounds += 1;
        let round = tracker.rounds;
        tracker
            .outbox
            .retain(|(_, _, call)| !matches!(call, Call::ListTerminals { .. }));
        tracker.round = Some(Round {
            id: round,
            pending: threads.len(),
            found: Vec::new(),
            ended: Vec::new(),
            ended_threads: Vec::new(),
            failed: false,
        });
        for thread in threads {
            tracker.outbox.push(list_request(round, thread, None, 1));
        }
    }

    /// The requests queued since the last frame.
    pub(in crate::codex) fn take_follow_ups(&mut self) -> Vec<(String, Value, Call)> {
        std::mem::take(&mut self.background.outbox)
    }

    /// A page of `thread/backgroundTerminals/list`.
    pub(super) fn terminals_listed(
        &mut self,
        round: u64,
        thread: &str,
        page: u32,
        reply: &Reply,
    ) -> Vec<EventKind> {
        if self.background.round.as_ref().map(|current| current.id) != Some(round) {
            return Vec::new();
        }
        let mut next = None;
        let mut listed = Vec::new();
        match reply {
            Ok(result) => {
                for terminal in result["data"].as_array().into_iter().flatten() {
                    let (Some(process), Some(item)) =
                        (text(terminal, &["processId"]), text(terminal, &["itemId"]))
                    else {
                        continue;
                    };
                    listed.push((
                        started(
                            thread,
                            item,
                            self.task_owner(thread),
                            text(terminal, &["command"]),
                        ),
                        Task {
                            thread: thread.to_owned(),
                            item: item.to_owned(),
                            process: process.to_owned(),
                        },
                    ));
                }
                next = text(result, &["nextCursor"]).map(str::to_owned);
            }
            Err(_) => {
                if let Some(current) = self.background.round.as_mut() {
                    current.failed = true;
                }
            }
        }
        let tracker = &mut self.background;
        let Some(current) = tracker.round.as_mut() else {
            return Vec::new();
        };
        listed.retain(|(start, task)| {
            !current.ended.contains(&start.task.0) && !current.ended_threads.contains(&task.thread)
        });
        current.found.extend(
            listed
                .into_iter()
                .map(|(start, task)| (start, task, BoundedTail::default())),
        );
        match next {
            Some(cursor) if page < MAX_LIST_PAGES => {
                tracker.outbox.push(list_request(
                    round,
                    thread.to_owned(),
                    Some(cursor),
                    page + 1,
                ));
                return Vec::new();
            }
            Some(_) => current.failed = true,
            None => {}
        }
        current.pending -= 1;
        if current.pending > 0 {
            return Vec::new();
        }
        let Some(done) = tracker.round.take() else {
            return Vec::new();
        };
        if done.failed {
            return Vec::new();
        }
        let mut running = Vec::new();
        let mut outputs = Vec::new();
        for (start, task, output) in done.found {
            let id = start.task.0.clone();
            if !self.background.tasks.contains_key(&id) {
                self.background.track(id, task);
                let output = output.into_string();
                if !output.is_empty() {
                    outputs.push(EventKind::BackgroundTaskOutputDelta(
                        BackgroundTaskOutputDelta {
                            task: start.task.clone(),
                            run: None,
                            text: output,
                        },
                    ));
                }
            }
            running.push(start);
        }
        let mut events = vec![EventKind::BackgroundTasksSnapshot(
            BackgroundTasksSnapshot { running },
        )];
        // Output that came while a task was only listed follows the snapshot that adds it.
        events.extend(outputs);
        events
    }

    // -- stopping -------------------------------------------------------------------

    /// The thread `terminate` goes to for a task of `owner`.
    pub(in crate::codex) fn terminal_thread(
        &self,
        owner: Option<&NativeSubAgentId>,
    ) -> Result<String, crate::Refusal> {
        match owner {
            None => self
                .thread()
                .map(str::to_owned)
                .ok_or(crate::Refusal::RuntimeClosed),
            Some(owner) if self.child_known(&owner.0) => Ok(owner.0.clone()),
            Some(_) => Err(crate::Refusal::UnknownSubAgent),
        }
    }

    /// `terminate` answered: the process is ended, by the person since ticketd asked. Codex
    /// is not trusted to report the item's end after a terminate, so the task ends here.
    pub(super) fn terminal_terminated(&mut self, task: &str, reply: &Reply) -> Vec<EventKind> {
        let terminated = reply
            .as_ref()
            .is_ok_and(|result| result["terminated"].as_bool() == Some(true));
        if !terminated {
            return Vec::new();
        }
        let Some(ended) = self.background.tasks.remove(task) else {
            return Vec::new();
        };
        self.background.forget_task(task);
        self.background
            .commands
            .retain(|command| command.item != ended.item || command.thread != ended.thread);
        vec![stopped(task)]
    }

    /// The `processId` `terminate` names for a task, from what ticketd tracks for it now. An
    /// ended task has none: Codex may have given its process id to another command.
    pub(in crate::codex) fn terminal_process(&self, task: &str) -> Result<String, crate::Refusal> {
        self.background
            .tasks
            .get(task)
            .map(|task| task.process.clone())
            .ok_or(crate::Refusal::UnknownBackgroundTask)
    }

    /// `clean` answered for a sub-agent's thread: every process it ran is ended, by the
    /// person since ticketd asked. A round then settles what Codex still lists.
    pub(super) fn terminals_cleaned(&mut self, thread: &str, reply: &Reply) -> Vec<EventKind> {
        if reply.is_err() {
            return Vec::new();
        }
        let tracker = &mut self.background;
        tracker.commands.retain(|command| command.thread != thread);
        tracker.forget_thread(thread);
        let ended: Vec<String> = tracker
            .tasks
            .iter()
            .filter(|(_, task)| task.thread == thread)
            .map(|(task, _)| task.clone())
            .collect();
        for task in &ended {
            tracker.tasks.remove(task);
        }
        self.request_reconcile(false);
        ended.iter().map(|task| stopped(task)).collect()
    }
}

fn stopped(task: &str) -> EventKind {
    EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
        task: NativeBackgroundTaskId::new(task),
        run: None,
        outcome: BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::Person),
        summary: None,
        exit_code: None,
        detail: None,
        output_file: None,
    })
}

fn list_request(
    round: u64,
    thread: String,
    cursor: Option<String>,
    page: u32,
) -> (String, Value, Call) {
    let mut params = json!({"threadId": thread});
    if let Some(cursor) = &cursor {
        params["cursor"] = json!(cursor);
    }
    (
        "thread/backgroundTerminals/list".to_owned(),
        params,
        Call::ListTerminals {
            round,
            thread,
            page,
        },
    )
}
