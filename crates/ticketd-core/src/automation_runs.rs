//! Runs of Automations, Workflow steps, and Plans, local to this device.
//! This module queues runs from the Workspace event log and starts them in event
//! order; `automation_advance` moves a started run along, and `automation_endings`
//! decides how it ends.

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[
    Table::exported(
        "automation_run_steps",
        "run_id, position, step_id, status, reason, chat_id, started_at, ended_at",
        Moves,
    ).legacy_export_order(72),
    Table::exported(
        "automation_runs",
        "id, automation_id, event_id, event, ticket_id, definition, status, reason, attention_cleared, created_at, started_at, ended_at",
        Moves,
    ).legacy_export_order(71),
    ],
    migrations: &[Migration {
        id: "automation-run-ownership",
        requires: &[],
        apply: migrate_ownership,
        tables: &[Table::exported(
            "automation_runs",
            "id, automation_id, event_id, event, ticket_id, definition, status, reason, attention_cleared, created_at, started_at, ended_at, step_id, plan_id, owner_name, by_hand, began_visit, visit, not_before, asked, outcome, looked_at",
            Moves,
        )],
    }],
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::automation_endings::{Cause, end, end_each};
use crate::automation_matching::{LOCAL_SOURCE, TicketFacts, event_kind, matches_trigger};
use crate::automation_schedule::due;
use crate::automations::{AutomationDefinition, Step, Trigger};
use crate::events::{WorkspaceEvent, WorkspaceEventType};
use crate::{Error, Workspace};

const RETENTION_DAYS: i64 = 90;
/// Events read from the log per query while matching.
const EVENT_BATCH: u32 = 500;
use crate::connector_calls::{AutomationConnectorEffect, automation::effects};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(untagged)]
pub enum AutomationRunAgain {
    Queued(Box<AutomationRun>),
    Review {
        connector_effects: Vec<AutomationConnectorEffect>,
    },
}

pub(crate) const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";
const OWNER_NAME: &str = "COALESCE(a.name, r.owner_name, p.name, 'Workflow step')";
/// A run needs the person from when it ends as Needs attention until they run it
/// again, take it over or dismiss it. Opening it changes nothing.
pub(crate) const NEEDS_YOU: &str = "status = 'needs_attention' AND attention_cleared = 0";
/// `attention_cleared` says how the person answered: 1 for anything but running it
/// again (and for every answer stored before the two were told apart), 2 for that.
pub(crate) const DISMISSED: i64 = 1;
const RAN_AGAIN: i64 = 2;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How the person answered a run that needed attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunAnswer {
    Dismissed,
    RanAgain,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationRunStatus {
    Queued,
    Running,
    Completed,
    NeedsAttention,
    /// The person replied in, or stopped, the run's Chat.
    TakenOver,
}

impl AutomationRunStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::NeedsAttention => "needs_attention",
            Self::TakenOver => "taken_over",
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The status of a step a run reached. A step with no record was not reached: it is
/// Waiting while the run is active and Not run once it has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationStepStatus {
    Running,
    Completed,
    Failed,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRunStep {
    pub step_id: String,
    pub status: AutomationStepStatus,
    /// Why it failed, in plain words.
    pub reason: Option<String>,
    /// The Chat of a Run agent step.
    pub chat_id: Option<String>,
    /// The run still owns that Chat, which keeps it out of the Chat list. It becomes
    /// an ordinary Chat when the person replies in it or stops it.
    pub chat_owned: bool,
    pub started_at: String,
    pub ended_at: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The ticket a run acts on, as it is called now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRunTicket {
    pub id: String,
    pub reference: String,
    pub title: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRun {
    pub id: String,
    // Empty for a Workflow step or Plan.
    pub automation_id: String,
    /// The Automation as it is called now, deleted or not.
    pub automation_name: String,
    /// The Workspace event that started it. `None` when a schedule or Run now did:
    /// nothing happened to a ticket, and the run has no ticket either.
    pub event: Option<WorkspaceEvent>,
    pub ticket: Option<AutomationRunTicket>,
    /// The Automation as it was when the run was created. The run executes this, so
    /// a later edit never changes a run.
    pub definition: AutomationDefinition,
    pub status: AutomationRunStatus,
    /// Why it needs attention.
    pub reason: Option<String>,
    /// It ended as Needs attention and the person has not yet run it again, taken
    /// it over or dismissed it.
    pub needs_you: bool,
    /// How the person answered it, once a Needs attention run no longer needs them.
    #[serde(default)]
    pub answer: Option<RunAnswer>,
    /// Its Automation has been deleted since, so it cannot be run again.
    #[serde(default)]
    pub automation_deleted: bool,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// The steps reached so far, in the order they ran.
    pub steps: Vec<AutomationRunStep>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A run as a list shows it: no definition, event or steps. The run view reads the
/// whole run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutomationRunSummary {
    pub id: String,
    // Empty for a Workflow step or Plan.
    pub automation_id: String,
    /// The Automation as it is called now.
    pub automation_name: String,
    pub status: AutomationRunStatus,
    /// Why it needs attention.
    pub reason: Option<String>,
    /// It needs attention and the person has not yet acted on it.
    pub needs_you: bool,
    /// How the person answered it, once it no longer needs them.
    pub answer: Option<RunAnswer>,
    /// Its Automation was deleted: it cannot be run again.
    pub automation_deleted: bool,
    pub ticket: Option<AutomationRunTicket>,
    pub created_at: String,
}

impl From<AutomationRun> for AutomationRunSummary {
    fn from(run: AutomationRun) -> Self {
        Self {
            id: run.id,
            automation_id: run.automation_id,
            automation_name: run.automation_name,
            status: run.status,
            reason: run.reason,
            needs_you: run.needs_you,
            answer: run.answer,
            automation_deleted: run.automation_deleted,
            ticket: run.ticket,
            created_at: run.created_at,
        }
    }
}

/// Which runs a run list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomationRunScope {
    All,
    /// Queued and running runs, for Working now.
    Active,
    Automation(String),
    /// The runs of the Agent at the Workflow step with this ID.
    Step(String),
    /// The runs that acted on the ticket with this reference.
    Ticket(String),
}

/// The record that owns a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomationRunOwner {
    Automation(String),
    Step(String),
    Plan(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The runs going now and the Chats their agents work in: what quitting would stop.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunningAutomationRuns {
    pub runs: usize,
    pub chat_ids: Vec<String>,
}

impl AutomationRun {
    /// The step with `id` in the definition the run executes, at any depth.
    pub fn step(&self, id: &str) -> Option<&Step> {
        crate::automations::find_step(&self.definition.steps, id)
    }
}

/// `ticket_id` is NULL, and `event` the JSON `null`, for the runs a schedule or
/// "Run now" starts. The partial index is the rule that a ticket has one active run
/// per Automation; `queue_without_ticket` keeps the same rule for those runs, which
/// the index cannot (to SQLite, one NULL differs from another).
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS automation_runs (id TEXT PRIMARY KEY, automation_id TEXT NOT NULL REFERENCES automations(id), event_id INTEGER NOT NULL, event TEXT NOT NULL, ticket_id TEXT REFERENCES tickets(id), definition TEXT NOT NULL, status TEXT NOT NULL, reason TEXT, created_at TEXT NOT NULL DEFAULT ({NOW}), started_at TEXT, ended_at TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS automation_runs_active ON automation_runs(automation_id, ticket_id) WHERE status IN ('queued', 'running');
         CREATE INDEX IF NOT EXISTS automation_runs_automation ON automation_runs(automation_id);
         CREATE TABLE IF NOT EXISTS automation_run_steps (run_id TEXT NOT NULL REFERENCES automation_runs(id), position INTEGER NOT NULL, step_id TEXT NOT NULL, status TEXT NOT NULL, reason TEXT, chat_id TEXT, started_at TEXT NOT NULL DEFAULT ({NOW}), ended_at TEXT, PRIMARY KEY(run_id, position));"
    ))?;
    let owned: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chats') WHERE name = 'automation_run_id')",
        [],
        |row| row.get(0),
    )?;
    if !owned {
        connection.execute_batch("ALTER TABLE chats ADD COLUMN automation_run_id TEXT;")?;
    }
    // Views refresh on the change token, so a run that starts or ends shows up.
    crate::change_token::track(connection, "automation_runs")?;
    crate::change_token::track(connection, "automation_run_steps")?;
    Ok(())
}

/// Adds what records that the person answered a run that needed attention.
pub(crate) fn migrate_attention(connection: &Connection) -> Result<(), Error> {
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('automation_runs') WHERE name = 'attention_cleared')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        connection.execute_batch(
            "ALTER TABLE automation_runs ADD COLUMN attention_cleared INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

fn migrate_ownership(transaction: &rusqlite::Transaction<'_>) -> Result<(), Error> {
    // Keep rowids, which break ties in the queue and determine the history order.
    // The old table keeps its name until it is dropped so the steps' FK stays valid.
    transaction.execute_batch(&format!(
        "CREATE TABLE owned_automation_runs (
            id TEXT PRIMARY KEY,
            automation_id TEXT REFERENCES automations(id),
            event_id INTEGER NOT NULL,
            event TEXT NOT NULL,
            ticket_id TEXT REFERENCES tickets(id),
            definition TEXT NOT NULL,
            status TEXT NOT NULL,
            reason TEXT,
            attention_cleared INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT ({NOW}),
            started_at TEXT,
            ended_at TEXT,
            step_id TEXT,
            plan_id TEXT REFERENCES plans(id),
            owner_name TEXT,
            by_hand INTEGER NOT NULL DEFAULT 0,
            began_visit TEXT,
            visit TEXT,
            not_before TEXT,
            asked INTEGER NOT NULL DEFAULT 0,
            outcome TEXT,
            looked_at TEXT,
            CHECK ((automation_id IS NOT NULL) + (step_id IS NOT NULL) + (plan_id IS NOT NULL) = 1)
         );
         INSERT INTO owned_automation_runs
            (rowid, id, automation_id, event_id, event, ticket_id, definition, status, reason,
             attention_cleared, created_at, started_at, ended_at)
         SELECT rowid, id, automation_id, event_id, event, ticket_id, definition, status, reason,
                attention_cleared, created_at, started_at, ended_at
           FROM automation_runs;
         DROP TABLE automation_runs;
         ALTER TABLE owned_automation_runs RENAME TO automation_runs;
         CREATE UNIQUE INDEX automation_runs_active ON automation_runs(automation_id, ticket_id)
           WHERE status IN ('queued', 'running');
         CREATE INDEX automation_runs_automation ON automation_runs(automation_id);
         CREATE INDEX automation_runs_ticket ON automation_runs(ticket_id);
         CREATE INDEX automation_runs_plan ON automation_runs(plan_id) WHERE plan_id IS NOT NULL;
         CREATE UNIQUE INDEX automation_runs_automatic_visit ON automation_runs(began_visit)
           WHERE step_id IS NOT NULL AND by_hand = 0;
         CREATE INDEX request_outcomes_run_prompts
           ON request_outcomes (json_extract(request, '$.chat_id'), json_extract(outcome, '$'))
           WHERE json_extract(request, '$.input_source') = 'run_prompt';"
    ))?;
    Ok(())
}

/// Adds an Attention inbox entry for each run in `run_ids` that needs the person
/// and has none yet. Called wherever runs end as Needs attention.
pub(crate) fn announce_runs(connection: &Connection, run_ids: &[String]) -> Result<(), Error> {
    if run_ids.is_empty() {
        return Ok(());
    }
    let ids_json = serde_json::to_string(run_ids)?;
    connection
        .prepare_cached(&format!(
            "INSERT INTO inbox_entries (person, ticket_id, kind, from_value, to_value, timestamp, editing_agent)
             SELECT ?1, r.ticket_id, 'automation_run', r.id, COALESCE(r.reason, ''), COALESCE(r.ended_at, r.created_at), {OWNER_NAME}
             FROM automation_runs r LEFT JOIN automations a ON a.id = r.automation_id
             LEFT JOIN plans p ON p.id = r.plan_id
             WHERE r.id IN (SELECT value FROM json_each(?2))
               AND r.{NEEDS_YOU}
               AND NOT EXISTS (SELECT 1 FROM inbox_entries i WHERE i.kind = 'automation_run' AND i.from_value = r.id)"
        ))?
        .execute(params![crate::inbox::LOCAL_PERSON, ids_json])?;
    Ok(())
}

/// Adds an Attention inbox entry for each run that needs the person
/// and has none yet. Called during migration to backfill existing runs.
pub(crate) fn announce(connection: &Connection) -> Result<(), Error> {
    connection
        .prepare_cached(&format!(
            "INSERT INTO inbox_entries (person, ticket_id, kind, from_value, to_value, timestamp, editing_agent)
             SELECT ?1, r.ticket_id, 'automation_run', r.id, COALESCE(r.reason, ''), COALESCE(r.ended_at, r.created_at), a.name
             FROM automation_runs r JOIN automations a ON a.id = r.automation_id WHERE r.{NEEDS_YOU}
             AND NOT EXISTS (SELECT 1 FROM inbox_entries i WHERE i.kind = 'automation_run' AND i.from_value = r.id)"
        ))?
        .execute([crate::inbox::LOCAL_PERSON])?;
    Ok(())
}

/// The person acted on a run that needed attention: it stops asking, and its inbox
/// entry is answered.
fn answer(connection: &Connection, run_id: &str, how: i64) -> Result<(), Error> {
    connection.execute(
        "UPDATE automation_runs SET attention_cleared = ?2 WHERE id = ?1 AND status = 'needs_attention' AND attention_cleared = 0",
        params![run_id, how],
    )?;
    connection.execute(
        "UPDATE inbox_entries SET read = 1 WHERE kind = 'automation_run' AND from_value = ?1 AND read = 0",
        [run_id],
    )?;
    Ok(())
}

pub(crate) fn named<T: serde::de::DeserializeOwned>(text: String) -> Result<T, Error> {
    Ok(serde_json::from_value(serde_json::Value::String(text))?)
}

fn read(connection: &Connection, filter: &str, value: &str) -> Result<Vec<AutomationRun>, Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT r.id, COALESCE(r.automation_id, ''), r.event, r.definition, r.status, r.reason,
           r.created_at, r.started_at, r.ended_at, t.id, t.reference, t.title, r.{NEEDS_YOU}, {OWNER_NAME},
           CASE WHEN r.status = 'needs_attention' THEN r.attention_cleared ELSE 0 END, COALESCE(a.trashed, 0)
         FROM automation_runs r LEFT JOIN automations a ON a.id = r.automation_id
         LEFT JOIN plans p ON p.id = r.plan_id LEFT JOIN tickets t ON t.id = r.ticket_id
         WHERE {filter} ORDER BY r.rowid DESC"
    ))?;
    let rows = statement
        .query_map([value], |row| {
            let ticket = match row.get::<_, Option<String>>(9)? {
                Some(id) => Some(AutomationRunTicket {
                    id,
                    reference: row.get(10)?,
                    title: row.get(11)?,
                }),
                None => None,
            };
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                ticket,
                row.get::<_, bool>(12)?,
                row.get::<_, String>(13)?,
                match row.get::<_, i64>(14)? {
                    0 => None,
                    RAN_AGAIN => Some(RunAnswer::RanAgain),
                    _ => Some(RunAnswer::Dismissed),
                },
                row.get::<_, bool>(15)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut steps_by_run: std::collections::HashMap<String, Vec<AutomationRunStep>> =
        std::collections::HashMap::with_capacity(rows.len());
    if !rows.is_empty() {
        let run_ids_json =
            serde_json::to_string(&rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>())?;
        let mut steps_stmt = connection.prepare_cached(
            "SELECT s.run_id, s.step_id, s.status, s.reason, s.chat_id, s.started_at, s.ended_at,
                    c.id IS NOT NULL
               FROM automation_run_steps s
               LEFT JOIN chats c ON c.id = s.chat_id AND c.automation_run_id = s.run_id
              WHERE s.run_id IN (SELECT value FROM json_each(?1))
              ORDER BY s.run_id, s.position",
        )?;
        let step_rows = steps_stmt
            .query_map([run_ids_json], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, bool>(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (run_id, step_id, status, reason, chat_id, started_at, ended_at, chat_owned) in
            step_rows
        {
            steps_by_run
                .entry(run_id)
                .or_default()
                .push(AutomationRunStep {
                    step_id,
                    status: named(status)?,
                    reason,
                    chat_id,
                    chat_owned,
                    started_at,
                    ended_at,
                });
        }
    }
    rows.into_iter()
        .map(
            |(
                id,
                automation_id,
                event,
                definition,
                status,
                reason,
                created,
                started,
                ended,
                ticket,
                needs_you,
                automation_name,
                answer,
                automation_deleted,
            )| {
                let steps = steps_by_run.remove(&id).unwrap_or_default();
                Ok(AutomationRun {
                    steps,
                    id,
                    automation_id,
                    automation_name,
                    event: serde_json::from_str(&event)?,
                    ticket,
                    definition: serde_json::from_str(&definition)?,
                    status: named(status)?,
                    reason,
                    needs_you,
                    answer,
                    automation_deleted,
                    created_at: created,
                    started_at: started,
                    ended_at: ended,
                })
            },
        )
        .collect()
}

pub(crate) fn one(connection: &Connection, id: &str) -> Result<AutomationRun, Error> {
    read(connection, "r.id = ?1", id)?
        .pop()
        .ok_or_else(|| Error::AutomationRunNotFound(id.to_owned()))
}

fn facts(connection: &Connection, ticket_id: &str) -> Result<TicketFacts, Error> {
    let (project_id, ticket_type): (Option<String>, Option<String>) = connection
        .prepare_cached("SELECT project_id, type_id FROM tickets WHERE id = ?1")?
        .query_row([ticket_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?
        .unwrap_or_default();
    let mut statement =
        connection.prepare_cached("SELECT tag_name FROM ticket_tags WHERE ticket_id = ?1")?;
    let mut tags = statement
        .query_map([ticket_id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    if let Some(id) = ticket_type.as_ref() {
        tags.extend(
            crate::workflows::tag_conversion::aliases(connection)?
                .into_iter()
                .filter_map(|(name, target)| (&target == id).then_some(name)),
        );
    }
    // The same rule as the ticket list's source filter: a ticket whose ownership was
    // taken back is local.
    let source = connection
        .prepare_cached(
            "SELECT i.provider FROM external_ownership o JOIN external_identities i ON i.ticket_id = o.ticket_id
             WHERE o.ticket_id = ?1 AND o.authority = 'external'",
        )?
        .query_row([ticket_id], |row| row.get(0))
        .optional()?
        .unwrap_or_else(|| LOCAL_SOURCE.to_owned());
    Ok(TicketFacts {
        project_id,
        ticket_type,
        source,
        tags,
    })
}

const ACTIVE_WITHOUT_TICKET: &str = "SELECT 1 FROM automation_runs WHERE automation_id = ?2 AND ticket_id IS NULL AND status IN ('queued', 'running')";

/// Queues a run that has no ticket and no event, for a schedule or Run now, unless
/// the Automation already has one going. It takes its place in the queue after the
/// events logged so far. Returns the run's id when it was created.
fn queue_without_ticket(
    connection: &Connection,
    automation_id: &str,
    definition: &AutomationDefinition,
) -> Result<Option<String>, Error> {
    let id = Uuid::new_v4().to_string();
    let created = connection.execute(
        &format!(
            "INSERT INTO automation_runs (id, automation_id, event_id, event, definition, status)
             SELECT ?1, ?2, ?3, 'null', ?4, 'queued' WHERE NOT EXISTS ({ACTIVE_WITHOUT_TICKET})"
        ),
        params![
            id,
            automation_id,
            crate::events::head(connection)?,
            serde_json::to_string(definition)?
        ],
    )?;
    Ok((created > 0).then_some(id))
}

/// How the local time is written where a schedule counts from.
const LOCAL_TIME: &str = "%Y-%m-%dT%H:%M:%S";

/// Whether an answered or completed Automation run is past retention.
pub(crate) fn has_expired(connection: &Connection, now: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM automation_runs
              WHERE status NOT IN ('queued', 'running') AND NOT ({NEEDS_YOU}) AND created_at < ?1)"
        ),
        [crate::events::cutoff(connection, now, RETENTION_DAYS)?],
        |row| row.get(0),
    )?)
}

/// Removes finished runs past retention and the Chats they still own. Runs still
/// needing attention and those with a Chat in `pending_chats` stay.
pub(crate) fn expire(
    connection: &mut Connection,
    now: &str,
    pending_chats: &[String],
) -> Result<(), Error> {
    let cutoff = crate::events::cutoff(connection, now, RETENTION_DAYS)?;
    let pending_chats = serde_json::to_string(pending_chats)?;
    let transaction = crate::write_scope::begin_immediate(connection)?;
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS expired_runs (id TEXT PRIMARY KEY); DELETE FROM expired_runs;",
    )?;
    transaction.execute(
        &format!(
            "INSERT INTO expired_runs SELECT id FROM automation_runs
             WHERE status NOT IN ('queued', 'running') AND NOT ({NEEDS_YOU}) AND created_at < ?1
             AND id NOT IN (SELECT automation_run_id FROM chats
                            WHERE automation_run_id IS NOT NULL
                            AND id IN (SELECT value FROM json_each(?2)))"
        ),
        params![cutoff, pending_chats],
    )?;
    // Chats of Workflow steps and Plans outlive their run history.
    transaction.execute(
        "UPDATE chats SET automation_run_id = NULL
         WHERE automation_run_id IN (
             SELECT r.id FROM automation_runs r JOIN expired_runs e ON e.id = r.id
             WHERE r.automation_id IS NULL
         )",
        [],
    )?;
    crate::chats::delete_where(
        &transaction,
        "automation_run_id IN (SELECT id FROM expired_runs)",
        &[],
    )?;
    transaction.execute_batch(
        "DELETE FROM inbox_entries WHERE kind = 'automation_run' AND from_value IN (SELECT id FROM expired_runs);
         DELETE FROM automation_run_steps WHERE run_id IN (SELECT id FROM expired_runs);
         DELETE FROM automation_runs WHERE id IN (SELECT id FROM expired_runs);
         DELETE FROM expired_runs;",
    )?;
    transaction.commit()?;
    if let Err(error) = crate::program_marks::forget_deleted_chats(connection) {
        tracing::warn!(%error, "could not remove the program marks of deleted Chats");
    }
    Ok(())
}

// Repeat the automation_runs_active predicate so SQLite can skip finished runs.
const QUEUED_RUNS: &str =
    "SELECT r.id FROM automation_runs r LEFT JOIN automations a ON a.id = r.automation_id
     WHERE r.status IN ('queued', 'running') AND r.status = 'queued'
       AND COALESCE(a.trashed, 0) = 0
       AND (r.not_before IS NULL
            OR r.not_before <= COALESCE(?1, strftime('%Y-%m-%dT%H:%M:%fZ','now')))";

fn running_count(connection: &Connection) -> Result<usize, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COUNT(*) FROM automation_runs
             WHERE status IN ('queued', 'running') AND status = 'running'",
        )?
        .query_row([], |row| row.get(0))?)
}

/// The ids of the Running runs that are not one of `going`.
fn running_but_not(connection: &Connection, going: &[String]) -> Result<Vec<String>, Error> {
    let going = serde_json::to_string(going)?;
    // A direct ORDER BY rowid can make SQLite scan the entire history.
    let mut statement = connection.prepare_cached(
        "SELECT id FROM automation_runs WHERE rowid IN (
             SELECT rowid FROM automation_runs
             WHERE status IN ('queued', 'running') AND status = 'running'
               AND id NOT IN (SELECT value FROM json_each(?1))
         ) ORDER BY rowid",
    )?;
    Ok(statement
        .query_map([going], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

struct ScheduleUpdate {
    automation_id: String,
    /// A schedule seen for the first time starts counting without starting a run.
    run: Option<AutomationDefinition>,
}

fn next_schedule_update(
    rows: &mut rusqlite::Rows<'_>,
    now: chrono::NaiveDateTime,
) -> Result<Option<ScheduleUpdate>, Error> {
    while let Some(row) = rows.next()? {
        let automation_id = row.get(0)?;
        let since: Option<String> = row.get(1)?;
        let Some(name) = row.get(2)? else {
            return Err(Error::AutomationNotFound(automation_id));
        };
        let Some(stored) = row.get::<_, Option<String>>(3)? else {
            continue;
        };
        let definition = match crate::automations::decode(name, &stored) {
            Ok(definition) => definition,
            // A definition this build cannot read keeps its place in the schedule.
            Err(Error::InvalidAutomation(_)) => continue,
            Err(error) => return Err(error),
        };
        let Some(Trigger::Schedule { schedule }) = &definition.trigger else {
            continue;
        };
        let since =
            since.and_then(|since| chrono::NaiveDateTime::parse_from_str(&since, LOCAL_TIME).ok());
        let run = match since {
            Some(since) if !due(schedule, since, now) => continue,
            Some(_) => Some(definition),
            None => None,
        };
        return Ok(Some(ScheduleUpdate { automation_id, run }));
    }
    Ok(None)
}

pub(crate) fn chat_owner(connection: &Connection, chat_id: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT automation_run_id FROM chats WHERE id = ?1 AND automation_run_id IS NOT NULL",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn take_over_chat(
    connection: &Connection,
    chat_id: &str,
    replied: bool,
) -> Result<Option<AutomationRun>, Error> {
    let Some(run_id) = chat_owner(connection, chat_id)? else {
        return Ok(None);
    };
    let status = one(connection, &run_id)?.status;
    if !replied && status != AutomationRunStatus::Running {
        return Ok(None);
    }
    crate::chats::set_aside_run_prompts(
        connection,
        chat_id,
        &run_id,
        Some("You took this run over."),
    )?;
    connection.execute(
        "UPDATE chats SET automation_run_id = NULL, queue_paused = queue_paused OR NOT ?2
         WHERE id = ?1",
        params![chat_id, replied],
    )?;
    // The Chat list follows the Chat log. A view of the run follows the change
    // token, which Chat tables leave alone, and for a Completed run nothing
    // else here moves it (#387 3B2).
    crate::chats::log(connection, chat_id, "chat", chat_id)?;
    connection.execute(
        "UPDATE workspace_changes SET token = token + 1 WHERE id = 1",
        [],
    )?;
    end(connection, &run_id, Cause::TakenOver)?;
    let run = one(connection, &run_id)?;
    Ok(Some(run))
}

fn alias_for_trigger(
    connection: &Connection,
    trigger: Option<&Trigger>,
) -> Result<Option<String>, Error> {
    match trigger {
        Some(Trigger::TagAdded { tag } | Trigger::TagRemoved { tag }) if !tag.is_empty() => {
            crate::workflows::tag_conversion::alias(connection, tag)
        }
        _ => Ok(None),
    }
}

fn match_and_queue_events(
    transaction: &Connection,
    automation_id: &str,
    definition: &AutomationDefinition,
    events: &[WorkspaceEvent],
    facts_by_ticket: &mut std::collections::HashMap<String, TicketFacts>,
    snapshot: &mut Option<String>,
) -> Result<usize, Error> {
    let trigger = definition.trigger.as_ref();
    let alias = alias_for_trigger(transaction, trigger)?;
    let mut created = 0;
    for event in events {
        if !matches_trigger(trigger, event, alias.as_deref()) {
            continue;
        }
        if !definition.conditions.is_empty() {
            if !facts_by_ticket.contains_key(&event.ticket_id) {
                let loaded = facts(transaction, &event.ticket_id)?;
                facts_by_ticket.insert(event.ticket_id.clone(), loaded);
            }
            if !facts_by_ticket
                .get(&event.ticket_id)
                .is_some_and(|cached| cached.satisfies(&definition.conditions))
            {
                continue;
            }
        }
        let snapshot_json = match snapshot {
            Some(serialized) => serialized.as_str(),
            None => snapshot.insert(serde_json::to_string(definition)?).as_str(),
        };
        // The active-run index refuses a second run for the ticket.
        created += transaction
            .prepare_cached(
                "INSERT OR IGNORE INTO automation_runs (id, automation_id, event_id, event, ticket_id, definition, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued')",
            )?
            .execute(params![
                Uuid::new_v4().to_string(),
                automation_id,
                event.id,
                serde_json::to_string(event)?,
                event.ticket_id,
                snapshot_json
            ])?;
    }
    Ok(created)
}

impl Workspace {
    /// Reads the Workspace events after each switched-on Automation's cursor, in
    /// order, creates a Queued run for each one that matches, and moves the cursor
    /// past what it read: an event is matched once, whenever it was logged. A ticket
    /// that already has an active run of the Automation gets no second one. Returns
    /// how many runs were created.
    pub fn queue_automation_runs(&mut self) -> Result<usize, Error> {
        // The runner asks every few seconds: with no event past the cursor of an
        // Automation this build can read there is nothing to write, and the write lock
        // stays free for everyone else. One a newer ticketd wrote keeps its cursor (see
        // below), so its waiting events would otherwise take the lock on every pass.
        let readable_waiting = {
            let mut statement = self.connection.prepare_cached(
                "SELECT s.automation_id, a.name, a.definition
                 FROM automation_device_state s
                 LEFT JOIN automations a ON a.id = s.automation_id AND a.trashed = 0
                 WHERE EXISTS (SELECT 1 FROM workspace_events e WHERE e.id > s.cursor)",
            )?;
            let mut rows = statement.query([])?;
            let mut found = false;
            while let Some(row) = rows.next()? {
                let automation_id: String = row.get(0)?;
                let Some(name) = row.get::<_, Option<String>>(1)? else {
                    return Err(Error::AutomationNotFound(automation_id));
                };
                let stored: String = row.get(2)?;
                match crate::automations::decode(name, &stored) {
                    Ok(_) => {
                        found = true;
                        break;
                    }
                    Err(Error::InvalidAutomation(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            found
        };
        if !readable_waiting {
            return Ok(0);
        }
        crate::write_scope::run(&self.connection, |transaction| {
            let mut automations: Vec<(String, i64, AutomationDefinition)> = Vec::new();
            {
                let mut statement = transaction.prepare_cached(
                    "SELECT s.automation_id, s.cursor, a.name, a.definition
                     FROM automation_device_state s
                     LEFT JOIN automations a ON a.id = s.automation_id AND a.trashed = 0",
                )?;
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    let automation_id: String = row.get(0)?;
                    let cursor: i64 = row.get(1)?;
                    let Some(name) = row.get::<_, Option<String>>(2)? else {
                        return Err(Error::AutomationNotFound(automation_id));
                    };
                    let stored: String = row.get(3)?;
                    let definition = match crate::automations::decode(name, &stored) {
                        Ok(definition) => definition,
                        // A definition this build cannot read (made by a newer ticketd) is
                        // left where it is, cursor and all, and the others still run.
                        Err(Error::InvalidAutomation(_)) => continue,
                        Err(error) => return Err(error),
                    };
                    if !crate::automations::has_unavailable_type(transaction, &definition)? {
                        automations.push((automation_id, cursor, definition));
                    }
                }
            }
            let Some(min_cursor) = automations.iter().map(|(_, cursor, _)| *cursor).min() else {
                return Ok(0);
            };
            let mut created = 0;
            let mut facts_by_ticket: std::collections::HashMap<String, TicketFacts> =
                std::collections::HashMap::new();
            // Inside this write lock the log is fixed. When all unread events fit in one
            // batch, fetch them once and reuse the slice across every enabled Automation.
            let shared = crate::events::after(transaction, min_cursor, EVENT_BATCH + 1)?;
            if shared.len() <= EVENT_BATCH as usize {
                let max_event_id = shared.last().map(|event| event.id);
                for (automation_id, cursor, definition) in automations {
                    let start = shared.partition_point(|event| event.id <= cursor);
                    let mut snapshot = None;
                    created += match_and_queue_events(
                        transaction,
                        &automation_id,
                        &definition,
                        &shared[start..],
                        &mut facts_by_ticket,
                        &mut snapshot,
                    )?;
                    let new_cursor = max_event_id.map_or(cursor, |last| cursor.max(last));
                    if new_cursor != cursor {
                        transaction
                            .prepare_cached(
                                "UPDATE automation_device_state SET cursor = ?2 WHERE automation_id = ?1 AND cursor <> ?2",
                            )?
                            .execute(params![automation_id, new_cursor])?;
                    }
                }
                return Ok(created);
            }
            drop(shared);
            // Backlog exceeds one batch: remember the last event of each kind so later
            // Automations can skip unrelated pages without caching bodies.
            let mut scanned_after = i64::MAX;
            let mut last_by_kind = std::collections::HashMap::new();
            for (automation_id, mut cursor, definition) in automations {
                let trigger = definition.trigger.as_ref();
                let scan_all = cursor < scanned_after;
                scanned_after = scanned_after.min(cursor);
                let legacy_candidate = event_kind(trigger)
                    .and_then(|kind| last_by_kind.get(&kind).copied())
                    .unwrap_or(0);
                let last_candidate = if alias_for_trigger(transaction, trigger)?.is_some() {
                    legacy_candidate.max(
                        last_by_kind
                            .get(&WorkspaceEventType::TicketUpdated)
                            .copied()
                            .unwrap_or(0),
                    )
                } else {
                    legacy_candidate
                };
                let mut snapshot = None;
                while scan_all || cursor < last_candidate {
                    let events = crate::events::after(transaction, cursor, EVENT_BATCH)?;
                    let Some(last) = events.last() else { break };
                    cursor = last.id;
                    if scan_all {
                        last_by_kind.extend(events.iter().map(|event| (event.kind, event.id)));
                    }
                    created += match_and_queue_events(
                        transaction,
                        &automation_id,
                        &definition,
                        &events,
                        &mut facts_by_ticket,
                        &mut snapshot,
                    )?;
                }
                // Folded or expired events can leave gaps after the last retained row.
                if let Some(last) = last_by_kind.values().max() {
                    cursor = cursor.max(*last);
                }
                transaction
                    .prepare_cached(
                        "UPDATE automation_device_state SET cursor = ?2 WHERE automation_id = ?1 AND cursor <> ?2",
                    )?
                    .execute(params![automation_id, cursor])?;
            }
            Ok(created)
        })
    }

    /// Queues a run for each switched-on Automation whose schedule has come due at
    /// `now`, the computer's local time ("2026-11-16T09:00:00"; `None` reads the
    /// clock). A schedule that came due several times since it was last looked at,
    /// because ticketd was not running, starts one run. One that comes due while
    /// its last run is still going starts none. A schedule counts from when it was
    /// first seen on, so switching one on never fires it at once. Returns how many
    /// runs were created.
    pub fn queue_scheduled_automation_runs(&mut self, now: Option<&str>) -> Result<usize, Error> {
        let now = match now {
            Some(now) => chrono::NaiveDateTime::parse_from_str(now, LOCAL_TIME)
                .map_err(|error| Error::AutomationRun(format!("'{now}' is not a time: {error}")))?,
            None => chrono::Local::now().naive_local(),
        };
        // Keep switch-on order, including a missing or trashed Automation so its error surfaces.
        let mut schedules = self.connection.prepare_cached(
            "SELECT d.automation_id, d.schedule_from, a.name,
                    CASE WHEN instr(a.definition, '\"schedule\"') > 0 THEN a.definition END
             FROM automation_device_state d
             LEFT JOIN automations a ON a.id = d.automation_id AND a.trashed = 0
             ORDER BY d.rowid",
        )?;
        // Stop at the first change, then decide again under the write lock.
        if next_schedule_update(&mut schedules.query([])?, now)?.is_none() {
            return Ok(0);
        }
        crate::write_scope::run(&self.connection, |transaction| {
            let mut rows = schedules.query([])?;
            let mut to_advance = Vec::new();
            let mut created = 0;
            while let Some(update) = next_schedule_update(&mut rows, now)? {
                if let Some(definition) = update.run
                    && queue_without_ticket(transaction, &update.automation_id, &definition)?
                        .is_some()
                {
                    created += 1;
                }
                to_advance.push(update.automation_id);
            }
            // Finish reading device state before updating it on this connection.
            let mut update = transaction.prepare_cached(
                "UPDATE automation_device_state SET schedule_from = ?2 WHERE automation_id = ?1",
            )?;
            let now = now.format(LOCAL_TIME).to_string();
            for automation_id in to_advance {
                update.execute(params![automation_id, now])?;
            }
            Ok(created)
        })
    }

    /// "Run now": queues a run of an Automation that is run by hand. Refused while
    /// anything in it is unfinished, and while a run of it is already going.
    pub fn run_automation_now(&mut self, automation_id: &str) -> Result<AutomationRun, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            let automation = crate::automations::one(transaction, automation_id)?;
            if automation.definition.trigger != Some(Trigger::ByHand) {
                return Err(Error::AutomationRun(
                    "only an Automation you run by hand has Run now".into(),
                ));
            }
            if let Some(problem) = automation.problems.first() {
                return Err(Error::AutomationUnfinished(crate::automations::reason(
                    &automation.definition,
                    problem,
                )));
            }
            let Some(id) =
                queue_without_ticket(transaction, automation_id, &automation.definition)?
            else {
                return Err(Error::AutomationRun(
                    "a run of this Automation is already going".into(),
                ));
            };
            let run = one(transaction, &id)?;
            Ok(run)
        })
    }

    /// Moves Queued runs to Running, oldest triggering event first, until `limit`
    /// runs are Running. Returns the ones it started. The runs of a deleted
    /// Automation never start.
    pub fn start_automation_runs(&mut self, limit: usize) -> Result<Vec<AutomationRun>, Error> {
        self.start_automation_runs_at(limit, None)
    }

    /// The same at the time `now`, the database clock when omitted.
    pub fn start_automation_runs_at(
        &mut self,
        limit: usize,
        now: Option<&str>,
    ) -> Result<Vec<AutomationRun>, Error> {
        // Read first: with every slot taken or nothing queued, nothing is written.
        // One the person started never waits for a place, but takes one.
        let full = limit == 0 || running_count(&self.connection)? >= limit;
        // Agents at steps also wait for their blockers and for whoever works there.
        let ready = format!(
            "{QUEUED_RUNS} AND NOT ({})",
            crate::workflow_runs::blocked_sql()
        );
        let by_hand = format!("{ready} AND r.by_hand = 1");
        let waiting = if full { &by_hand } else { &ready };
        if !self.connection.prepare_cached(waiting)?.exists([now])? {
            return Ok(Vec::new());
        }
        crate::write_scope::run(&self.connection, |transaction| {
            let mut ids = Vec::new();
            for hand in [1, 0] {
                ids.extend(
                    transaction
                        .prepare_cached(&format!(
                            "{ready} AND r.by_hand = ?2 ORDER BY r.event_id, r.rowid"
                        ))?
                        .query_map(params![now, hand], |row| {
                            Ok((row.get::<_, String>(0)?, hand == 1))
                        })?
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
            let mut started = Vec::new();
            for (id, by_hand) in ids {
                // One the person started never waits for a place, but takes one.
                if !by_hand && running_count(transaction)? >= limit {
                    break;
                }
                // Asked again: one started a moment ago may be at work on its ticket.
                if !transaction
                    .prepare_cached(&format!("{ready} AND r.id = ?2"))?
                    .exists(params![now, id])?
                {
                    continue;
                }
                transaction.execute(
                    &format!("UPDATE automation_runs SET status = 'running', started_at = {NOW} WHERE id = ?1"),
                    [&id],
                )?;
                started.push(one(transaction, &id)?);
            }
            Ok(started)
        })
    }

    /// Ends every Running run that is not one of `going` as Needs attention with
    /// `reason`, failing the step it was on. For a host whose own runs are `going`:
    /// a run left Running by a process that is gone, or brought back by a restored
    /// backup, has nothing behind it, and nothing retries by itself.
    pub fn end_running_automation_runs(
        &mut self,
        going: &[String],
        reason: &str,
    ) -> Result<usize, Error> {
        // Read first: the runner looks every few seconds, and finds nothing nearly always.
        if running_but_not(&self.connection, going)?.is_empty() {
            return Ok(0);
        }
        crate::write_scope::run(&self.connection, |transaction| {
            let ids = running_but_not(transaction, going)?;
            let (ended, _) = end_each(transaction, &ids, Cause::Abandoned(reason))?;
            Ok(ended)
        })
    }

    /// Ends one Running run as Needs attention with `reason`, failing the step it
    /// was on, for an executor that cannot go on with it. Returns whether it did:
    /// a run that has already ended (stopped, taken over) stays as it ended.
    pub fn fail_automation_run(&mut self, run_id: &str, reason: &str) -> Result<bool, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            let ended = match end(transaction, run_id, Cause::Abandoned(reason)) {
                Ok(ended) => ended.is_some(),
                // Removed meanwhile: there is nothing to end.
                Err(Error::AutomationRunNotFound(_)) => false,
                Err(error) => return Err(error),
            };
            Ok(ended)
        })
    }

    /// Ends a Queued or Running run as Needs attention because the person stopped
    /// it. The step it was on is marked Failed and nothing after it runs, its
    /// failure path included: the outcome its executor reports later is refused.
    /// Also returns the Chats of the agents that were working, read in the same
    /// transaction that ends the run, for the host to interrupt. A run that has
    /// already ended (it finished as the person pressed Stop, or a restart ended it)
    /// is returned as it ended, with no Chats: that is not an error.
    pub fn stop_automation_run(
        &mut self,
        run_id: &str,
    ) -> Result<(AutomationRun, Vec<String>), Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            let chats = end(transaction, run_id, Cause::Stopped)?
                .map(|ended| ended.chats)
                .unwrap_or_default();
            let run = one(transaction, run_id)?;
            Ok((run, chats))
        })
    }

    /// Queues a new run for the Workspace event that started a finished run. It
    /// begins at the first step of the Automation as it is now, so a fix made since
    /// counts; the finished run stays as it ended, and no longer needs the person.
    /// Refused while anything in the Automation is unfinished, and while the ticket
    /// has an active run of it.
    pub fn run_automation_again(&mut self, run_id: &str) -> Result<AutomationRun, Error> {
        self.run_automation_again_checked(run_id, false)
    }

    /// Retry an unresolved attention row. A run already handled elsewhere
    /// cannot queue a second attempt through an out-of-date row.
    pub fn run_automation_again_if_waiting(
        &mut self,
        run_id: &str,
    ) -> Result<AutomationRun, Error> {
        self.run_automation_again_checked(run_id, true)
    }

    fn run_automation_again_checked(
        &mut self,
        run_id: &str,
        must_need_you: bool,
    ) -> Result<AutomationRun, Error> {
        match self.run_automation_again_after_review_checked(run_id, &[], None, must_need_you)? {
            AutomationRunAgain::Queued(run) => Ok(*run),
            AutomationRunAgain::Review { .. } => Err(Error::AutomationRun(
                "Review the earlier run's connector changes before running it again".into(),
            )),
        }
    }

    pub fn run_automation_again_after_review(
        &mut self,
        run_id: &str,
        reviewed: &[AutomationConnectorEffect],
    ) -> Result<AutomationRunAgain, Error> {
        self.run_automation_again_with_receipt(run_id, reviewed, None)
    }

    /// Replay a desktop confirmation if its new run was already queued.
    pub fn run_automation_again_with_receipt(
        &mut self,
        run_id: &str,
        reviewed: &[AutomationConnectorEffect],
        request_id: Option<Uuid>,
    ) -> Result<AutomationRunAgain, Error> {
        self.run_automation_again_after_review_checked(run_id, reviewed, request_id, false)
    }

    /// Confirm the reviewed effects while the run still needs attention.
    pub fn run_automation_again_with_receipt_if_waiting(
        &mut self,
        run_id: &str,
        reviewed: &[AutomationConnectorEffect],
        request_id: Option<Uuid>,
    ) -> Result<AutomationRunAgain, Error> {
        self.run_automation_again_after_review_checked(run_id, reviewed, request_id, true)
    }

    fn run_automation_again_after_review_checked(
        &mut self,
        run_id: &str,
        reviewed: &[AutomationConnectorEffect],
        request_id: Option<Uuid>,
        must_need_you: bool,
    ) -> Result<AutomationRunAgain, Error> {
        let receipt = request_id
            .map(|id| {
                let operation = if must_need_you {
                    "run_automation_again_if_waiting"
                } else {
                    "run_automation_again"
                };
                Ok::<_, Error>((
                    id.to_string(),
                    serde_json::to_string(&(operation, run_id, reviewed))?,
                ))
            })
            .transpose()?;
        crate::write_scope::run(&self.connection, |transaction| {
            if let Some((id, request)) = &receipt
                && let Some(again) = crate::write_scope::replay_outcome(transaction, id, request)?
            {
                return Ok(AutomationRunAgain::Queued(Box::new(again)));
            }
            let run = one(transaction, run_id)?;
            if must_need_you && !run.needs_you {
                return Err(Error::AutomationRun("the run no longer needs you".into()));
            }
            if matches!(
                run.status,
                AutomationRunStatus::Queued | AutomationRunStatus::Running
            ) {
                return Err(Error::AutomationRun("the run has not ended yet".into()));
            }
            if run.automation_deleted {
                return Err(Error::AutomationRunAutomationDeleted);
            }
            let connector_effects = effects(transaction, run_id)?;
            if connector_effects != reviewed {
                return Ok(AutomationRunAgain::Review { connector_effects });
            }
            if run.automation_id.is_empty() {
                return Err(Error::AutomationRun(
                    "restart this run from its Workflow step or Plan".into(),
                ));
            }
            let automation = crate::automations::one(transaction, &run.automation_id)?;
            // As for Run now and switching on: one that is unfinished cannot run.
            if let Some(problem) = automation.problems.first() {
                return Err(Error::AutomationUnfinished(crate::automations::reason(
                    &automation.definition,
                    problem,
                )));
            }
            let definition = automation.definition;
            let id = if run.ticket.is_some() {
                let id = Uuid::new_v4().to_string();
                // The active-run index refuses a second run for the ticket.
                let created = transaction.execute(
                "INSERT OR IGNORE INTO automation_runs (id, automation_id, event_id, event, ticket_id, definition, status)
                 SELECT ?2, automation_id, event_id, event, ticket_id, ?3, 'queued' FROM automation_runs WHERE id = ?1",
                params![run_id, id, serde_json::to_string(&definition)?],
            )?;
                (created > 0).then_some(id)
            } else {
                queue_without_ticket(transaction, &run.automation_id, &definition)?
            };
            let Some(id) = id else {
                return Err(Error::AutomationRun(
                    "a run of this Automation is already going".into(),
                ));
            };
            answer(transaction, run_id, RAN_AGAIN)?;
            let again = one(transaction, &id)?;
            if let Some((id, request)) = &receipt {
                crate::write_scope::save_outcome(transaction, id, request, &again)?;
            }
            Ok(AutomationRunAgain::Queued(Box::new(again)))
        })
    }

    /// The person has seen that a run needs attention and wants nothing more from
    /// it. The run stays as it ended.
    pub fn dismiss_automation_run(&mut self, run_id: &str) -> Result<AutomationRun, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            answer(transaction, run_id, DISMISSED)?;
            let run = one(transaction, run_id)?;
            Ok(run)
        })
    }

    /// Dismiss or restore one run from the attention list. The previous answer
    /// must still be the one this action can change.
    pub fn set_run_attention_dismissed(
        &mut self,
        run_id: &str,
        dismissed: bool,
    ) -> Result<AutomationRun, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            let run = one(transaction, run_id)?;
            if run.automation_deleted
                || if dismissed {
                    !run.needs_you
                } else {
                    run.answer != Some(RunAnswer::Dismissed)
                }
            {
                return Err(Error::AutomationRun("the run's attention changed".into()));
            }
            if dismissed {
                answer(transaction, run_id, DISMISSED)?;
            } else {
                let restored = transaction.execute(
                    "UPDATE automation_runs AS run SET attention_cleared = 0 WHERE id = ?1
                     AND NOT EXISTS (SELECT 1 FROM automation_runs newer
                         WHERE newer.automation_id IS run.automation_id
                           AND newer.step_id IS run.step_id AND newer.plan_id IS run.plan_id
                           AND newer.ticket_id IS run.ticket_id AND newer.rowid > run.rowid)",
                    [run_id],
                )?;
                if restored == 0 {
                    return Err(Error::AutomationRun("the Automation ran again".into()));
                }
            }
            one(transaction, run_id)
        })
    }

    /// The harness of a Chat still owned by an Automation run.
    pub fn automation_chat_harness(&self, chat_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT harness FROM chats WHERE id = ?1 AND automation_run_id IS NOT NULL",
                [chat_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The owner used to coordinate dispatch and takeover across all of a run's Chats.
    pub fn automation_chat_run_id(&self, chat_id: &str) -> Result<Option<String>, Error> {
        chat_owner(&self.connection, chat_id)
    }

    /// The person replied in (`replied`) or stopped a Chat. When a run owns the
    /// Chat, it becomes an ordinary Chat in the Chat list, and a run that was going
    /// or needed attention ends as Taken over: the step it was on ends there and
    /// nothing after it runs. Stopping takes over only a run that is going, because
    /// nothing is going in the Chat of one that ended. Returns the run, or `None`
    /// when there was nothing to take over.
    pub fn take_over_automation_run(
        &mut self,
        chat_id: &str,
        replied: bool,
    ) -> Result<Option<AutomationRun>, Error> {
        self.with_chat_busy_timeout(std::time::Duration::ZERO, |workspace| {
            crate::write_scope::run(&workspace.connection, |connection| {
                take_over_chat(connection, chat_id, replied)
            })
        })
    }

    /// The run the person took over by replying in or stopping this Chat, which
    /// was one of its steps'. `None` for any other Chat.
    pub fn automation_run_taken_over_in(
        &self,
        chat_id: &str,
    ) -> Result<Option<AutomationRun>, Error> {
        let run: Option<String> = self
            .connection
            .query_row(
                "SELECT run_id FROM automation_run_steps JOIN automation_runs ON automation_runs.id = run_id WHERE chat_id = ?1 AND automation_runs.status = 'taken_over' LIMIT 1",
                [chat_id],
                |row| row.get(0),
            )
            .optional()?;
        run.map(|id| one(&self.connection, &id)).transpose()
    }

    /// Whether an agent step of a run ever ran in this Chat, so its harness session
    /// began unattended. True also once the person took the Chat over, from a run
    /// that had ended or not.
    pub fn chat_ran_an_automation_agent(&self, chat_id: &str) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM automation_run_steps WHERE chat_id = ?1)",
            [chat_id],
            |row| row.get(0),
        )?)
    }

    pub fn automation_run(&self, id: &str) -> Result<AutomationRun, Error> {
        self.read(|_| one(&self.connection, id))
    }

    /// The record that owns this run, regardless of where the run appears.
    pub fn automation_run_owner(&self, run_id: &str) -> Result<AutomationRunOwner, Error> {
        let (automation, step, plan) = self
            .connection
            .prepare_cached(
                "SELECT automation_id, step_id, plan_id FROM automation_runs WHERE id = ?1",
            )?
            .query_row([run_id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .optional()?
            .ok_or_else(|| Error::AutomationRunNotFound(run_id.to_owned()))?;
        match (automation, step, plan) {
            (Some(id), None, None) => Ok(AutomationRunOwner::Automation(id)),
            (None, Some(id), None) => Ok(AutomationRunOwner::Step(id)),
            (None, None, Some(id)) => Ok(AutomationRunOwner::Plan(id)),
            _ => Err(Error::AutomationRun(
                "the run must have exactly one owner".into(),
            )),
        }
    }

    /// An Automation's runs, newest first.
    // ponytail: unpaged. Page it when one Automation
    // makes thousands of runs in that time.
    pub fn automation_runs(&self, automation_id: &str) -> Result<Vec<AutomationRun>, Error> {
        self.read(|_| read(&self.connection, "r.automation_id = ?1", automation_id))
    }

    /// The runs of every Automation, newest first.
    // ponytail: unpaged like the list above.
    pub fn all_automation_runs(&self) -> Result<Vec<AutomationRun>, Error> {
        self.read(|_| {
            // `read` filters on one value; this filter passes every run.
            read(&self.connection, "?1 = ''", "")
        })
    }

    /// A page of the runs in `scope`, newest first, as a run list shows them: one query,
    /// with no definition or steps read.
    pub fn automation_run_summaries(
        &self,
        scope: &AutomationRunScope,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<AutomationRunSummary>, Error> {
        let (filter, value) = match scope {
            AutomationRunScope::All => ("?1 = ''", ""),
            // As in running_but_not, select via the partial index before ordering by rowid.
            AutomationRunScope::Active => (
                "r.rowid IN (SELECT rowid FROM automation_runs WHERE status IN ('queued', 'running')) AND ?1 = ''",
                "",
            ),
            AutomationRunScope::Automation(id) => ("r.automation_id = ?1", id.as_str()),
            AutomationRunScope::Step(id) => ("r.step_id = ?1", id.as_str()),
            AutomationRunScope::Ticket(reference) => (
                "r.ticket_id = (SELECT id FROM tickets WHERE reference = ?1)",
                reference.as_str(),
            ),
        };
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT r.id, COALESCE(r.automation_id, ''), {OWNER_NAME}, r.status, r.reason, r.{NEEDS_YOU},
               CASE WHEN r.status = 'needs_attention' THEN r.attention_cleared ELSE 0 END, COALESCE(a.trashed, 0),
               t.id, t.reference, t.title, r.created_at
             FROM automation_runs r LEFT JOIN automations a ON a.id = r.automation_id
             LEFT JOIN plans p ON p.id = r.plan_id LEFT JOIN tickets t ON t.id = r.ticket_id
             WHERE {filter} ORDER BY r.rowid DESC LIMIT ?2 OFFSET ?3"
        ))?;
        let rows = statement
            .query_map(params![value, limit, offset], |row| {
                let ticket = match row.get::<_, Option<String>>(8)? {
                    Some(id) => Some(AutomationRunTicket {
                        id,
                        reference: row.get(9)?,
                        title: row.get(10)?,
                    }),
                    None => None,
                };
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, bool>(7)?,
                    ticket,
                    row.get::<_, String>(11)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(
                    id,
                    automation_id,
                    automation_name,
                    status,
                    reason,
                    needs_you,
                    answer,
                    automation_deleted,
                    ticket,
                    created_at,
                )| {
                    Ok(AutomationRunSummary {
                        id,
                        automation_id,
                        automation_name,
                        status: named(status)?,
                        reason,
                        needs_you,
                        answer: match answer {
                            0 => None,
                            RAN_AGAIN => Some(RunAnswer::RanAgain),
                            _ => Some(RunAnswer::Dismissed),
                        },
                        automation_deleted,
                        ticket,
                        created_at,
                    })
                },
            )
            .collect()
    }

    /// The runs going now and the Chats their agent steps work in.
    pub fn running_automation_runs(&self) -> Result<RunningAutomationRuns, Error> {
        // Repeat the automation_runs_active predicate inside the subquery so SQLite
        // skips finished runs even with ORDER BY r.rowid DESC.
        let mut statement = self.connection.prepare_cached(
            "SELECT r.id, s.chat_id FROM automation_runs r
               LEFT JOIN automation_run_steps s ON s.run_id = r.id AND s.chat_id IS NOT NULL
              WHERE r.rowid IN (
                  SELECT rowid FROM automation_runs
                  WHERE status IN ('queued', 'running') AND status = 'running'
              )
              ORDER BY r.rowid DESC, s.position",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut runs = std::collections::HashSet::new();
        let mut chat_ids = Vec::new();
        for (run, chat) in rows {
            runs.insert(run);
            chat_ids.extend(chat);
        }
        Ok(RunningAutomationRuns {
            runs: runs.len(),
            chat_ids,
        })
    }

    /// The runs that acted on a ticket, newest first.
    pub fn ticket_automation_runs(&self, reference: &str) -> Result<Vec<AutomationRun>, Error> {
        self.read(|_| {
            read(
                &self.connection,
                "r.ticket_id = (SELECT id FROM tickets WHERE reference = ?1)",
                reference,
            )
        })
    }
}

#[test]
fn idle_run_checks_do_not_scan_finished_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("history.sqlite3")).unwrap();
    workspace
        .connection
        .execute_batch(
            "INSERT INTO automations (id, name, definition) VALUES ('manual', 'Manual', '{}');
             WITH RECURSIVE history(i) AS (
                 VALUES (1) UNION ALL SELECT i + 1 FROM history WHERE i < 1000
             )
             INSERT INTO automation_runs (id, automation_id, event_id, event, definition, status)
             SELECT 'run-' || i, 'manual', 0, 'null', '{}', 'completed' FROM history;",
        )
        .unwrap();

    // Interrupt a scan of the history, leaving ample room for all idle checks.
    workspace.connection.progress_handler(1000, Some(|| true));
    assert_eq!(
        workspace.end_running_automation_runs(&[], "gone").unwrap(),
        0
    );
    assert!(workspace.start_automation_runs(1).unwrap().is_empty());
    assert_eq!(
        workspace.running_automation_runs().unwrap(),
        RunningAutomationRuns::default()
    );
    assert!(
        workspace
            .automation_run_summaries(&AutomationRunScope::Active, u32::MAX, 0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_idle_schedule_check_does_not_query_each_enabled_automation() {
    use crate::{NotifyTarget, StepAction};
    use rusqlite::trace::TraceEventCodes;
    use std::cell::Cell;

    thread_local! {
        static QUERIES: Cell<usize> = const { Cell::new(0) };
    }
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("schedules.sqlite3")).unwrap();
    let mut poll_after_enabling = |more| {
        for _ in 0..more {
            let automation = workspace
                .create_automation(AutomationDefinition {
                    name: "Triage".into(),
                    trigger: Some(Trigger::TicketCreated),
                    conditions: vec![],
                    steps: vec![Step {
                        id: "notify".into(),
                        action: StepAction::Notify {
                            text: "Ready".into(),
                            opens: NotifyTarget::Ticket,
                            on_failure: None,
                        },
                    }],
                })
                .unwrap();
            workspace
                .set_automation_enabled(&automation.id, true)
                .unwrap();
        }
        QUERIES.set(0);
        workspace.connection.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|_| QUERIES.set(QUERIES.get() + 1)),
        );
        assert_eq!(
            workspace
                .queue_scheduled_automation_runs(Some("2026-11-15T13:00:00"))
                .unwrap(),
            0
        );
        workspace
            .connection
            .trace_v2(TraceEventCodes::empty(), None);
        QUERIES.get()
    };
    let one = poll_after_enabling(1);
    assert!(one > 0);
    assert_eq!(poll_after_enabling(9), one);
}

#[test]
fn only_triggered_automations_with_conditions_need_ticket_facts() {
    use crate::{Condition, NotifyTarget, StepAction};
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("events.sqlite3")).unwrap();
    let enable = |workspace: &mut Workspace, trigger, conditions| {
        let automation = workspace
            .create_automation(AutomationDefinition {
                name: "Triage".into(),
                trigger: Some(trigger),
                conditions,
                steps: vec![Step {
                    id: "notify".into(),
                    action: StepAction::Notify {
                        text: "Ready".into(),
                        opens: NotifyTarget::Ticket,
                        on_failure: None,
                    },
                }],
            })
            .unwrap();
        workspace
            .set_automation_enabled(&automation.id, true)
            .unwrap();
        automation.id
    };
    let created = enable(&mut workspace, Trigger::TicketCreated, vec![]);
    let earlier = workspace.create_ticket("Before tag notifications").unwrap();
    workspace.add_tag(&earlier.reference, "ready").unwrap();
    let tagged = enable(
        &mut workspace,
        Trigger::TagAdded {
            tag: "ready".into(),
        },
        vec![Condition::Tag {
            tag: "bug".into(),
            has: true,
        }],
    );
    let ticket = workspace.create_ticket("Fix login").unwrap();
    workspace.add_tag(&ticket.reference, "other").unwrap();
    let head = workspace.workspace_event_head().unwrap();
    let deny_tags = |context: AuthContext<'_>| match context.action {
        AuthAction::Read {
            table_name: "ticket_tags",
            column_name: "tag_name",
        } => Authorization::Deny,
        _ => Authorization::Allow,
    };
    workspace.connection.authorizer(Some(deny_tags));
    assert_eq!(workspace.queue_automation_runs().unwrap(), 2);
    for id in [&created, &tagged] {
        assert_eq!(workspace.automation_cursor(id).unwrap(), Some(head));
    }

    workspace
        .connection
        .authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    workspace.add_tag(&ticket.reference, "ready").unwrap();
    workspace.connection.authorizer(Some(deny_tags));
    assert!(workspace.queue_automation_runs().is_err());
    assert_eq!(workspace.automation_cursor(&tagged).unwrap(), Some(head));

    workspace
        .connection
        .authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    assert_eq!(workspace.queue_automation_runs().unwrap(), 1);
    assert_eq!(workspace.automation_runs(&tagged).unwrap().len(), 1);
    assert_eq!(workspace.queue_automation_runs().unwrap(), 0);
}
