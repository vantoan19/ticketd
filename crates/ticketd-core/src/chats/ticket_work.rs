use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "ticket_work_attempts",
    "device-local worker lifecycle; its ordinary Activities are exported with tickets",
    Moves,
)]);

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use super::{Chat, credit, invalid, name, named, read_chat, receipt, sub_agents};
use crate::{Activity, Error, Workspace, activities, change_token, inbox, write_scope};

const TASK_LIMIT: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TicketWorkWorker {
    Main,
    SubAgent { native_id: String },
    UnidentifiedSubAgent,
}

impl TicketWorkWorker {
    pub fn sub_agent(&self) -> Option<&str> {
        match self {
            Self::SubAgent { native_id } => Some(native_id),
            Self::Main | Self::UnidentifiedSubAgent => None,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketWorkState {
    Working,
    Interrupted,
    Ended,
    Finished,
    ChangedFocus,
    Dismissed,
}

/// The local lifecycle of an attempt. Its Activities are ordinary synced records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketWorkAttempt {
    pub id: String,
    pub ticket_id: String,
    pub chat_id: String,
    pub worker: TicketWorkWorker,
    pub task: String,
    pub started_at: String,
    pub state: TicketWorkState,
    pub result_activity_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::RecordOrigin>,
    /// The Harness of the Turn the work began in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketWorkAction {
    Start,
    Progress,
    Finish,
}

impl TicketWorkAction {
    pub(crate) const KEYS: &[&str] = &["start", "progress", "finish"];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Progress => "progress",
            Self::Finish => "finish",
        }
    }

    pub(crate) fn parse(key: &str) -> Option<Self> {
        [Self::Start, Self::Progress, Self::Finish]
            .into_iter()
            .find(|action| action.key() == key)
    }
}

/// The durable Activity created by one operation and the local attempt it describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketWorkReceipt {
    pub attempt_id: String,
    pub worker: TicketWorkWorker,
    pub activity: Activity,
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    crate::format::add_column_if_missing(
        connection,
        "chat_record_writes",
        "explicit_work",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS ticket_work_attempts (
            id TEXT PRIMARY KEY,
            ticket_id TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
            chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            worker_key TEXT NOT NULL,
            worker TEXT NOT NULL,
            turn_id TEXT,
            sub_agent_run_id TEXT,
            task TEXT NOT NULL,
            started_at TEXT NOT NULL,
            state TEXT NOT NULL,
            result_activity_id TEXT
        );
        CREATE INDEX IF NOT EXISTS ticket_work_attempts_ticket ON ticket_work_attempts(ticket_id);
        CREATE INDEX IF NOT EXISTS ticket_work_attempts_worker ON ticket_work_attempts(chat_id, worker_key);
        CREATE UNIQUE INDEX IF NOT EXISTS ticket_work_attempts_active
            ON ticket_work_attempts(chat_id, worker_key) WHERE state = 'working';",
    )?;
    change_token::track(connection, "ticket_work_attempts")
}

// A recorded worker lifetime, not the latest turn or run. Resuming never revives an
// earlier attempt. The host already settles both lifetimes after stop or contact loss.
const LIFETIME: &str = "CASE WHEN w.sub_agent_run_id IS NULL THEN t.state ELSE r.state END";
const JOINS: &str = "LEFT JOIN chat_turns t ON t.id = w.turn_id
                     LEFT JOIN chat_sub_agent_runs r ON r.id = w.sub_agent_run_id";
const STATE: &str = "CASE
    WHEN w.state <> 'working' THEN w.state
    WHEN (w.sub_agent_run_id IS NULL AND t.state = 'active') OR r.state = 'running' THEN 'working'
    WHEN (w.sub_agent_run_id IS NULL AND t.state = 'completed') OR r.state = 'completed' THEN 'ended'
    ELSE 'interrupted' END";

fn worker_from_row(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<TicketWorkWorker> {
    serde_json::from_str(&row.get::<_, String>(index)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn attempt_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TicketWorkAttempt> {
    Ok(TicketWorkAttempt {
        id: row.get(0)?,
        ticket_id: row.get(1)?,
        chat_id: row.get(2)?,
        worker: worker_from_row(row, 3)?,
        task: row.get(4)?,
        started_at: row.get(5)?,
        state: named(row, 6)?,
        result_activity_id: row.get(7)?,
        harness: row.get(8)?,
        origin: crate::provenance::projected(row, 9)?,
    })
}

fn attempts(
    connection: &Connection,
    where_clause: &str,
    parameter: Option<&str>,
) -> Result<Vec<TicketWorkAttempt>, Error> {
    // The attempt begins with an ordinary Activity and shares its original origin.
    let origin =
        crate::provenance::projection(crate::provenance::Kind::Activity, "w.id", "w.ticket_id");
    let mut statement = connection.prepare_cached(&format!(
        "SELECT w.id, w.ticket_id, w.chat_id, w.worker, w.task, w.started_at,
                {STATE}, w.result_activity_id, t.harness, {origin}
         FROM ticket_work_attempts w {JOINS} WHERE {where_clause}
         ORDER BY w.rowid DESC"
    ))?;
    let rows = statement.query_map(params_from_iter(parameter), attempt_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

struct Worker {
    owner: TicketWorkWorker,
    key: String,
    turn: Option<String>,
    run: Option<String>,
    tool_id: Option<String>,
}

impl Worker {
    fn resolve(
        connection: &Connection,
        chat: &Chat,
        call: Option<&str>,
        reference: &str,
    ) -> Result<Self, Error> {
        let inactive = || invalid("track work from a currently active worker in this Chat");
        if chat.trashed {
            return Err(inactive());
        }
        let caller = credit::work_caller(connection, &chat.id, call, reference)?;
        let turn = chat.active_turn.as_ref().map(|turn| turn.id.clone());
        match caller {
            credit::WorkCaller::Main { turn_id, tool_id } => {
                if turn.is_none() || turn_id.is_some_and(|id| turn.as_ref() != Some(&id)) {
                    return Err(inactive());
                }
                Ok(Self {
                    owner: TicketWorkWorker::Main,
                    key: "main".to_owned(),
                    turn,
                    run: None,
                    tool_id,
                })
            }
            credit::WorkCaller::SubAgent {
                native_id,
                position,
                tool_id,
            } => {
                let record = sub_agents::read_record(
                    connection,
                    &sub_agents::record_id(&chat.id, &native_id),
                )?;
                let run = record
                    .as_ref()
                    .and_then(super::ChatSubAgent::latest)
                    .filter(|run| {
                        run.state == super::ChatSubAgentState::Running && run.position <= position
                    })
                    .ok_or_else(inactive)?;
                let key = format!("sub:{native_id}");
                Ok(Self {
                    owner: TicketWorkWorker::SubAgent { native_id },
                    key,
                    turn: run.turn_id.clone(),
                    run: Some(run.id.clone()),
                    tool_id: Some(tool_id),
                })
            }
            credit::WorkCaller::Unknown => {
                let turn = turn.ok_or_else(inactive)?;
                // An uncertain caller has no authority over known workers, or over
                // another uncertain caller's attempt. Exact but unresolved calls
                // can still retry under their own tool identifier.
                let command = call
                    .map(str::to_owned)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let key = format!("unknown:{turn}:{reference}:{command}");
                Ok(Self {
                    owner: TicketWorkWorker::UnidentifiedSubAgent,
                    key,
                    turn: Some(turn),
                    run: None,
                    tool_id: None,
                })
            }
        }
    }
}

fn record(
    scope: &write_scope::WriteScope<'_>,
    chat: &Chat,
    worker: Worker,
    ticket_id: &str,
    action: TicketWorkAction,
    text: &str,
) -> Result<TicketWorkReceipt, Error> {
    let active: Option<(String, String, String, bool, TicketWorkState)> = scope
        .query_row(
            &format!("SELECT w.id, w.ticket_id, w.task, w.turn_id IS ?3 AND w.sub_agent_run_id IS ?4, {STATE}
             FROM ticket_work_attempts w {JOINS}
             WHERE w.chat_id = ?1 AND w.worker_key = ?2 AND w.state = 'working'"),
            params![chat.id, worker.key, worker.turn, worker.run],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, named(row, 4)?)),
        )
        .optional()?;
    if action == TicketWorkAction::Start
        && let Some((id, current_ticket, task, true, _)) = &active
        && current_ticket == ticket_id
        && task == text
        && let Ok(activity) = activities::get(scope, ticket_id, id)
    {
        return Ok(TicketWorkReceipt {
            attempt_id: id.clone(),
            worker: worker.owner,
            activity,
        });
    }
    let attempt = match action {
        TicketWorkAction::Start => {
            if let Some((id, _, _, _, state)) = active {
                let settled = match state {
                    TicketWorkState::Working => TicketWorkState::ChangedFocus,
                    other => other,
                };
                scope.execute(
                    "UPDATE ticket_work_attempts SET state = ?2 WHERE id = ?1",
                    params![id, name(settled)?],
                )?;
            }
            None
        }
        TicketWorkAction::Progress | TicketWorkAction::Finish => {
            if worker.owner == TicketWorkWorker::UnidentifiedSubAgent {
                return Err(invalid(
                    "this sub-agent could not be identified; use an ordinary Activity to report progress or a result",
                ));
            }
            Some(
                active
                    .filter(|(_, current_ticket, _, same_run, _)| {
                        current_ticket == ticket_id && *same_run
                    })
                    .ok_or_else(|| {
                        invalid("this worker is not tracking the ticket; start work first")
                    })?
                    .0,
            )
        }
    };
    let brief = match action {
        TicketWorkAction::Start => format!("Started work · {text}"),
        TicketWorkAction::Progress | TicketWorkAction::Finish => text.to_owned(),
    };
    // The program writing is the one that runs the worker's Turn.
    let harness: Option<String> = scope
        .query_row(
            "SELECT harness FROM chat_turns WHERE id = ?1",
            [&worker.turn],
            |row| row.get(0),
        )
        .optional()?;
    let harness = harness.as_deref().unwrap_or(&chat.harness);
    let activity = activities::add_with_work_action(
        scope,
        ticket_id,
        &brief,
        Some(harness),
        Some(action),
        None,
    )?;
    // Keep the established worker on the ordinary Activity receipt. A stored
    // tool ID resolves exact credit even when a different kind of write in an
    // overlapping shell Step could otherwise match this Activity.
    let unknown = (worker.owner == TicketWorkWorker::UnidentifiedSubAgent)
        .then(|| format!("ticketd:unidentified:{}", activity.id));
    scope.execute(
        "UPDATE chat_record_writes SET explicit_work = 1, call_id = ?2 WHERE activity_id = ?1",
        params![
            activity.id,
            worker.tool_id.as_deref().or(unknown.as_deref())
        ],
    )?;
    inbox::record(
        scope,
        ticket_id,
        "activity",
        &activity.id,
        &brief,
        Some(harness),
    )?;
    let attempt_id = if let Some(id) = attempt {
        if action == TicketWorkAction::Finish {
            scope.execute(
                "UPDATE ticket_work_attempts SET state = 'finished', result_activity_id = ?2 WHERE id = ?1",
                params![id, activity.id],
            )?;
        }
        id
    } else {
        scope.execute(
            "INSERT INTO ticket_work_attempts
             (id, ticket_id, chat_id, worker_key, worker, turn_id, sub_agent_run_id, task, started_at, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'working')",
            params![
                activity.id, ticket_id, chat.id, worker.key, serde_json::to_string(&worker.owner)?,
                worker.turn, worker.run, text, activity.reported_at
            ],
        )?;
        if worker.owner == TicketWorkWorker::Main
            && let Some(turn) = &worker.turn
        {
            super::log(scope, &chat.id, "turn", turn)?;
        }
        activity.id.clone()
    };
    Ok(TicketWorkReceipt {
        attempt_id,
        worker: worker.owner,
        activity,
    })
}

impl Workspace {
    /// Whether the host has recorded the calling Step yet. The CLI can give a
    /// keyed call a short chance to arrive ahead of the write.
    pub fn ticket_work_call_observed(&self) -> Result<bool, Error> {
        let Some((chat, Some(key))) = receipt::writer(&self.connection)? else {
            return Ok(true);
        };
        credit::work_call_observed(&self.connection, &chat, &key)
    }

    /// Start, report progress on, or finish optional work from the calling Chat
    /// worker. This leaves the ticket's status alone.
    pub fn record_ticket_work(
        &mut self,
        reference: &str,
        action: TicketWorkAction,
        text: &str,
        request_id: Option<&str>,
    ) -> Result<TicketWorkReceipt, Error> {
        let text = text.trim();
        if activities::is_blank_brief(text) {
            return Err(Error::EmptyActivityBrief);
        }
        if action == TicketWorkAction::Start
            && (text.chars().count() > TASK_LIMIT || text.contains(['\r', '\n']))
        {
            return Err(invalid("give a task on one line of at most 240 characters"));
        }
        if request_id.is_some_and(|id| id.trim().is_empty()) {
            return Err(Error::EmptyRequestId);
        }
        write_scope::run(&self.connection, |scope| {
            let (chat_id, call) = receipt::writer(scope)?
                .ok_or_else(|| invalid("track work from inside a ticketd Chat"))?;
            let canonical =
                serde_json::to_string(&("ticket_work", &chat_id, action, reference, text))?;
            if let Some(id) = request_id {
                if let Some(result) = crate::write_scope::replay_outcome(scope, id, &canonical)? {
                    return Ok(result);
                }
                crate::upload_destination::reject_reserved_request(scope, id)?;
            }
            let ticket = scope.editable_ticket(reference)?;
            let chat = read_chat(scope, &chat_id)?;
            let worker = Worker::resolve(scope, &chat, call.as_deref(), &ticket.reference)?;
            if action == TicketWorkAction::Finish {
                crate::workflow_runs::guard_direct_move(scope, &ticket.id)?;
            }
            let result = record(scope, &chat, worker, &ticket.id, action, text)?;
            if let Some(id) = request_id {
                crate::write_scope::save_outcome(scope, id, &canonical, &result)?;
            }
            Ok(result)
        })
    }

    /// Record the named result of a person-driven Workflow Chat. The visit,
    /// report, move, and end of work share the same transaction.
    pub fn finish_workflow_work(
        &mut self,
        reference: &str,
        outcome: &str,
        brief: &str,
        request_id: Option<&str>,
    ) -> Result<TicketWorkReceipt, Error> {
        let brief = brief.trim();
        if activities::is_blank_brief(brief) {
            return Err(Error::EmptyActivityBrief);
        }
        if request_id.is_some_and(|id| id.trim().is_empty()) {
            return Err(Error::EmptyRequestId);
        }
        // An Agent at a step: its folder is looked at and saved first, because Git
        // never runs under the write lock.
        let mut checked = None;
        if let Some((chat_id, _)) = receipt::writer(&self.connection)?
            && let Some(bound) = crate::workflow_runs::work(&self.connection, &chat_id)?
            && bound.result_receipt.is_none()
        {
            let found: String = self.connection.query_row(
                "SELECT id FROM tickets WHERE reference = ?1",
                [reference],
                |row| row.get(0),
            )?;
            if found == bound.ticket {
                checked = Some(match &bound.run {
                    Some(run) => self.check_step_folder(run, reference)?,
                    None => self.check_driven_folder(&chat_id, reference, &bound.agent_name)?,
                });
            }
        }
        write_scope::run(&self.connection, |scope| {
            let (chat_id, call) = receipt::writer(scope)?
                .ok_or_else(|| invalid("give a step result from the ticket's Workflow Chat"))?;
            if crate::events::actor(scope)? == Some(crate::events::Acting::Automation) {
                return Err(invalid(
                    "give a step result from the ticket's Workflow Chat",
                ));
            }
            let bound = crate::workflow_runs::work(scope, &chat_id)?.ok_or_else(|| {
                invalid("start the Agent on this step in the app before giving a result")
            })?;
            let ticket = scope.ticket_even_if_trashed(reference)?;
            if ticket.id != bound.ticket {
                return Err(invalid(
                    "give the result for the ticket this Chat started on",
                ));
            }
            let input = serde_json::to_string(&(outcome, brief))?;
            let canonical =
                serde_json::to_string(&("workflow_work", &chat_id, &reference, &input))?;
            if let Some(id) = request_id {
                if let Some(result) = write_scope::replay_outcome(scope, id, &canonical)? {
                    return Ok(result);
                }
                crate::upload_destination::reject_reserved_request(scope, id)?;
            }
            if let Some(saved) = &bound.result_receipt {
                if bound.result_input.as_ref() == Some(&input) {
                    let receipt = serde_json::from_str(saved)?;
                    if let Some(id) = request_id {
                        write_scope::save_outcome(scope, id, &canonical, &receipt)?;
                    }
                    return Ok(receipt);
                }
                return Err(invalid(
                    "this Chat already gave its result; start new work in the app",
                ));
            }
            // A saved result is returned above even from Trash; a new one needs the ticket out.
            let ticket = scope.editable_ticket(reference)?;
            let chat = read_chat(scope, &chat_id)?;
            let worker = Worker::resolve(scope, &chat, call.as_deref(), &ticket.reference)?;
            if worker.owner == TicketWorkWorker::UnidentifiedSubAgent {
                return Err(invalid(
                    "this sub-agent could not be identified; ask the main Agent to give the result",
                ));
            }
            let weighed = crate::workflow_runs::weigh_check(
                scope,
                reference,
                &chat_id,
                &bound.visit,
                (&bound.agent_id, &bound.agent_name),
                outcome,
            )?;
            let stays = weighed.as_ref().is_some_and(|check| check.stays);
            let activity = if stays {
                crate::ticket_change::post_update_by_id(
                    scope,
                    &ticket.id,
                    brief,
                    Some(&bound.agent_name),
                )?
            } else {
                crate::ticket_change::edit(
                    scope,
                    reference,
                    &crate::TicketPatch {
                        editing_agent: Some(bound.agent_name),
                        outcome: Some(crate::TakeWorkflowOutcome {
                            visit: Some(bound.visit),
                            outcome: Some(outcome.to_owned()),
                            words: Some(brief.to_owned()),
                            basis: None,
                        }),
                        ..Default::default()
                    },
                    crate::ticket_change::Mode::FinishWorkflowWork {
                        check_counts: weighed.as_ref().map(|check| check.counts()),
                    },
                )?
                .decision_activity
                .ok_or(Error::EmptyActivityBrief)?
            };
            match &weighed {
                Some(check) if check.stays => check.record_here(scope, &ticket.id, &activity.id)?,
                Some(check) => check.record_on_move(scope, &ticket.id, &activity.id)?,
                None => {}
            }
            scope.execute(
                "UPDATE record_origins SET agent_id = ?3,
                    work_action = CASE WHEN kind = 'activity' THEN 'finish' ELSE work_action END
                 WHERE ticket_id = ?1 AND (
                    (kind = 'activity' AND record_id = ?2)
                    OR (NOT ?4 AND id = (SELECT origin_id FROM ticket_history
                        WHERE ticket_id = ?1 AND kind = 'status' ORDER BY number DESC LIMIT 1))
                 )",
                params![ticket.id, activity.id, bound.agent_id, stays],
            )?;
            scope.execute(
                "UPDATE chat_record_writes SET explicit_work = 1, call_id = ?2 WHERE activity_id = ?1",
                params![activity.id, worker.tool_id],
            )?;
            let activity = activities::get(scope, &ticket.id, &activity.id)?;
            let attempt: Option<String> = scope
                .query_row(
                    "SELECT id FROM ticket_work_attempts
                 WHERE chat_id = ?1 AND ticket_id = ?2 AND worker_key = ?3 AND state = 'working'",
                    params![chat_id, ticket.id, worker.key],
                    |row| row.get(0),
                )
                .optional()?;
            scope.execute(
                "UPDATE ticket_work_attempts SET state = 'finished', result_activity_id = ?3
                 WHERE chat_id = ?1 AND ticket_id = ?2 AND state = 'working'",
                params![chat_id, ticket.id, activity.id],
            )?;
            let result = TicketWorkReceipt {
                attempt_id: attempt.unwrap_or_else(|| chat_id.clone()),
                worker: worker.owner,
                activity,
            };
            if let Some(run) = &bound.run {
                scope.execute(
                    "UPDATE automation_runs SET outcome = ?2 WHERE id = ?1",
                    params![run, outcome],
                )?;
            }
            for input in checked.iter().flat_map(|checked| &checked.evidence) {
                crate::evidence::record_in(scope, &ticket.reference, input, false)?;
            }
            scope.execute(
                "UPDATE workflow_chat_work SET result_input = ?2, result_receipt = ?3
                 WHERE chat_id = ?1",
                params![chat_id, input, serde_json::to_string(&result)?],
            )?;
            if let Some(id) = request_id {
                write_scope::save_outcome(scope, id, &canonical, &result)?;
            }
            Ok(result)
        })
    }

    pub fn ticket_work_attempts(&self, reference: &str) -> Result<Vec<TicketWorkAttempt>, Error> {
        self.read(|connection| {
            let id = crate::relationships::id(&connection.connection, reference)?;
            attempts(&connection.connection, "w.ticket_id = ?1", Some(&id))
        })
    }

    /// Open or interrupted attempts on this computer, independent of ticket status.
    pub fn visible_ticket_work(&self) -> Result<Vec<TicketWorkAttempt>, Error> {
        self.read(|connection| {
            attempts(
                &connection.connection,
                &format!(
                    "w.state IN ('working', 'interrupted') AND ({STATE}) IN ('working', 'interrupted')"
                ),
                None,
            )
        })
    }

    /// Explicit focus and a completed Workflow visit both suppress the linked-ticket
    /// fallback. A Chat remains open after its work is finished.
    pub fn main_turn_has_ticket_work(&self, chat: &str, turn: &str) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM ticket_work_attempts
                    WHERE chat_id = ?1 AND worker_key = 'main' AND turn_id = ?2)
                 OR EXISTS(SELECT 1 FROM workflow_chat_work
                    WHERE chat_id = ?1 AND result_receipt IS NOT NULL)",
            )?
            .query_row(params![chat, turn], |row| row.get(0))?)
    }

    /// Batched [`Self::main_turn_has_ticket_work`] for `(chat_id, turn_id)` pairs.
    /// Returns the set of `chat_id`s whose supplied main turn has recorded ticket work.
    pub fn main_turn_has_ticket_work_batch(
        &self,
        pairs: &[(&str, &str)],
    ) -> Result<HashSet<String>, Error> {
        if pairs.is_empty() {
            return Ok(HashSet::new());
        }
        let encoded = serde_json::to_string(pairs)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT DISTINCT w.chat_id
             FROM json_each(?1) p
             JOIN ticket_work_attempts w
               ON w.chat_id = json_extract(p.value, '$[0]')
              AND w.worker_key = 'main'
              AND w.turn_id = json_extract(p.value, '$[1]')
             UNION
             SELECT w.chat_id FROM json_each(?1) p
             JOIN workflow_chat_work w ON w.chat_id = json_extract(p.value, '$[0]')
             WHERE w.result_receipt IS NOT NULL",
        )?;
        let rows = statement
            .query_map([&encoded], |row| row.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        Ok(rows)
    }

    /// The highest-priority live request whose owner still uses the Chat's
    /// ticket links. Explicitly focused agents are placed by the work view.
    pub fn legacy_ticket_request(
        &self,
        chat: &str,
        live: &[&str],
    ) -> Result<Option<super::ChatInteractionKind>, Error> {
        if live.is_empty() {
            return Ok(None);
        }
        Ok(self
            .connection
            .prepare_cached(&format!(
                "SELECT i.kind FROM chat_interactions i
                WHERE i.chat_id = ?1 AND i.id IN (SELECT value FROM json_each(?2))
                  AND i.state = 'pending' AND i.kind IN ('approval', 'question') AND NOT EXISTS (
                    SELECT 1 FROM ticket_work_attempts w {JOINS}
                    WHERE w.chat_id = i.chat_id
                      AND w.worker_key = COALESCE('sub:' || i.sub_agent_id, 'main')
                      AND ({LIFETIME}) IN ('active', 'running'))
                ORDER BY i.kind LIMIT 1"
            ))?
            .query_row(params![chat, serde_json::to_string(live)?], |row| {
                named(row, 0)
            })
            .optional()?)
    }

    /// The most recent explicit focus of each identified worker still in its
    /// turn or run. A finished attempt can still anchor a later request.
    pub fn active_ticket_work_focus(&self) -> Result<Vec<TicketWorkAttempt>, Error> {
        self.read(|connection| {
            let origin = crate::provenance::projection(
                crate::provenance::Kind::Activity,
                "w.id",
                "w.ticket_id",
            );
            let mut statement = connection.connection.prepare_cached(&format!(
                "WITH latest AS (
                     SELECT MAX(rowid) AS max_rowid
                     FROM ticket_work_attempts
                     WHERE worker_key NOT LIKE 'unknown:%'
                     GROUP BY chat_id, worker_key
                 )
                 SELECT w.id, w.ticket_id, w.chat_id, w.worker, w.task, w.started_at,
                        {STATE}, w.result_activity_id, t.harness, {origin}
                 FROM latest
                 JOIN ticket_work_attempts w ON w.rowid = latest.max_rowid
                 {JOINS}
                 WHERE ({LIFETIME}) IN ('active', 'running')
                 ORDER BY w.rowid DESC"
            ))?;
            let rows = statement.query_map([], attempt_from_row)?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Clear only the exact interrupted attempt from the local attention view.
    pub fn dismiss_ticket_work(&mut self, id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            scope.execute(
                &format!(
                    "UPDATE ticket_work_attempts SET state = ?2 WHERE id = ?1
                         AND id IN (SELECT w.id FROM ticket_work_attempts w {JOINS}
                                    WHERE w.id = ?1 AND ({STATE}) = 'interrupted')"
                ),
                params![id, name(TicketWorkState::Dismissed)?],
            )?;
            Ok(())
        })
    }
}
