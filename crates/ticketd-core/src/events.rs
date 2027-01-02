//! The Workspace event log: one row per committed ticket change, which Automations
//! are triggered from (ADR 0012). The log is device-local and kept 90 days.
//!
//! Rows are written by triggers on `tickets`, `ticket_tags` and `activities`, so every
//! write path (commands, batches, source refresh, Workspace sync) logs in the
//! transaction that makes the change without knowing about the log. Who made the
//! change is the one thing a trigger cannot see; see [`set_actor`].

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "workspace_events",
    "the device-local event log Automations read; kept 90 days",
    Unchanged,
)]);

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Error, Workspace};

/// Set by the host on every harness process it starts for an Automation run (to the
/// run's ID). The ticketd CLI started with it logs its writes with actor `automation`,
/// which is what keeps an Automation from triggering Automations.
pub const AUTOMATION_RUN_ID_VARIABLE: &str = "TICKETD_AUTOMATION_RUN_ID";

const RETENTION_DAYS: i64 = 90;

/// The ticket fields whose change is a `ticket.updated` event.
const TICKET_FIELDS: [&str; 4] = ["title", "body", "project_id", "plan_id"];

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspaceEventType {
    #[serde(rename = "ticket.created")]
    TicketCreated,
    /// The title, description, type, project or plan changed.
    #[serde(rename = "ticket.updated")]
    TicketUpdated,
    #[serde(rename = "ticket.status_changed")]
    TicketStatusChanged,
    #[serde(rename = "ticket.tag_added")]
    TicketTagAdded,
    #[serde(rename = "ticket.tag_removed")]
    TicketTagRemoved,
    /// An authored update was posted on the ticket.
    #[serde(rename = "activity.created")]
    ActivityCreated,
    /// The assigned Agent changed, or was cleared.
    #[serde(rename = "ticket.assigned")]
    TicketAssigned,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Who made a logged change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceActor {
    Person,
    /// An Automation's own step, or the CLI run by an Automation run's agent.
    Automation,
    /// A refresh of an external ticket source (such as GitHub) brought the change
    /// in. It starts Automations like a change made here.
    Sync,
    /// Workspace sync applied a change made on another desktop, whoever made it
    /// there. It starts no Automation here: each desktop reacts only to changes
    /// made on it and to its ticket sources (ADR 0012; provisional).
    WorkspaceSync,
    /// A ticket moved because a Project's statuses were set up: its status was deleted,
    /// moved back by the Undo, or given another kind. It starts no Automation: one change
    /// could otherwise start dozens of Agents.
    StatusSetup,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceEvent {
    /// Grows with every event and is never reused: the cursor a reader keeps.
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: WorkspaceEventType,
    pub at: String,
    pub ticket_id: String,
    /// What changed, before and after, as an object of the changed fields. A created
    /// ticket, an added tag and a posted update have no previous value; a removed tag
    /// has no current one.
    pub previous: Option<serde_json::Value>,
    pub current: Option<serde_json::Value>,
    pub actor: WorkspaceActor,
}

/// Step 67. `ticket.updated` lists only the fields that differ, and `IS NOT` keeps a
/// write that changes nothing out of the log.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    create(connection)?;
    Ok(())
}

/// Format version 81: what Workspace sync applies is logged with an actor of its
/// own, `workspace_sync`, apart from a ticket source's `sync`. Events already
/// logged keep the actor they have.
pub(crate) fn migrate_workspace_sync_actor(connection: &Connection) -> Result<(), Error> {
    create(connection)
}

/// The log and its triggers, as they are now. Safe to run again.
fn create(connection: &Connection) -> Result<(), Error> {
    let pairs = TICKET_FIELDS
        .map(|field| format!("SELECT '{field}' AS field, OLD.{field} AS old, NEW.{field} AS new"))
        .join(" UNION ALL ");
    let differs = TICKET_FIELDS
        .map(|field| format!("OLD.{field} IS NOT NEW.{field}"))
        .join(" OR ");
    let created = created_values("NEW");
    // Workspace sync applies incoming files with capture switched off; that flag also
    // names the actor. Other actors are set per connection (`set_actor`).
    let log = "INSERT INTO workspace_events (type, ticket_id, previous, current, actor) SELECT";
    let actor =
        "CASE (SELECT applying FROM sync_capture) WHEN 1 THEN 'workspace_sync' ELSE 'person' END";
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS workspace_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            type TEXT NOT NULL,
            at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
            ticket_id TEXT NOT NULL REFERENCES tickets(id),
            previous TEXT,
            current TEXT,
            actor TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS workspace_events_at ON workspace_events(at);
         DROP TRIGGER IF EXISTS workspace_event_ticket_created;
         DROP TRIGGER IF EXISTS workspace_event_ticket_updated;
         DROP TRIGGER IF EXISTS workspace_event_ticket_status_changed;
         DROP TRIGGER IF EXISTS workspace_event_ticket_tag_added;
         DROP TRIGGER IF EXISTS workspace_event_ticket_tag_removed;
         DROP TRIGGER IF EXISTS workspace_event_activity_created;
         CREATE TRIGGER workspace_event_ticket_created AFTER INSERT ON tickets BEGIN
             {log} 'ticket.created', NEW.id, NULL, {created}, {actor};
         END;
         CREATE TRIGGER workspace_event_ticket_updated AFTER UPDATE OF title, body, project_id, plan_id ON tickets
         WHEN {differs} BEGIN
             {log} 'ticket.updated', NEW.id,
                 (SELECT json_group_object(field, old) FROM ({pairs}) WHERE old IS NOT new),
                 (SELECT json_group_object(field, new) FROM ({pairs}) WHERE old IS NOT new),
                 {actor};
         END;
         CREATE TRIGGER workspace_event_ticket_status_changed AFTER UPDATE OF status ON tickets
         WHEN OLD.status IS NOT NEW.status BEGIN
             {log} 'ticket.status_changed', NEW.id, json_object('status', OLD.status),
                 json_object('status', NEW.status), {actor};
         END;
         CREATE TRIGGER workspace_event_ticket_tag_added AFTER INSERT ON ticket_tags BEGIN
             {log} 'ticket.tag_added', NEW.ticket_id, NULL, json_object('tag', NEW.tag_name), {actor};
         END;
         CREATE TRIGGER workspace_event_ticket_tag_removed AFTER DELETE ON ticket_tags BEGIN
             {log} 'ticket.tag_removed', OLD.ticket_id, json_object('tag', OLD.tag_name), NULL, {actor};
         END;
         CREATE TRIGGER workspace_event_activity_created AFTER INSERT ON activities BEGIN
             {log} 'activity.created', NEW.ticket_id, NULL,
                 json_object('id', NEW.id, 'brief', NEW.brief, 'editing_agent', NEW.editing_agent),
                 {actor};
         END;"
    ))?;
    Ok(())
}

/// What a `ticket.created` event carries, read from the ticket row named `row`.
fn created_values(row: &str) -> String {
    format!(
        "json_object('title', {row}.title, 'body', {row}.body, 'status', {row}.status, \
         'project_id', {row}.project_id, 'plan_id', {row}.plan_id)"
    )
}

/// The actor this connection's writes are logged with, in place of the default
/// (`person`, or `workspace_sync` while Workspace sync applies incoming files).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Acting {
    Automation,
    Sync,
    StatusSetup,
    /// Log nothing: the first import of a ticket source.
    Silent,
}

impl Acting {
    fn as_str(self) -> &'static str {
        match self {
            Self::Automation => "automation",
            Self::Sync => "sync",
            Self::StatusSetup => "status_setup",
            Self::Silent => "silent",
        }
    }
}

/// The actor set on this connection, if any.
pub(crate) fn actor(connection: &Connection) -> Result<Option<Acting>, Error> {
    let marked: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'workspace_event_actor')",
        )?
        .query_row([], |row| row.get(0))?;
    if !marked {
        return Ok(None);
    }
    let kind: Option<String> = connection
        .prepare_cached("SELECT kind FROM workspace_event_actor")?
        .query_row([], |row| row.get(0))
        .optional()?;
    Ok(kind.map(|kind| match kind.as_str() {
        "automation" => Acting::Automation,
        "sync" => Acting::Sync,
        "status_setup" => Acting::StatusSetup,
        _ => Acting::Silent,
    }))
}

/// Set or clear the actor of this connection's later writes. Connection-scoped like
/// `act_for_chat`: a TEMP trigger restamps each row the permanent triggers log, which
/// keeps every write path unchanged. Set inside a savepoint, it is undone with it.
pub(crate) fn set_actor(connection: &Connection, acting: Option<Acting>) -> Result<(), Error> {
    // Inside a trigger body SQLite rejects a schema-qualified table, hence the
    // unqualified `workspace_events`.
    connection.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS workspace_event_actor (kind TEXT NOT NULL);
         DELETE FROM workspace_event_actor;
         CREATE TEMP TRIGGER IF NOT EXISTS workspace_event_actor_applied AFTER INSERT ON main.workspace_events BEGIN
             UPDATE workspace_events SET actor = (SELECT kind FROM workspace_event_actor)
             WHERE id = NEW.id AND EXISTS (SELECT 1 FROM workspace_event_actor WHERE kind <> 'silent');
             DELETE FROM workspace_events
             WHERE id = NEW.id AND EXISTS (SELECT 1 FROM workspace_event_actor WHERE kind = 'silent');
         END;",
    )?;
    if let Some(acting) = acting {
        connection.execute(
            "INSERT INTO workspace_event_actor (kind) VALUES (?1)",
            [acting.as_str()],
        )?;
    }
    Ok(())
}

/// The instant `days` days before `now`, written as the timestamps it is compared with
/// are, so a retention delete compares text instead of converting every row.
pub(crate) fn cutoff(connection: &Connection, now: &str, days: i64) -> Result<String, Error> {
    Ok(connection
        .prepare_cached("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', julianday(?1) - ?2)")?
        .query_row(params![now, days], |row| row.get(0))?)
}

/// The id of the newest event ever logged, 0 before the first. Expiry does not lower it.
pub(crate) fn head(connection: &Connection) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached("SELECT seq FROM sqlite_sequence WHERE name = 'workspace_events'")?
        .query_row([], |row| row.get(0))
        .optional()?
        .unwrap_or(0))
}

/// Make one event of each ticket created after `since`. Several write paths create a
/// ticket and then fill it in (create with content, a source import, an incoming sync
/// file); without this a new ticket would also read as updated and as changing status.
/// The created event takes the values the ticket ended up with. Call it at the end of
/// such a write, inside its transaction, with the head read at its start.
pub(crate) fn fold_into_creation(connection: &Connection, since: i64) -> Result<(), Error> {
    // Nor did filling it in move it: a type or Project it was made with did not bring it
    // to its first step from elsewhere, so that step's Agent starts like for any new one.
    connection
        .prepare_cached(
            "DELETE FROM workflow_visit_details WHERE came_with IS NOT NULL AND number IN (
                 SELECT h.number FROM workspace_events e
                   JOIN ticket_history h ON h.ticket_id = e.ticket_id
                  WHERE e.id > ?1 AND e.type = 'ticket.created')",
        )?
        .execute([since])?;
    let can_fold: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workspace_events WHERE id > ?1 AND type = 'ticket.created')
                AND EXISTS(SELECT 1 FROM workspace_events WHERE id > ?1 AND type IN ('ticket.updated', 'ticket.status_changed', 'ticket.assigned'))",
        )?
        .query_row([since], |row| row.get(0))?;
    if !can_fold {
        return Ok(());
    }
    let deleted = connection
        .prepare_cached(
            "DELETE FROM workspace_events WHERE id > ?1 AND type IN ('ticket.updated', 'ticket.status_changed', 'ticket.assigned')
             AND ticket_id IN (SELECT ticket_id FROM workspace_events WHERE id > ?1 AND type = 'ticket.created')",
        )?
        .execute([since])?;
    if deleted == 0 {
        return Ok(());
    }
    let created = created_values("tickets");
    connection
        .prepare_cached(&format!(
            "UPDATE workspace_events SET current = (
                 SELECT json_patch(json_patch({created}, CASE WHEN type_id IS NULL THEN '{{}}'
                     ELSE json_object('ticket_type', type_id) END),
                     CASE WHEN chosen_type IS NOT NULL AND assigned_agent_id IS NOT NULL
                     THEN json_object('assigned_agent', assigned_agent_id) ELSE '{{}}' END)
                   FROM tickets WHERE tickets.id = ticket_id)
             WHERE id > ?1 AND type = 'ticket.created'"
        ))?
        .execute([since])?;
    Ok(())
}

impl WorkspaceEventType {
    fn from_stored(text: &str) -> Option<Self> {
        match text {
            "ticket.created" => Some(Self::TicketCreated),
            "ticket.updated" => Some(Self::TicketUpdated),
            "ticket.status_changed" => Some(Self::TicketStatusChanged),
            "ticket.tag_added" => Some(Self::TicketTagAdded),
            "ticket.tag_removed" => Some(Self::TicketTagRemoved),
            "activity.created" => Some(Self::ActivityCreated),
            "ticket.assigned" => Some(Self::TicketAssigned),
            _ => None,
        }
    }
}

impl WorkspaceActor {
    fn from_stored(text: &str) -> Option<Self> {
        match text {
            "person" => Some(Self::Person),
            "automation" => Some(Self::Automation),
            "sync" => Some(Self::Sync),
            "workspace_sync" => Some(Self::WorkspaceSync),
            "status_setup" => Some(Self::StatusSetup),
            _ => None,
        }
    }
}

fn parse_event_type(text: &str) -> Result<WorkspaceEventType, Error> {
    match WorkspaceEventType::from_stored(text) {
        Some(kind) => Ok(kind),
        None => Ok(serde_json::from_value(serde_json::Value::String(
            text.to_owned(),
        ))?),
    }
}

fn parse_actor(text: &str) -> Result<WorkspaceActor, Error> {
    match WorkspaceActor::from_stored(text) {
        Some(actor) => Ok(actor),
        None => Ok(serde_json::from_value(serde_json::Value::String(
            text.to_owned(),
        ))?),
    }
}

/// `Workspace::workspace_events_after`, for a caller inside a transaction.
pub(crate) fn after(
    connection: &Connection,
    cursor: i64,
    limit: u32,
) -> Result<Vec<WorkspaceEvent>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, type, at, ticket_id, previous,
                CASE WHEN type = 'ticket.status_changed' THEN json_remove(current, '$._inbox_review') ELSE current END,
                actor FROM workspace_events
             WHERE id > ?1 ORDER BY id LIMIT ?2",
    )?;
    let mut rows = statement.query(params![cursor, limit])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let kind = parse_event_type(row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?)?;
        let actor = parse_actor(row.get_ref(6)?.as_str().map_err(rusqlite::Error::from)?)?;
        let previous = row
            .get_ref(4)?
            .as_str_or_null()
            .map_err(rusqlite::Error::from)?
            .map(serde_json::from_str)
            .transpose()?;
        let current = row
            .get_ref(5)?
            .as_str_or_null()
            .map_err(rusqlite::Error::from)?
            .map(serde_json::from_str)
            .transpose()?;
        events.push(WorkspaceEvent {
            id: row.get(0)?,
            kind,
            at: row.get(2)?,
            ticket_id: row.get(3)?,
            previous,
            current,
            actor,
        });
    }
    Ok(events)
}

impl Workspace {
    /// Events logged after `cursor` (an event id, 0 for the start), oldest first, at
    /// most `limit`. A reader keeps the id of the last event it handled as its cursor.
    pub fn workspace_events_after(
        &self,
        cursor: i64,
        limit: u32,
    ) -> Result<Vec<WorkspaceEvent>, Error> {
        after(&self.connection, cursor, limit)
    }

    /// The id of the newest event ever logged: where a reader that wants only what
    /// happens from now on starts its cursor.
    pub fn workspace_event_head(&self) -> Result<i64, Error> {
        head(&self.connection)
    }

    /// Marks this connection as writing inside an Automation run (the CLI run by the
    /// run's agent, see `AUTOMATION_RUN_ID_VARIABLE`, or an Automation's own step):
    /// what it changes is logged with actor `automation`.
    pub fn act_for_automation(&mut self) -> Result<(), Error> {
        set_actor(&self.connection, Some(Acting::Automation))
    }

    /// Marks this connection as the CLI run by the Agent of the run `run_id`. An
    /// Agent at a Workflow step writes as an Agent in a Chat does; any other run
    /// writes as an Automation.
    pub fn act_for_run(&mut self, run_id: &str) -> Result<(), Error> {
        if crate::workflow_runs::is_step_run(&self.connection, run_id)? {
            return Ok(());
        }
        self.act_for_automation()
    }

    /// The housekeeping a host runs at launch and once a day: removes replaced versions
    /// older than 30 days, and Workspace events and finished Automation runs more than
    /// 90 days before `now` (the database clock when omitted). A run is kept while
    /// this device's Chat journal still holds unsaved history for its Chat.
    pub fn upkeep(&mut self, now: Option<&str>) -> Result<(), Error> {
        self.expire_versions(now)?;
        self.expire_attachment_revisions(None, now)?;
        let now = crate::source::clock(&self.connection, now)?;
        self.connection.execute(
            "DELETE FROM workspace_events WHERE at < ?1",
            [cutoff(&self.connection, &now, RETENTION_DAYS)?],
        )?;
        if !crate::automation_runs::has_expired(&self.connection, &now)? {
            return Ok(());
        }
        // A Chat with unsaved journal history must outlive its run until the
        // history is saved, or the replay would have nowhere to go.
        match crate::chats::journal::with_pending_chat_ids(self, |workspace, pending| {
            crate::automation_runs::expire(&mut workspace.connection, &now, pending)
        }) {
            Ok(()) => {}
            Err(crate::chats::journal::UpkeepJournalError::Journal(error)) => {
                tracing::warn!(%error, "kept Automation runs because the Chat journal could not be read");
            }
            Err(crate::chats::journal::UpkeepJournalError::Workspace(error)) => return Err(error),
        }
        Ok(())
    }
}
