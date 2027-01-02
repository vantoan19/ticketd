//! Sub-agents of a Chat (format 105): helper agents the Chat's harness starts by itself.
//!
//! A **sub-agent** is one record keyed by (Chat, native ID): Claude's task ID, Codex's
//! child thread ID, Antigravity's child conversation ID. It keeps the sub-agent that
//! started it (`parent`, for nesting), the Step that started it (`tool_id`), whether it
//! runs in the background, and the harness's own words about it as a JSON payload (the
//! description, type, prompt and model as the harness said them). Title, type and model
//! are read from the payload when a view is built, as Step kinds are, so nothing stored
//! here has to change when the wording does.
//!
//! Each time the harness starts or resumes it there is a **run**, a row of its own in the
//! Chat's history (it has a `position`, so it shows where it began). The record's status
//! is its latest observed live run's. An accepted direct input can also bring terminal
//! evidence for a run the host never followed live. That run belongs to the transcript
//! history and does not divide the Steps or approvals of the runs the host followed.
//!
//! The Steps and approvals a sub-agent owns are in `chat_tools` and `chat_interactions`
//! (`sub_agent_id` is the native ID); which run one belongs to is told by its position
//! between the runs' positions.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported(
        "chat_sub_agent_runs",
        "id, chat_id, sub_agent_id, position, run, native_run_id, turn_id, state, stopped_by, stop_reason, detail, started_at, ended_at, tool_id, terminal_only",
        Unchanged,
    ).legacy_export_order(67),
    Table::exported(
        "chat_sub_agents",
        "id, chat_id, native_id, parent_native_id, tool_id, background, payload, created_at",
        Unchanged,
    ).legacy_export_order(66),
]);

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Error, NOW, invalid, log, name, named};
use crate::format::add_column_if_missing;

/// How one run of a sub-agent stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSubAgentState {
    Running,
    Completed,
    Failed,
    /// Stopped: `ChatSubAgentRun::stopped_by` says by whom.
    Stopped,
    /// ticketd quit while it ran: nothing says whether it still does.
    Lost,
}

/// Who stopped a stopped run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSubAgentStopper {
    Person,
    Ticketd,
    MainAgent,
}

/// One run of a sub-agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSubAgentRun {
    pub id: String,
    /// Orders the run among the Chat's history.
    pub position: i64,
    /// The native ID of its sub-agent.
    pub sub_agent: String,
    /// 1 for the first run; a resume adds one.
    pub run: i64,
    /// The harness's own ID for the run, when it names runs.
    pub native_run_id: Option<String>,
    /// Observed only after ending, without following it as the current run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_only: bool,
    /// The turn that was active when the run began, if any.
    pub turn_id: Option<String>,
    /// For a run after the first, the Step that resumed it (the main agent's `SendMessage`);
    /// the first run's is the sub-agent's own `tool_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    pub state: ChatSubAgentState,
    pub stopped_by: Option<ChatSubAgentStopper>,
    /// For `Ticketd`: the host's stop reason key (`turned_off`, `time_limit`, ...).
    pub stop_reason: Option<String>,
    /// What the harness said went wrong, for a run that failed.
    pub detail: Option<String>,
    /// For terminal-only runs, the observation time also serves as the transcript timestamp.
    pub started_at: String,
    pub ended_at: Option<String>,
}

/// A sub-agent of a Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSubAgent {
    pub id: String,
    /// The harness's ID for it, unique within the Chat.
    pub native_id: String,
    /// The native ID of the sub-agent that started it; `None` when the main agent did.
    pub parent: Option<String>,
    /// The Step (a `chat_tools` ID) that started it, when the harness said.
    pub tool_id: Option<String>,
    /// It runs in the background: its work can outlast the turn it started in.
    pub background: bool,
    /// What the harness said about it, as one JSON object: `description`,
    /// `subagent_type`, `prompt`, `model` and reported `usage`. Merged as more is reported.
    pub payload: String,
    pub created_at: String,
    /// Every run, in observation order.
    pub runs: Vec<ChatSubAgentRun>,
}

impl ChatSubAgent {
    /// The most recent run followed live, which determines the sub-agent's status.
    pub fn latest(&self) -> Option<&ChatSubAgentRun> {
        self.runs.iter().rfind(|run| !run.terminal_only)
    }

    /// The live-followed run covering this record, or the first run for earlier Steps.
    pub fn run_at(&self, position: i64) -> Option<&ChatSubAgentRun> {
        let mut runs = self.runs.iter().filter(|run| !run.terminal_only);
        runs.clone()
            .rfind(|run| run.position <= position)
            .or_else(|| runs.next())
    }

    /// A string the harness reported about it, from the payload.
    pub fn said(&self, key: &str) -> Option<String> {
        let payload: Value = serde_json::from_str(&self.payload).ok()?;
        payload.get(key)?.as_str().map(str::to_owned)
    }
}

/// What a harness observation does to a sub-agent record. See [`super::ChatObservation`].
pub(super) enum Change<'a> {
    Started {
        native_id: &'a str,
        parent: Option<&'a str>,
        tool_id: Option<&'a str>,
        turn_id: Option<&'a str>,
        native_run_id: Option<&'a str>,
        background: bool,
        payload: &'a str,
    },
    Updated {
        native_id: &'a str,
        native_run_id: Option<&'a str>,
        background: Option<bool>,
        payload: Option<&'a str>,
    },
    Ended {
        native_id: &'a str,
        native_run_id: Option<&'a str>,
        state: ChatSubAgentState,
        stopped_by: Option<ChatSubAgentStopper>,
        stop_reason: Option<&'a str>,
        detail: Option<&'a str>,
    },
}

/// Format 105, with the sub-agent tables: they are part of the same step because format 105
/// has not been released. Like every migration step it may run again.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    // A sub-agent's messages: the column the Steps and approvals have, on the transcript.
    add_column_if_missing(connection, "chat_messages", "sub_agent_id", "TEXT")?;
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS chat_sub_agents (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), native_id TEXT NOT NULL, parent_native_id TEXT, tool_id TEXT, background INTEGER NOT NULL DEFAULT 0, payload TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT ({NOW}), UNIQUE(chat_id, native_id));
         CREATE TABLE IF NOT EXISTS chat_sub_agent_runs (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), sub_agent_id TEXT NOT NULL REFERENCES chat_sub_agents(id), position INTEGER NOT NULL UNIQUE, run INTEGER NOT NULL, native_run_id TEXT, turn_id TEXT REFERENCES chat_turns(id), state TEXT NOT NULL, stopped_by TEXT, stop_reason TEXT, detail TEXT, started_at TEXT NOT NULL DEFAULT ({NOW}), ended_at TEXT, UNIQUE(sub_agent_id, run));
         CREATE INDEX IF NOT EXISTS chat_sub_agents_chat ON chat_sub_agents(chat_id);
         CREATE INDEX IF NOT EXISTS chat_sub_agent_runs_chat ON chat_sub_agent_runs(chat_id, position);"
    ))?;
    // A turn the person did not start says who did, and a Stop of sub-agents with no turn
    // says how many it stopped (it is a notice with a count).
    for (table, column, definition) in [
        ("chat_turns", "origin_by", "TEXT"),
        ("chat_turns", "origin_sub_agent", "TEXT"),
        ("chat_notices", "sub_agents_stopped", "INTEGER"),
        // The sub-agents that lost contact and the next message has not told the harness
        // about (a JSON array of native IDs), and what a message told it.
        ("chats", "restart_notice", "TEXT"),
        ("chat_messages", "note", "TEXT"),
        // The Step that resumed a run after the first.
        ("chat_sub_agent_runs", "tool_id", "TEXT"),
    ] {
        add_column_if_missing(connection, table, column, definition)?;
    }
    Ok(())
}

pub(super) fn record_id(chat_id: &str, native_id: &str) -> String {
    format!("{chat_id}:sub-agent:{native_id}")
}

const RUN_COLUMNS: &str = "id, position, sub_agent_id, run, native_run_id, turn_id, state, stopped_by, stop_reason, detail, started_at, ended_at, tool_id, terminal_only";

fn run_from_row(row: &Row<'_>) -> rusqlite::Result<ChatSubAgentRun> {
    Ok(ChatSubAgentRun {
        id: row.get(0)?,
        position: row.get(1)?,
        // The record's ID is replaced by its native ID by the reader.
        sub_agent: row.get(2)?,
        run: row.get(3)?,
        native_run_id: row.get(4)?,
        turn_id: row.get(5)?,
        state: named(row, 6)?,
        stopped_by: row
            .get::<_, Option<String>>(7)?
            .map(|value| {
                serde_json::from_value(Value::String(value)).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        7,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })
            })
            .transpose()?,
        stop_reason: row.get(8)?,
        detail: row.get(9)?,
        started_at: row.get(10)?,
        ended_at: row.get(11)?,
        tool_id: row.get(12)?,
        terminal_only: row.get(13)?,
    })
}

/// One run, by its ID.
pub(super) fn read_run(
    connection: &Connection,
    id: &str,
) -> Result<Option<ChatSubAgentRun>, Error> {
    let run = connection
        .prepare_cached(&format!(
            "SELECT {RUN_COLUMNS}, (SELECT native_id FROM chat_sub_agents WHERE id = sub_agent_id) FROM chat_sub_agent_runs WHERE id = ?1"
        ))?
        .query_row([id], |row| Ok((run_from_row(row)?, row.get::<_, String>(14)?)))
        .optional()?;
    Ok(run.map(|(mut run, native)| {
        run.sub_agent = native;
        run
    }))
}

/// Multiple runs by ID in one cached query.
pub(super) fn read_runs_by_ids(
    connection: &Connection,
    ids: &[&str],
) -> Result<Vec<ChatSubAgentRun>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let json = serde_json::to_string(ids)?;
    let mut statement = connection.prepare_cached(
        "SELECT r.id, r.position, r.sub_agent_id, r.run, r.native_run_id, r.turn_id, r.state,
                r.stopped_by, r.stop_reason, r.detail, r.started_at, r.ended_at, r.tool_id,
                r.terminal_only, a.native_id
         FROM chat_sub_agent_runs r
         JOIN chat_sub_agents a ON a.id = r.sub_agent_id
         WHERE r.id IN (SELECT value FROM json_each(?1))",
    )?;
    let runs = statement
        .query_map([&json], |row| {
            Ok((run_from_row(row)?, row.get::<_, String>(14)?))
        })?
        .map(|row| {
            row.map(|(mut run, native)| {
                run.sub_agent = native;
                run
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(runs)
}

fn read_runs(connection: &Connection, record: &str) -> Result<Vec<ChatSubAgentRun>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {RUN_COLUMNS}, (SELECT native_id FROM chat_sub_agents WHERE id = sub_agent_id) FROM chat_sub_agent_runs WHERE sub_agent_id = ?1 ORDER BY run"
    ))?;
    let runs = statement
        .query_map([record], |row| {
            Ok((run_from_row(row)?, row.get::<_, String>(14)?))
        })?
        .map(|row| {
            row.map(|(mut run, native)| {
                run.sub_agent = native;
                run
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(runs)
}

fn record_from_row(row: &Row<'_>) -> rusqlite::Result<ChatSubAgent> {
    Ok(ChatSubAgent {
        id: row.get(0)?,
        native_id: row.get(1)?,
        parent: row.get(2)?,
        tool_id: row.get(3)?,
        background: row.get(4)?,
        payload: row.get(5)?,
        created_at: row.get(6)?,
        runs: Vec::new(),
    })
}

const RECORD_COLUMNS: &str =
    "id, native_id, parent_native_id, tool_id, background, payload, created_at";

/// One sub-agent with its runs, by its record ID.
pub(super) fn read_record(
    connection: &Connection,
    id: &str,
) -> Result<Option<ChatSubAgent>, Error> {
    let record = connection
        .prepare_cached(&format!(
            "SELECT {RECORD_COLUMNS} FROM chat_sub_agents WHERE id = ?1"
        ))?
        .query_row([id], record_from_row)
        .optional()?;
    record
        .map(|mut record| {
            record.runs = read_runs(connection, &record.id)?;
            Ok(record)
        })
        .transpose()
}

/// Multiple sub-agents with their runs, by record ID, in two cached queries.
pub(super) fn read_records_by_ids(
    connection: &Connection,
    ids: &[&str],
) -> Result<std::collections::HashMap<String, ChatSubAgent>, Error> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let json = serde_json::to_string(ids)?;
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {RECORD_COLUMNS} FROM chat_sub_agents
         WHERE id IN (SELECT value FROM json_each(?1))"
    ))?;
    let mut records: std::collections::HashMap<String, ChatSubAgent> = statement
        .query_map([&json], |row| {
            let record = record_from_row(row)?;
            Ok((record.id.clone(), record))
        })?
        .collect::<Result<_, _>>()?;
    if records.is_empty() {
        return Ok(records);
    }
    let mut runs_stmt = connection.prepare_cached(&format!(
        "SELECT {RUN_COLUMNS} FROM chat_sub_agent_runs
         WHERE sub_agent_id IN (SELECT value FROM json_each(?1))
         ORDER BY sub_agent_id, run"
    ))?;
    for run in runs_stmt.query_map([&json], run_from_row)? {
        let mut run = run?;
        if let Some(record) = records.get_mut(&run.sub_agent) {
            run.sub_agent.clone_from(&record.native_id);
            record.runs.push(run);
        }
    }
    Ok(records)
}

/// Every sub-agent of the Chat, oldest first, each with its runs.
pub(super) fn read_all(connection: &Connection, chat_id: &str) -> Result<Vec<ChatSubAgent>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {RECORD_COLUMNS} FROM chat_sub_agents WHERE chat_id = ?1 ORDER BY rowid"
    ))?;
    let mut records = statement
        .query_map([chat_id], record_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    if records.is_empty() {
        return Ok(records);
    }
    let mut runs_stmt = connection.prepare_cached(&format!(
        "SELECT {RUN_COLUMNS} FROM chat_sub_agent_runs WHERE chat_id = ?1 ORDER BY sub_agent_id, run"
    ))?;
    let mut by_agent: std::collections::HashMap<String, Vec<ChatSubAgentRun>> =
        std::collections::HashMap::new();
    for run in runs_stmt.query_map([chat_id], run_from_row)? {
        let run = run?;
        by_agent.entry(run.sub_agent.clone()).or_default().push(run);
    }
    for record in &mut records {
        if let Some(mut runs) = by_agent.remove(&record.id) {
            for run in &mut runs {
                run.sub_agent.clone_from(&record.native_id);
            }
            record.runs = runs;
        }
    }
    Ok(records)
}

fn merged(kept: &str, incoming: &str, new_run: bool) -> Result<String, Error> {
    let mut payload: Map<String, Value> = serde_json::from_str(kept).unwrap_or_default();
    if new_run {
        payload.remove("usage");
    }
    let Value::Object(incoming) = serde_json::from_str(incoming)? else {
        return Err(invalid("a sub-agent's payload must be a JSON object"));
    };
    for (key, value) in incoming {
        if !value.is_null() {
            payload.insert(key, value);
        }
    }
    Ok(Value::Object(payload).to_string())
}

fn without_prompt(payload: &str) -> Result<String, Error> {
    let Value::Object(mut incoming) = serde_json::from_str(payload)? else {
        return Err(invalid("a sub-agent's payload must be a JSON object"));
    };
    incoming.remove("prompt");
    Ok(Value::Object(incoming).to_string())
}

/// The newest run of a record, with its record ID.
fn latest_run(
    connection: &Connection,
    record: &str,
    since: i64,
) -> Result<Option<ChatSubAgentRun>, Error> {
    let run = connection
        .prepare_cached(&format!(
            "SELECT {RUN_COLUMNS}, (SELECT native_id FROM chat_sub_agents WHERE id = sub_agent_id)
             FROM chat_sub_agent_runs
             WHERE sub_agent_id = ?1 AND position > ?2 AND terminal_only = 0
             ORDER BY run DESC LIMIT 1"
        ))?
        .query_row(params![record, since], |row| {
            Ok((run_from_row(row)?, row.get::<_, String>(14)?))
        })
        .optional()?;
    Ok(run.map(|(mut run, native)| {
        run.sub_agent = native;
        run
    }))
}

fn next_run_number(connection: &Connection, record: &str) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(MAX(run), 0) + 1 FROM chat_sub_agent_runs WHERE sub_agent_id = ?1",
        )?
        .query_row([record], |row| row.get(0))?)
}

/// Whether `incoming` is the run `latest` already is: the harness names runs and the names
/// match, or it names none and the run has not ended.
fn same_run(latest: &ChatSubAgentRun, incoming: Option<&str>) -> bool {
    match (latest.native_run_id.as_deref(), incoming) {
        (Some(kept), Some(incoming)) => kept == incoming,
        (None, None) => latest.state == ChatSubAgentState::Running,
        (None, Some(_)) => latest.state == ChatSubAgentState::Running,
        (Some(_), None) => latest.state == ChatSubAgentState::Running,
    }
}

/// Whether a frame naming run `incoming` is late: it names a run the record already left
/// behind or saw only after it ended. Runs are told apart by when they arrived, never by
/// comparing their IDs (a harness may name runs with random IDs).
fn late(
    connection: &Connection,
    record: &str,
    since: i64,
    latest: &ChatSubAgentRun,
    incoming: Option<&str>,
) -> Result<bool, Error> {
    let Some(incoming) = incoming else {
        return Ok(false);
    };
    if latest.native_run_id.as_deref() == Some(incoming) {
        return Ok(false);
    }
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_sub_agent_runs WHERE sub_agent_id = ?1 AND native_run_id = ?2 AND position > ?3 AND (run < ?4 OR terminal_only = 1))",
        )?
        .query_row(params![record, incoming, since, latest.run], |row| {
            row.get(0)
        })?)
}

fn touch_record(connection: &Connection, chat_id: &str, record: &str) -> Result<(), Error> {
    log(connection, chat_id, "sub_agent", record)?;
    Ok(())
}

/// Applies one observation to the Chat's sub-agents.
pub(super) fn observe(
    connection: &Connection,
    chat_id: &str,
    change: Change<'_>,
) -> Result<(), Error> {
    // A run from before a handover is another program's, whatever it was named.
    let since = super::handover::program_position(connection, chat_id)?;
    match change {
        Change::Started {
            native_id,
            parent,
            tool_id,
            turn_id,
            native_run_id,
            background,
            payload,
        } => {
            if let Some(turn_id) = turn_id {
                super::require_turn(connection, chat_id, turn_id)?;
            }
            let record = record_id(chat_id, native_id);
            let stored: Option<String> = connection
                .prepare_cached("SELECT payload FROM chat_sub_agents WHERE id = ?1")?
                .query_row([&record], |row| row.get(0))
                .optional()?;
            let latest = latest_run(connection, &record, since)?;
            if let Some(latest) = &latest
                && late(connection, &record, since, latest, native_run_id)?
            {
                // Output of a run the record already left: it changes nothing, not even
                // what the record says of the current run.
                return Ok(());
            }
            // What it was asked is what it was asked first: a resume says what to do next,
            // which the main agent's own Step shows.
            let payload = match &stored {
                Some(kept) => merged(
                    kept,
                    &without_prompt(payload)?,
                    latest
                        .as_ref()
                        .is_none_or(|run| !same_run(run, native_run_id)),
                )?,
                None => merged("{}", payload, true)?,
            };
            if stored.is_none() {
                connection
                    .prepare_cached(
                        "INSERT INTO chat_sub_agents (id, chat_id, native_id, parent_native_id, tool_id, background, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    )?
                    .execute(params![record, chat_id, native_id, parent, tool_id, background, payload])?;
            } else {
                // A sub-agent announced after its own frames were seen was first stored
                // without whose it is: the announcement fills in what was not known.
                connection
                    .prepare_cached(
                        "UPDATE chat_sub_agents SET background = ?2, payload = ?3, parent_native_id = COALESCE(parent_native_id, ?4), tool_id = COALESCE(tool_id, ?5) WHERE id = ?1",
                    )?
                    .execute(params![record, background, payload, parent, tool_id])?;
            }
            // The record first: a follower that reads a run knows whose it is.
            touch_record(connection, chat_id, &record)?;
            match latest {
                Some(latest) if same_run(&latest, native_run_id) => {
                    // A run that began unnamed learns its name: keep it, so a repeated end
                    // of this run is still recognised as late once a newer run starts. A
                    // name already stored is never replaced.
                    if latest.native_run_id.is_none() && native_run_id.is_some() {
                        connection
                            .prepare_cached(
                                "UPDATE chat_sub_agent_runs SET native_run_id = ?2 WHERE id = ?1 AND native_run_id IS NULL",
                            )?
                            .execute(params![latest.id, native_run_id])?;
                    }
                }
                _ => {
                    let run = next_run_number(connection, &record)?;
                    let id = format!("{record}:run-{run}");
                    let position = log(connection, chat_id, "sub_agent_run", &id)?;
                    connection
                        .prepare_cached(
                            "INSERT INTO chat_sub_agent_runs (id, chat_id, sub_agent_id, position, run, native_run_id, turn_id, tool_id, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'running')",
                        )?
                        .execute(params![
                            id,
                            chat_id,
                            record,
                            position,
                            run,
                            native_run_id,
                            turn_id,
                            tool_id.filter(|_| run > 1)
                        ])?;
                    // Resumed before the person wrote: there is nothing to tell about it.
                    forget(connection, chat_id, native_id)?;
                }
            }
            Ok(())
        }
        Change::Updated {
            native_id,
            native_run_id,
            background,
            payload,
        } => {
            let record = record_id(chat_id, native_id);
            let Some(stored) = connection
                .prepare_cached("SELECT payload FROM chat_sub_agents WHERE id = ?1")?
                .query_row([&record], |row| row.get::<_, String>(0))
                .optional()?
            else {
                return Ok(());
            };
            if let Some(latest) = latest_run(connection, &record, since)?
                && late(connection, &record, since, &latest, native_run_id)?
            {
                return Ok(());
            }
            let payload = match payload {
                Some(payload) => merged(&stored, payload, false)?,
                None => stored.clone(),
            };
            if payload == stored && background.is_none() {
                return Ok(());
            }
            connection
                .prepare_cached(
                    "UPDATE chat_sub_agents SET payload = ?2, background = COALESCE(?3, background) WHERE id = ?1",
                )?
                .execute(params![record, payload, background])?;
            touch_record(connection, chat_id, &record)
        }
        Change::Ended {
            native_id,
            native_run_id,
            state,
            stopped_by,
            stop_reason,
            detail,
        } => {
            if state == ChatSubAgentState::Running {
                return Err(invalid("a sub-agent run cannot end as running"));
            }
            let record = record_id(chat_id, native_id);
            let Some(latest) = latest_run(connection, &record, since)? else {
                return Ok(());
            };
            if latest.state != ChatSubAgentState::Running
                || late(connection, &record, since, &latest, native_run_id)?
            {
                return Ok(());
            }
            end_run(
                connection,
                chat_id,
                &record,
                &latest.id,
                (state, stopped_by, stop_reason, detail),
            )
        }
    }
}

/// How a run ended: its state, who stopped it, why ticketd stopped it, and what went wrong.
pub(super) type Ending<'a> = (
    ChatSubAgentState,
    Option<ChatSubAgentStopper>,
    Option<&'a str>,
    Option<&'a str>,
);

/// Keep the terminal outcome of an accepted input's run without changing the live run.
pub(super) fn record_terminal_input(
    connection: &Connection,
    chat_id: &str,
    native_id: &str,
    native_run_id: &str,
    (state, stopped_by, _, detail): Ending<'_>,
) -> Result<(), Error> {
    if state == ChatSubAgentState::Running {
        return Err(invalid("a sub-agent run cannot end as running"));
    }
    let record = record_id(chat_id, native_id);
    let since = super::handover::program_position(connection, chat_id)?;
    let known: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_sub_agent_runs WHERE sub_agent_id = ?1 AND native_run_id = ?2 AND position > ?3)",
        )?
        .query_row(params![record, native_run_id, since], |row| row.get(0))?;
    if known {
        return Ok(());
    }
    let run = next_run_number(connection, &record)?;
    let id = format!("{record}:run-{run}");
    touch_record(connection, chat_id, &record)?;
    let position = log(connection, chat_id, "sub_agent_run", &id)?;
    let stopped_by = stopped_by
        .filter(|_| state == ChatSubAgentState::Stopped)
        .map(name)
        .transpose()?;
    connection
        .prepare_cached(&format!(
            "INSERT INTO chat_sub_agent_runs (id, chat_id, sub_agent_id, position, run, native_run_id, state, stopped_by, detail, ended_at, terminal_only)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, {NOW}, 1)"
        ))?
        .execute(params![
            id, chat_id, record, position, run, native_run_id, name(state)?, stopped_by,
            end_detail(state, detail)
        ])?;
    Ok(())
}

fn end_detail(state: ChatSubAgentState, detail: Option<&str>) -> Option<String> {
    detail
        .filter(|_| state == ChatSubAgentState::Failed)
        .map(|detail| detail.chars().take(super::CHAT_NOTICE_LIMIT).collect())
}

fn end_run(
    connection: &Connection,
    chat_id: &str,
    record: &str,
    run: &str,
    (state, stopped_by, stop_reason, detail): Ending<'_>,
) -> Result<(), Error> {
    let stopped_by = match state {
        ChatSubAgentState::Stopped => stopped_by.map(name).transpose()?,
        _ => None,
    };
    let stop_reason = stopped_by.as_ref().and(stop_reason);
    let detail = end_detail(state, detail);
    connection
        .prepare_cached(&format!(
            "UPDATE chat_sub_agent_runs SET state = ?2, stopped_by = ?3, stop_reason = ?4, detail = ?5, ended_at = {NOW} WHERE id = ?1"
        ))?
        .execute(params![run, name(state)?, stopped_by, stop_reason, detail])?;
    // The record first: a follower that reads the run knows whose it is.
    touch_record(connection, chat_id, record)?;
    log(connection, chat_id, "sub_agent_run", run)?;
    capture_changes(connection, chat_id, record, run)
}

/// What the run changed in tickets, kept as the run's own record (as a turn keeps its
/// changes): the writes credited to this sub-agent by the Steps of this run.
fn capture_changes(
    connection: &Connection,
    chat_id: &str,
    record: &str,
    run: &str,
) -> Result<(), Error> {
    let (native_id, from, until): (String, i64, Option<i64>) = connection
        .prepare_cached(
            "SELECT a.native_id, r.position,
                    (SELECT MIN(o.position) FROM chat_sub_agent_runs o WHERE o.sub_agent_id = r.sub_agent_id AND o.run > r.run AND o.terminal_only = 0)
             FROM chat_sub_agent_runs r JOIN chat_sub_agents a ON a.id = r.sub_agent_id
             WHERE r.id = ?1 AND a.id = ?2",
        )?
        .query_row(params![run, record], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    let changes = super::credit::sub_agent_changes(connection, chat_id, &native_id, from, until)?;
    if changes.is_empty() {
        return Ok(());
    }
    super::observe(
        connection,
        chat_id,
        &super::ChatObservation::Tool {
            tool_id: format!("{run}:ticketd-changes"),
            turn_id: None,
            owner: super::ChatOwner::SubAgent { native_id },
            name: super::AGENT_CHANGES_RECORD_NAME.to_owned(),
            input: serde_json::to_string(&changes)?,
            state: super::ChatToolState::Completed,
            output: None,
        },
        None,
    )
}

/// A turn ended: the foreground sub-agent runs it started that still run end with it,
/// the way the turn ended. A run in the background outlasts the turn.
pub(super) fn end_turn(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    state: super::ChatTurnState,
    ending: Option<&str>,
) -> Result<(), Error> {
    use super::ChatTurnState as Turn;
    let (end, by, reason) = match (ending, state) {
        (Some("stopped_by_person"), _) => (
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Person),
            None,
        ),
        (Some(ending), _) if ending.starts_with("stopped_by_ticketd:") => (
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Ticketd),
            ending.strip_prefix("stopped_by_ticketd:"),
        ),
        (Some("contact_lost"), _) | (_, Turn::Unknown) => (ChatSubAgentState::Lost, None, None),
        (_, Turn::Failed) => (ChatSubAgentState::Failed, None, None),
        (_, Turn::Interrupted) => (
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Person),
            None,
        ),
        (_, Turn::Completed | Turn::Active) => (ChatSubAgentState::Completed, None, None),
    };
    let mut statement = connection.prepare_cached(
        "SELECT r.id, r.sub_agent_id FROM chat_sub_agent_runs r JOIN chat_sub_agents a ON a.id = r.sub_agent_id
         WHERE r.chat_id = ?1 AND r.turn_id = ?2 AND r.state = 'running' AND a.background = 0",
    )?;
    let running = statement
        .query_map(params![chat_id, turn_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (run, record) in running {
        end_run(connection, chat_id, &record, &run, (end, by, reason, None))?;
    }
    Ok(())
}

/// Contact with the harness was lost: nothing says whether a sub-agent still runs. The Chat
/// then holds a notice for the next message to tell the harness which ones.
pub(super) fn lose_contact(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let mut statement = connection.prepare_cached(
        "SELECT r.id, r.sub_agent_id, a.native_id FROM chat_sub_agent_runs r JOIN chat_sub_agents a ON a.id = r.sub_agent_id
         WHERE r.chat_id = ?1 AND r.state = 'running' ORDER BY r.position",
    )?;
    let running = statement
        .query_map([chat_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    let mut lost = Vec::new();
    for (run, record, native_id) in running {
        end_run(
            connection,
            chat_id,
            &record,
            &run,
            (ChatSubAgentState::Lost, None, None, None),
        )?;
        if !lost.contains(&native_id) {
            lost.push(native_id);
        }
    }
    if lost.is_empty() {
        return Ok(());
    }
    let mut notice = notice(connection, chat_id)?;
    notice.retain(|kept| !lost.contains(kept));
    // What was lost earlier and not told yet stays first.
    notice.extend(lost);
    set_notice(connection, chat_id, &notice)
}

/// The native IDs of the sub-agents the Chat holds a notice for, oldest first.
pub(super) fn notice(connection: &Connection, chat_id: &str) -> Result<Vec<String>, Error> {
    let kept: Option<String> = connection
        .prepare_cached("SELECT restart_notice FROM chats WHERE id = ?1")?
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
        .prepare_cached("UPDATE chats SET restart_notice = ?2 WHERE id = ?1")?
        .execute(params![chat_id, text])?;
    log(connection, chat_id, "chat", chat_id)?;
    Ok(())
}

/// The sub-agent is not lost any more: the notice stops naming it.
fn forget(connection: &Connection, chat_id: &str, native_id: &str) -> Result<(), Error> {
    let kept = notice(connection, chat_id)?;
    if kept.iter().any(|id| id == native_id) {
        let kept: Vec<String> = kept.into_iter().filter(|id| id != native_id).collect();
        set_notice(connection, chat_id, &kept)?;
    }
    Ok(())
}

/// What a sub-agent is called, from what the harness said about it: the first line of its
/// description, failing that the kind of sub-agent it is, each trimmed. The one rule the
/// row, the view, a ticket's label and what ticketd tells the main agent all follow.
pub fn sub_agent_title(native: &Value) -> Option<String> {
    let said = |key: &str| {
        native
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|said| !said.is_empty())
    };
    said("description")
        .and_then(|description| description.lines().next())
        .or_else(|| said("subagent_type"))
        .map(|title| title.trim().to_owned())
}

impl ChatSubAgent {
    /// What the harness called the work; see [`sub_agent_title`]. "Sub-agent" when it said
    /// nothing.
    pub fn title(&self) -> String {
        serde_json::from_str(&self.payload)
            .ok()
            .as_ref()
            .and_then(sub_agent_title)
            .unwrap_or_else(|| "Sub-agent".to_owned())
    }
}
