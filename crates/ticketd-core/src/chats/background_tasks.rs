//! Background tasks of a Chat: non-agent work the harness runs beside a turn (a shell
//! command, a monitor, a backgrounded MCP call, a workflow, a long-running process).
//!
//! A **background task** is one record keyed by (Chat, native ID): Claude's task ID, Codex's
//! `processId`, Antigravity's tool call ID. Like a sub-agent record it is not an entry of
//! the Chat's history: followers are told through `chat_changes` rows of kind
//! `background_task`, and a task keeps the Step that started it (`tool_id`) so a view can
//! badge that Step.
//!
//! One row holds the task's latest run. A harness that reuses a task ID for a newer run
//! replaces the row's run; the run IDs it left behind are remembered in the payload, so a
//! late frame of an older run is dropped (runs are told apart by when they arrived, never
//! by comparing their IDs). The payload also counts every output byte ever appended,
//! while `output_preview` keeps only the last [`BACKGROUND_TASK_OUTPUT_LIMIT`] bytes.
//!
//! A task still running when contact with the harness is lost becomes `lost`, and the
//! Chat keeps a notice for the next message to tell the harness (`chats.
//! background_restart_notice`; sub-agents have their own).

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "chat_background_tasks",
    "id, chat_id, native_id, run_id, kind, owner_sub_agent_id, tool_id, turn_id, state, stopped_by, stop_reason, title, command, summary, output_file, output_preview, detail, payload, position, started_at, ended_at, updated_at, exit_code",
    Unchanged,
).legacy_export_order(68)]);

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Error, NOW, handover, invalid, log, name, named};
use crate::format::add_column_if_missing;

/// A task's stored output keeps its last this-many bytes (`ChatBackgroundTask::
/// output_truncated` says the start was dropped).
pub const BACKGROUND_TASK_OUTPUT_LIMIT: usize = 256 * 1024;

/// Title, command, summary and detail are cut to this many characters when stored.
pub const BACKGROUND_TASK_TEXT_LIMIT: usize = 4_000;

/// Run IDs a task remembers having left behind.
const EARLIER_RUNS_KEPT: usize = 32;

/// What a background task is. Product copy: Shell, Monitor, MCP task, Workflow,
/// Long-running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskKind {
    /// A shell command (Claude `local_bash`, a Codex terminal, an Antigravity `execute`).
    Command,
    /// A persistent watcher that reports lines as events.
    Monitor,
    /// A backgrounded MCP tool call.
    McpTask,
    Workflow,
    /// A long-running process meant to keep running.
    Daemon,
    Other,
}

impl BackgroundTaskKind {
    pub const ALL: [Self; 6] = [
        Self::Command,
        Self::Monitor,
        Self::McpTask,
        Self::Workflow,
        Self::Daemon,
        Self::Other,
    ];

    /// The stable stored form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Monitor => "monitor",
            Self::McpTask => "mcp_task",
            Self::Workflow => "workflow",
            Self::Daemon => "daemon",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// Finite work that holds a Chat in Monitoring while it runs. A monitor or daemon
    /// is a quiet indicator only, and `other` is not assumed to finish.
    pub const fn holds_monitoring(self) -> bool {
        matches!(self, Self::Command | Self::McpTask | Self::Workflow)
    }
}

/// How a background task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskState {
    Running,
    Completed,
    Failed,
    Stopped,
    /// ticketd quit while it ran: nothing says whether it still does.
    Lost,
}

impl BackgroundTaskState {
    pub const ALL: [Self; 5] = [
        Self::Running,
        Self::Completed,
        Self::Failed,
        Self::Stopped,
        Self::Lost,
    ];

    /// The stable stored form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Lost => "lost",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == value)
    }

    pub const fn is_live(self) -> bool {
        matches!(self, Self::Running)
    }
}

/// Who stopped a stopped task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundTaskStopper {
    Person,
    /// ticketd stopped it on its own (a cascade such as Quit); `stop_reason` says why.
    Ticketd,
    MainAgent,
    Harness,
}

/// A background task of a Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatBackgroundTask {
    pub id: String,
    /// The harness's ID for it, unique within the Chat.
    pub native_id: String,
    /// The harness's ID for the latest run, when it names runs.
    pub run_id: Option<String>,
    pub kind: BackgroundTaskKind,
    /// The native ID of the sub-agent that owns it; `None` for the Main Chat.
    pub owner: Option<String>,
    /// The Step (a `chat_tools` ID) that started it, when the harness said.
    pub tool_id: Option<String>,
    pub turn_id: Option<String>,
    pub state: BackgroundTaskState,
    pub stopped_by: Option<BackgroundTaskStopper>,
    /// For `Ticketd`: the host's stop reason key (`turned_off`, `quit`, ...).
    pub stop_reason: Option<String>,
    pub title: Option<String>,
    pub command: Option<String>,
    pub summary: Option<String>,
    /// The path the harness reported for its log (Claude, at the end).
    pub output_file: Option<String>,
    /// The last [`BACKGROUND_TASK_OUTPUT_LIMIT`] bytes of output ticketd was told.
    pub output_preview: String,
    /// What the harness said went wrong, for a task that failed.
    pub detail: Option<String>,
    /// The exit code the harness reported when it ended (Codex, Antigravity; not Claude).
    pub exit_code: Option<i32>,
    pub payload: String,
    /// Orders the task among the Chat's changes (when it first appeared).
    pub position: i64,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub updated_at: String,
}

impl ChatBackgroundTask {
    fn payload_map(&self) -> Map<String, Value> {
        serde_json::from_str(&self.payload).unwrap_or_default()
    }

    /// Every output byte appended to this run, including the ones the preview dropped.
    pub fn output_bytes(&self) -> u64 {
        self.payload_map()
            .get("output_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(self.output_preview.len() as u64)
    }

    /// Earlier output was dropped to keep the preview in bounds.
    pub fn output_truncated(&self) -> bool {
        self.output_bytes() > self.output_preview.len() as u64
    }

    /// Whether the task already left this run behind for a newer one.
    pub fn left_run(&self, run: &str) -> bool {
        self.earlier_runs().iter().any(|earlier| earlier == run)
    }

    fn earlier_runs(&self) -> Vec<String> {
        earlier_runs(&self.payload_map())
    }
}

fn earlier_runs(payload: &Map<String, Value>) -> Vec<String> {
    payload
        .get("earlier_runs")
        .and_then(Value::as_array)
        .map(|runs| {
            runs.iter()
                .filter_map(|run| run.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The retained run IDs needed to classify new background task frames.
#[derive(Default)]
pub struct ChatBackgroundTaskRuns {
    run_id: Option<String>,
    earlier_runs: Vec<String>,
    ended: bool,
}

impl ChatBackgroundTaskRuns {
    pub fn run_id(&self) -> Option<&str> {
        self.run_id.as_deref()
    }

    pub fn start(&mut self, incoming: Option<String>) -> bool {
        match classify_start(
            self.run_id.as_deref(),
            self.ended,
            incoming.as_deref(),
            |run| self.earlier_runs.iter().any(|earlier| earlier == run),
        ) {
            Run::Late => return false,
            Run::Current if self.ended => return false,
            Run::Current => {
                if self.run_id.is_none() {
                    self.run_id = incoming;
                }
            }
            Run::Newer => {
                if let Some(old) = std::mem::replace(&mut self.run_id, incoming) {
                    if self.earlier_runs.len() >= EARLIER_RUNS_KEPT {
                        self.earlier_runs.remove(0);
                    }
                    self.earlier_runs.push(old);
                }
            }
        }
        self.ended = false;
        true
    }

    pub fn observe_run(&mut self, incoming: Option<&str>) {
        if self.run_id.is_none()
            && let Some(incoming) = incoming
            && !self.earlier_runs.iter().any(|earlier| earlier == incoming)
        {
            self.run_id = Some(incoming.to_owned());
        }
    }

    pub fn end(&mut self, incoming: Option<String>) {
        if !self.ended
            && matches!(
                classify_run(self.run_id.as_deref(), incoming.as_deref(), |run| self
                    .earlier_runs
                    .iter()
                    .any(|earlier| earlier == run)),
                Run::Current
            )
        {
            self.observe_run(incoming.as_deref());
            self.ended = true;
        }
    }

    pub fn ignores_snapshot(&self, incoming: Option<&str>) -> bool {
        incoming.is_some_and(|run| self.earlier_runs.iter().any(|earlier| earlier == run))
            || (self.ended && incoming.is_none_or(|run| self.run_id() == Some(run)))
    }
}

pub(super) fn read_runs(
    connection: &Connection,
    chat_id: &str,
) -> Result<std::collections::HashMap<String, ChatBackgroundTaskRuns>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT native_id, run_id, state, payload FROM chat_background_tasks
         WHERE chat_id = ?1 AND position > ?2",
    )?;
    let since = handover::program_position(connection, chat_id)?;
    let rows = statement.query_map(params![chat_id, since], |row| {
        let state: String = row.get(2)?;
        let payload: String = row.get(3)?;
        let payload: Map<String, Value> = serde_json::from_str(&payload).unwrap_or_default();
        Ok((
            row.get(0)?,
            ChatBackgroundTaskRuns {
                run_id: row.get(1)?,
                ended: state != BackgroundTaskState::Running.as_str(),
                earlier_runs: earlier_runs(&payload),
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What a harness observation does to a task record. See [`super::ChatObservation`].
pub(super) enum Change<'a> {
    Started {
        native_id: &'a str,
        run_id: Option<&'a str>,
        kind: BackgroundTaskKind,
        owner: Option<&'a str>,
        tool_id: Option<&'a str>,
        turn_id: Option<&'a str>,
        title: Option<&'a str>,
        command: Option<&'a str>,
        output_file: Option<&'a str>,
    },
    Updated {
        native_id: &'a str,
        run_id: Option<&'a str>,
        title: Option<&'a str>,
        summary: Option<&'a str>,
        tool_id: Option<&'a str>,
        output_file: Option<&'a str>,
    },
    Output {
        native_id: &'a str,
        run_id: Option<&'a str>,
        text: &'a str,
        dropped_bytes: u64,
    },
    Ended {
        native_id: &'a str,
        run_id: Option<&'a str>,
        state: BackgroundTaskState,
        stopped_by: Option<BackgroundTaskStopper>,
        stop_reason: Option<&'a str>,
        summary: Option<&'a str>,
        detail: Option<&'a str>,
        exit_code: Option<i32>,
        output_file: Option<&'a str>,
    },
}

/// Format 126: the task table and the Chat's notice of tasks that lost contact. Like every
/// migration step it may run again.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS chat_background_tasks (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), native_id TEXT NOT NULL, run_id TEXT, kind TEXT NOT NULL, owner_sub_agent_id TEXT, tool_id TEXT, turn_id TEXT REFERENCES chat_turns(id), state TEXT NOT NULL, stopped_by TEXT, stop_reason TEXT, title TEXT, command TEXT, summary TEXT, output_file TEXT, output_preview TEXT NOT NULL DEFAULT '', detail TEXT, payload TEXT NOT NULL DEFAULT '{{}}', position INTEGER NOT NULL UNIQUE, started_at TEXT NOT NULL DEFAULT ({NOW}), ended_at TEXT, updated_at TEXT NOT NULL DEFAULT ({NOW}), exit_code INTEGER, UNIQUE(chat_id, native_id));
         CREATE INDEX IF NOT EXISTS chat_background_tasks_chat ON chat_background_tasks(chat_id, position);"
    ))?;
    // The tasks that lost contact and the next message has not told the harness about (a
    // JSON array of native IDs).
    add_column_if_missing(connection, "chats", "background_restart_notice", "TEXT")
}

pub(super) fn record_id(chat_id: &str, native_id: &str) -> String {
    format!("{chat_id}:background-task:{native_id}")
}

const COLUMNS: &str = "id, native_id, run_id, kind, owner_sub_agent_id, tool_id, turn_id, state, stopped_by, stop_reason, title, command, summary, output_file, output_preview, detail, payload, position, started_at, ended_at, updated_at, exit_code";

fn from_row(row: &Row<'_>) -> rusqlite::Result<ChatBackgroundTask> {
    Ok(ChatBackgroundTask {
        id: row.get(0)?,
        native_id: row.get(1)?,
        run_id: row.get(2)?,
        kind: named(row, 3)?,
        owner: row.get(4)?,
        tool_id: row.get(5)?,
        turn_id: row.get(6)?,
        state: named(row, 7)?,
        stopped_by: row
            .get::<_, Option<String>>(8)?
            .map(|value| {
                serde_json::from_value(Value::String(value)).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        8,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })
            })
            .transpose()?,
        stop_reason: row.get(9)?,
        title: row.get(10)?,
        command: row.get(11)?,
        summary: row.get(12)?,
        output_file: row.get(13)?,
        output_preview: row.get(14)?,
        detail: row.get(15)?,
        payload: row.get(16)?,
        position: row.get(17)?,
        started_at: row.get(18)?,
        ended_at: row.get(19)?,
        updated_at: row.get(20)?,
        exit_code: row.get(21)?,
    })
}

/// One task, by its record ID.
pub(super) fn read_record(
    connection: &Connection,
    id: &str,
) -> Result<Option<ChatBackgroundTask>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM chat_background_tasks WHERE id = ?1"
        ))?
        .query_row([id], from_row)
        .optional()?)
}

/// Multiple tasks by record ID in one cached query.
pub(super) fn read_records_by_ids(
    connection: &Connection,
    ids: &[&str],
) -> Result<std::collections::HashMap<String, ChatBackgroundTask>, Error> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let json = serde_json::to_string(ids)?;
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM chat_background_tasks
         WHERE id IN (SELECT value FROM json_each(?1))"
    ))?;
    let tasks = statement
        .query_map([&json], |row| {
            let task = from_row(row)?;
            Ok((task.id.clone(), task))
        })?
        .collect::<Result<_, _>>()?;
    Ok(tasks)
}

/// Every task of the Chat, oldest first.
pub(super) fn read_all(
    connection: &Connection,
    chat_id: &str,
) -> Result<Vec<ChatBackgroundTask>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM chat_background_tasks WHERE chat_id = ?1 ORDER BY position"
    ))?;
    Ok(statement
        .query_map([chat_id], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

fn bounded(text: Option<&str>) -> Option<&str> {
    text.map(|text| {
        if text.len() <= BACKGROUND_TASK_TEXT_LIMIT {
            text
        } else {
            match text.char_indices().nth(BACKGROUND_TASK_TEXT_LIMIT) {
                Some((idx, _)) => &text[..idx],
                None => text,
            }
        }
    })
}

/// How a frame's run relates to the task's latest.
enum Run {
    /// The latest run (or the frame names none, or the task's run was still unnamed).
    Current,
    /// A run the task already left behind.
    Late,
    /// A run never seen: a newer one.
    Newer,
}

struct TaskMeta {
    id: String,
    run_id: Option<String>,
    state: BackgroundTaskState,
    payload: String,
}

impl TaskMeta {
    fn payload_map(&self) -> Map<String, Value> {
        serde_json::from_str(&self.payload).unwrap_or_default()
    }

    fn earlier_runs(&self) -> Vec<String> {
        earlier_runs(&self.payload_map())
    }

    fn left_run(&self, run: &str) -> bool {
        self.earlier_runs().iter().any(|earlier| earlier == run)
    }
}

fn read_meta(connection: &Connection, id: &str) -> Result<Option<TaskMeta>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT id, run_id, state, payload FROM chat_background_tasks WHERE id = ?1",
        )?
        .query_row([id], |row| {
            Ok(TaskMeta {
                id: row.get(0)?,
                run_id: row.get(1)?,
                state: named(row, 2)?,
                payload: row.get(3)?,
            })
        })
        .optional()?)
}

fn relation(task: &TaskMeta, incoming: Option<&str>) -> Run {
    classify_run(task.run_id.as_deref(), incoming, |run| task.left_run(run))
}

fn classify_run(
    current: Option<&str>,
    incoming: Option<&str>,
    is_earlier: impl FnOnce(&str) -> bool,
) -> Run {
    let Some(incoming) = incoming else {
        return Run::Current;
    };
    if current == Some(incoming) {
        return Run::Current;
    }
    // A remembered run stays late even when the task's current run has no name.
    if is_earlier(incoming) {
        return Run::Late;
    }
    match current {
        None => Run::Current,
        Some(_) => Run::Newer,
    }
}

fn classify_start(
    current: Option<&str>,
    ended: bool,
    incoming: Option<&str>,
    is_earlier: impl FnOnce(&str) -> bool,
) -> Run {
    match classify_run(current, incoming, is_earlier) {
        // An unnamed start continues a running task and starts over an ended one.
        // A named start over an ended unnamed run also begins a new run.
        Run::Current if ended && (incoming.is_none() || current.is_none()) => Run::Newer,
        run => run,
    }
}

fn payload_with(task: &TaskMeta, change: impl FnOnce(&mut Map<String, Value>)) -> String {
    let mut payload = task.payload_map();
    change(&mut payload);
    Value::Object(payload).to_string()
}

fn touch(connection: &Connection, chat_id: &str, record: &str) -> Result<i64, Error> {
    log(connection, chat_id, "background_task", record)
}

fn read_meta_by_native(
    connection: &Connection,
    chat_id: &str,
    native_id: &str,
) -> Result<Option<TaskMeta>, Error> {
    read_meta(connection, &record_id(chat_id, native_id))
}

/// A task ID belongs to the program that gave it. A task from before the last handover
/// moves to an ID of its own when the next program uses that ID, so each Turn keeps its
/// task. It has ended: nobody stops it by ID any more.
fn set_aside(connection: &Connection, chat_id: &str, native_id: &str) -> Result<(), Error> {
    let since = handover::program_position(connection, chat_id)?;
    let record = record_id(chat_id, native_id);
    let moved: Option<String> = connection
        .prepare_cached(
            "UPDATE chat_background_tasks
             SET id = id || ':' || position, native_id = native_id || ':' || position
             WHERE id = ?1 AND position < ?2 RETURNING id",
        )?
        .query_row(params![record, since], |row| row.get(0))
        .optional()?;
    if let Some(moved) = moved {
        touch(connection, chat_id, &moved)?;
    }
    Ok(())
}

/// Applies one observation to the Chat's background tasks.
pub(super) fn observe(
    connection: &Connection,
    chat_id: &str,
    change: Change<'_>,
) -> Result<(), Error> {
    let (Change::Started { native_id, .. }
    | Change::Updated { native_id, .. }
    | Change::Output { native_id, .. }
    | Change::Ended { native_id, .. }) = &change;
    set_aside(connection, chat_id, native_id)?;
    match change {
        Change::Started {
            native_id,
            run_id,
            kind,
            owner,
            tool_id,
            turn_id,
            title,
            command,
            output_file,
        } => {
            if let Some(turn_id) = turn_id {
                super::require_turn(connection, chat_id, turn_id)?;
            }
            let record = record_id(chat_id, native_id);
            let (title, command) = (bounded(title), bounded(command));
            let Some(task) = read_meta(connection, &record)? else {
                let position = touch(connection, chat_id, &record)?;
                connection
                    .prepare_cached(
                        "INSERT INTO chat_background_tasks (id, chat_id, native_id, run_id, kind, owner_sub_agent_id, tool_id, turn_id, state, title, command, output_file, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'running', ?9, ?10, ?11, ?12)",
                    )?
                    .execute(params![record, chat_id, native_id, run_id, kind.as_str(), owner, tool_id, turn_id, title, command, output_file, position])?;
                return Ok(());
            };
            let run = classify_start(
                task.run_id.as_deref(),
                !task.state.is_live(),
                run_id,
                |run| task.left_run(run),
            );
            match run {
                Run::Late => return Ok(()),
                Run::Current => {
                    // The same run announced again changes nothing but what was unknown, and
                    // what kind of task it is: a first report (a snapshot) may have guessed.
                    connection
                        .prepare_cached(
                            "UPDATE chat_background_tasks SET kind = ?8, run_id = COALESCE(run_id, ?2), owner_sub_agent_id = COALESCE(owner_sub_agent_id, ?3), tool_id = COALESCE(tool_id, ?4), title = COALESCE(title, ?5), command = COALESCE(command, ?6), output_file = COALESCE(output_file, ?7) WHERE id = ?1",
                        )?
                        .execute(params![record, run_id, owner, tool_id, title, command, output_file, kind.as_str()])?;
                    touch(connection, chat_id, &record)?;
                }
                _ => {
                    // A newer run replaces the old one; the old run's ID is remembered so
                    // its late frames are dropped.
                    let payload = payload_with(&task, |payload| {
                        let mut earlier = task.earlier_runs();
                        earlier.extend(task.run_id.clone());
                        let skip = earlier.len().saturating_sub(EARLIER_RUNS_KEPT);
                        payload.clear();
                        payload
                            .insert("earlier_runs".into(), Value::from(earlier[skip..].to_vec()));
                    });
                    connection
                        .prepare_cached(&format!(
                            "UPDATE chat_background_tasks SET run_id = ?2, kind = ?3, owner_sub_agent_id = ?4, tool_id = ?5, turn_id = ?6, state = 'running', stopped_by = NULL, stop_reason = NULL, title = ?7, command = ?8, summary = NULL, output_file = ?9, output_preview = '', detail = NULL, exit_code = NULL, payload = ?10, started_at = {NOW}, ended_at = NULL, updated_at = {NOW} WHERE id = ?1"
                        ))?
                        .execute(params![record, run_id, kind.as_str(), owner, tool_id, turn_id, title, command, output_file, payload])?;
                    touch(connection, chat_id, &record)?;
                    // Running again: there is nothing to tell about it.
                    forget(connection, chat_id, native_id)?;
                }
            }
            Ok(())
        }
        Change::Updated {
            native_id,
            run_id,
            title,
            summary,
            tool_id,
            output_file,
        } => {
            let Some(task) = read_meta_by_native(connection, chat_id, native_id)? else {
                return Ok(());
            };
            if !matches!(relation(&task, run_id), Run::Current) {
                return Ok(());
            }
            connection
                .prepare_cached(&format!(
                    "UPDATE chat_background_tasks SET run_id = COALESCE(run_id, ?2), title = COALESCE(?3, title), summary = COALESCE(?4, summary), tool_id = COALESCE(?5, tool_id), output_file = COALESCE(?6, output_file), updated_at = {NOW} WHERE id = ?1"
                ))?
                .execute(params![task.id, run_id, bounded(title), bounded(summary), tool_id, output_file])?;
            touch(connection, chat_id, &task.id)?;
            Ok(())
        }
        Change::Output {
            native_id,
            run_id,
            text,
            dropped_bytes,
        } => {
            if text.is_empty() {
                return Ok(());
            }
            let id = record_id(chat_id, native_id);
            let Some((id, current_run, prior_preview_len, payload_raw)) = connection
                .prepare_cached(
                    "SELECT id, run_id, length(CAST(output_preview AS BLOB)), payload
                         FROM chat_background_tasks WHERE id = ?1",
                )?
                .query_row([&id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, u64>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })
                .optional()?
            else {
                return Ok(());
            };
            let mut payload: Map<String, Value> =
                serde_json::from_str(&payload_raw).unwrap_or_default();
            let run = classify_run(current_run.as_deref(), run_id, |incoming| {
                payload
                    .get("earlier_runs")
                    .and_then(Value::as_array)
                    .is_some_and(|runs| {
                        runs.iter()
                            .any(|earlier| earlier.as_str() == Some(incoming))
                    })
            });
            if !matches!(run, Run::Current) {
                return Ok(());
            }
            let was_empty = prior_preview_len == 0;
            let total = payload
                .get("output_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(prior_preview_len)
                .saturating_add(dropped_bytes)
                .saturating_add(text.len() as u64);
            payload.insert("output_bytes".into(), Value::from(total));
            let payload_json = Value::Object(payload).to_string();
            let overwrite = dropped_bytes > 0 || text.len() >= BACKGROUND_TASK_OUTPUT_LIMIT;
            if overwrite {
                // Bytes dropped before this text leave a gap: what was kept before it would sit
                // at the wrong offsets, so the preview starts again after the gap.
                let preview = if text.len() > BACKGROUND_TASK_OUTPUT_LIMIT {
                    let mut start = text.len() - BACKGROUND_TASK_OUTPUT_LIMIT;
                    while !text.is_char_boundary(start) {
                        start += 1;
                    }
                    &text[start..]
                } else {
                    text
                };
                connection
                    .prepare_cached(&format!(
                        "UPDATE chat_background_tasks SET output_preview = ?2, payload = ?3, updated_at = {NOW} WHERE id = ?1"
                    ))?
                    .execute(params![id, preview, payload_json])?;
            } else if prior_preview_len.saturating_add(text.len() as u64)
                <= BACKGROUND_TASK_OUTPUT_LIMIT as u64
            {
                connection
                    .prepare_cached(&format!(
                        "UPDATE chat_background_tasks SET output_preview = output_preview || ?2, payload = ?3, updated_at = {NOW} WHERE id = ?1"
                    ))?
                    .execute(params![id, text, payload_json])?;
            } else {
                let mut output_preview: String = connection
                    .prepare_cached(
                        "SELECT output_preview FROM chat_background_tasks WHERE id = ?1",
                    )?
                    .query_row([&id], |row| row.get(0))?;
                let total_len = output_preview.len() + text.len();
                if total_len > BACKGROUND_TASK_OUTPUT_LIMIT {
                    let mut drop_prefix = total_len - BACKGROUND_TASK_OUTPUT_LIMIT;
                    while !output_preview.is_char_boundary(drop_prefix) {
                        drop_prefix += 1;
                    }
                    output_preview.drain(..drop_prefix);
                }
                output_preview.push_str(text);
                connection
                    .prepare_cached(&format!(
                        "UPDATE chat_background_tasks SET output_preview = ?2, payload = ?3, updated_at = {NOW} WHERE id = ?1"
                    ))?
                    .execute(params![id, output_preview, payload_json])?;
            }
            // Followers read the text on demand; they only learn that there is some.
            if was_empty {
                touch(connection, chat_id, &id)?;
            }
            Ok(())
        }
        Change::Ended {
            native_id,
            run_id,
            state,
            stopped_by,
            stop_reason,
            summary,
            detail,
            exit_code,
            output_file,
        } => {
            if state.is_live() {
                return Err(invalid("a background task cannot end as running"));
            }
            let Some(task) = read_meta_by_native(connection, chat_id, native_id)? else {
                return Ok(());
            };
            // An end settles a task once: a trailing frame cannot change the outcome.
            if !task.state.is_live() || !matches!(relation(&task, run_id), Run::Current) {
                return Ok(());
            }
            let stopped_by = stopped_by
                .filter(|_| state == BackgroundTaskState::Stopped)
                .map(name)
                .transpose()?;
            connection
                .prepare_cached(&format!(
                    "UPDATE chat_background_tasks SET run_id = COALESCE(run_id, ?2), state = ?3, stopped_by = ?4, stop_reason = ?5, summary = COALESCE(?6, summary), detail = ?7, output_file = COALESCE(?8, output_file), exit_code = ?9, ended_at = {NOW}, updated_at = {NOW} WHERE id = ?1"
                ))?
                .execute(params![task.id, run_id, state.as_str(), stopped_by, stop_reason, bounded(summary), bounded(detail), output_file, exit_code])?;
            touch(connection, chat_id, &task.id)?;
            Ok(())
        }
    }
}

/// Contact with the harness was lost: nothing says whether a running task still does. The
/// Chat then holds a notice for the next message to tell the harness which ones.
pub(super) fn lose_contact(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let running: Vec<(String, String)> = {
        let mut statement = connection.prepare_cached(
            "SELECT id, native_id FROM chat_background_tasks WHERE chat_id = ?1 AND state = 'running' ORDER BY position",
        )?;
        statement
            .query_map([chat_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    if running.is_empty() {
        return Ok(());
    }
    let mut lost = Vec::with_capacity(running.len());
    for (id, native_id) in running {
        connection
            .prepare_cached(&format!(
                "UPDATE chat_background_tasks SET state = 'lost', ended_at = {NOW}, updated_at = {NOW} WHERE id = ?1"
            ))?
            .execute([&id])?;
        touch(connection, chat_id, &id)?;
        lost.push(native_id);
    }
    let mut notice = notice(connection, chat_id)?;
    notice.retain(|kept| !lost.contains(kept));
    // What was lost earlier and not told yet stays first.
    notice.extend(lost);
    set_notice(connection, chat_id, &notice)
}

/// The native IDs of the tasks the Chat holds a notice for, oldest first.
pub(super) fn notice(connection: &Connection, chat_id: &str) -> Result<Vec<String>, Error> {
    let kept: Option<String> = connection
        .prepare_cached("SELECT background_restart_notice FROM chats WHERE id = ?1")?
        .query_row([chat_id], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(kept
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

pub(super) fn set_notice(
    connection: &Connection,
    chat_id: &str,
    native_ids: &[String],
) -> Result<(), Error> {
    let text = (!native_ids.is_empty()).then(|| Value::from(native_ids).to_string());
    connection
        .prepare_cached("UPDATE chats SET background_restart_notice = ?2 WHERE id = ?1")?
        .execute(params![chat_id, text])?;
    log(connection, chat_id, "chat", chat_id)?;
    Ok(())
}

/// The task is not lost any more: the notice stops naming it.
fn forget(connection: &Connection, chat_id: &str, native_id: &str) -> Result<(), Error> {
    let kept = notice(connection, chat_id)?;
    if kept.iter().any(|id| id == native_id) {
        let kept: Vec<String> = kept.into_iter().filter(|id| id != native_id).collect();
        set_notice(connection, chat_id, &kept)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_have_stable_string_forms_that_round_trip() {
        let table = [
            (BackgroundTaskKind::Command, "command", true),
            (BackgroundTaskKind::Monitor, "monitor", false),
            (BackgroundTaskKind::McpTask, "mcp_task", true),
            (BackgroundTaskKind::Workflow, "workflow", true),
            (BackgroundTaskKind::Daemon, "daemon", false),
            (BackgroundTaskKind::Other, "other", false),
        ];
        for (kind, text, holds) in table {
            assert_eq!(kind.as_str(), text);
            assert_eq!(BackgroundTaskKind::parse(text), Some(kind));
            assert_eq!(kind.holds_monitoring(), holds, "{text}");
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{text}\""));
        }
        assert_eq!(BackgroundTaskKind::parse("job"), None);
    }

    #[test]
    fn states_have_stable_string_forms_that_round_trip() {
        let table = [
            (BackgroundTaskState::Running, "running"),
            (BackgroundTaskState::Completed, "completed"),
            (BackgroundTaskState::Failed, "failed"),
            (BackgroundTaskState::Stopped, "stopped"),
            (BackgroundTaskState::Lost, "lost"),
        ];
        for (state, text) in table {
            assert_eq!(state.as_str(), text);
            assert_eq!(BackgroundTaskState::parse(text), Some(state));
            assert_eq!(state.is_live(), text == "running");
            assert_eq!(
                serde_json::to_string(&state).unwrap(),
                format!("\"{text}\"")
            );
        }
        assert_eq!(BackgroundTaskState::parse("killed"), None);
    }
}
