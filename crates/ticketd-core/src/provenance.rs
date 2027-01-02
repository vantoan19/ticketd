//! The facts known when a ticket record was made. The target can arrive
//! separately from its origin, and edits never replace creation facts.

use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "record_origins",
    "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action",
    Moves,
).legacy_export_order(33)]);

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sync_files::{self, SyncRecord};
use crate::{Error, TicketWorkAction, Workspace, change_token, format, history};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
const LABEL_LEN: usize = 80;

/// The actor recorded for the person using the desktop app.
const PERSON: &str = "Person";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Short labels captured at creation. The id identifies this fact, including
/// an individual link action when an item is reused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordOrigin {
    pub id: String,
    pub created_at: String,
    pub actor: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub device_label: Option<String>,
    pub checkout_label: Option<String>,
    pub channel: Option<OriginChannel>,
    pub source_label: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_action: Option<TicketWorkAction>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::WorkflowResultOrigin>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginChannel {
    CommandLine,
    Desktop,
    Automation,
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Activity,
    Status,
    Evidence,
    Attachment,
    AttachmentLink,
    Document,
    DocumentLink,
}

impl Kind {
    pub(crate) const ALL: [Self; 7] = [
        Self::Activity,
        Self::Status,
        Self::Evidence,
        Self::Attachment,
        Self::AttachmentLink,
        Self::Document,
        Self::DocumentLink,
    ];

    pub(crate) fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    fn key(self) -> &'static str {
        match self {
            Self::Activity => "activity",
            Self::Status => "status",
            Self::Evidence => "evidence",
            Self::Attachment => "attachment",
            Self::AttachmentLink => "attachment_link",
            Self::Document => "document",
            Self::DocumentLink => "document_link",
        }
    }
}

impl OriginChannel {
    pub(crate) const KEYS: &[&str] = &["command_line", "desktop", "automation"];

    fn parse(key: &str) -> Option<Self> {
        match key {
            "command_line" => Some(Self::CommandLine),
            "desktop" => Some(Self::Desktop),
            "automation" => Some(Self::Automation),
            _ => None,
        }
    }
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE record_origins (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            record_id TEXT NOT NULL,
            ticket_id TEXT,
            created_at TEXT NOT NULL,
            actor TEXT,
            device_label TEXT,
            checkout_label TEXT,
            channel TEXT,
            source_label TEXT,
            from_status TEXT,
            to_status TEXT,
            work_action TEXT
        );
        CREATE INDEX record_origins_by_target
            ON record_origins(kind, record_id, ticket_id, created_at DESC);",
    )?;
    format::add_column_if_missing(connection, "ticket_history", "origin_id", "TEXT")?;
    change_token::track(connection, "record_origins")
}

pub(crate) fn migrate_sync(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE VIEW portable_record_origins AS
         SELECT o.* FROM record_origins o WHERE o.kind NOT IN ('attachment', 'attachment_link')
            OR EXISTS (SELECT 1 FROM attachments a WHERE a.id = o.record_id AND a.kind = 'local_snapshot');",
    )?;
    history::migrate_synced_status_history(connection)?;
    crate::sync::migrate_record_origin_capture(connection)
}

// Origin labels are single display components. Neither free-form configuration
// nor a filesystem path should make a portable origin carry a private location.
pub(crate) fn label(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.contains(['/', '\\', ':']) || value.chars().any(char::is_control) {
        return None;
    }
    Some(value.chars().take(LABEL_LEN).collect())
}

pub(crate) fn short_folder(path: &Path) -> Option<String> {
    label(path.file_name()?.to_str()?)
}

/// Whether this connection is a command line's.
pub(crate) fn from_command_line(connection: &Connection) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'origin_command_line')",
        )?
        .query_row([], |row| row.get(0))?)
}

pub(crate) fn now(connection: &Connection) -> Result<String, Error> {
    Ok(connection
        .prepare_cached(&format!("SELECT {NOW}"))?
        .query_row([], |row| row.get(0))?)
}

#[derive(Clone)]
struct OriginContext {
    chat_harness: Option<String>,
    step_agent: Option<(String, String)>,
    checkout_label: Option<String>,
    channel: Option<OriginChannel>,
    device_label: Option<String>,
}

impl OriginContext {
    fn load(connection: &Connection) -> Result<Self, Error> {
        let chat = crate::chats::origin_chat(connection)?;
        let markers: (bool, bool) = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'origin_command_line'),
                        EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'acting_person')",
            )?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let channel = if markers.0 || chat.is_some() {
            Some(OriginChannel::CommandLine)
        } else if crate::events::actor(connection)? == Some(crate::events::Acting::Automation) {
            Some(OriginChannel::Automation)
        } else if markers.1 {
            Some(OriginChannel::Desktop)
        } else {
            None
        };
        let (chat_harness, checkout_label) = match chat {
            Some((harness, folder, managed)) => {
                let checkout = if managed {
                    Some("Scratch".into())
                } else {
                    short_folder(Path::new(&folder))
                };
                (Some(harness), checkout)
            }
            None => (None, None),
        };
        let device_label = crate::sync::known_desktop_name(connection)?
            .as_deref()
            .and_then(label);
        let step_agent =
            if crate::events::actor(connection)? == Some(crate::events::Acting::Automation) {
                None
            } else if let Some(chat) = crate::chats::writer_chat(connection)? {
                crate::workflow_runs::work(connection, &chat)?
                    .map(|work| (work.agent_id, work.agent_name))
            } else {
                None
            };
        Ok(Self {
            chat_harness,
            step_agent,
            checkout_label,
            channel,
            device_label,
        })
    }

    fn build(&self, created_at: String, agent: Option<&str>, source: Option<&str>) -> RecordOrigin {
        let actor = self
            .step_agent
            .as_ref()
            .map(|(_, name)| name.as_str())
            .or(history::clean_agent(agent))
            .or(self.chat_harness.as_deref())
            .or(match self.channel {
                Some(OriginChannel::Desktop) => Some(PERSON),
                Some(OriginChannel::Automation) => Some("Automation"),
                _ => None,
            })
            .and_then(label);
        RecordOrigin {
            id: Uuid::new_v4().to_string(),
            created_at,
            actor,
            agent_id: self.step_agent.as_ref().map(|(id, _)| id.clone()),
            device_label: self.device_label.clone(),
            checkout_label: self.checkout_label.clone(),
            channel: self.channel,
            source_label: source.and_then(label),
            work_action: None,
            outcome: None,
        }
    }
}

thread_local! {
    static ORIGIN_CONTEXT_CACHE: RefCell<HashMap<usize, Vec<Option<OriginContext>>>> =
        RefCell::new(HashMap::new());
}

fn conn_key(connection: &Connection) -> usize {
    std::ptr::from_ref(connection) as usize
}

/// Lazily caches connection-level creation facts across `RecordOrigin::capture`
/// calls within one batch transaction.
///
/// Callers must not mutate `acting_person`, `origin_command_line`, or
/// `events::set_actor` while this guard is active, because the cached context
/// is captured once on first use and reused until the guard is dropped.
pub(crate) struct OriginContextGuard {
    key: usize,
}

impl OriginContextGuard {
    pub(crate) fn enter(connection: &Connection) -> Self {
        let key = conn_key(connection);
        ORIGIN_CONTEXT_CACHE.with(|cell| {
            cell.borrow_mut().entry(key).or_default().push(None);
        });
        Self { key }
    }
}

impl Drop for OriginContextGuard {
    fn drop(&mut self) {
        ORIGIN_CONTEXT_CACHE.with(|cell| {
            if let Ok(mut map) = cell.try_borrow_mut()
                && let Some(frames) = map.get_mut(&self.key)
            {
                frames.pop();
                if frames.is_empty() {
                    map.remove(&self.key);
                }
            }
        });
    }
}

impl RecordOrigin {
    /// Who the Artifact screens name: the Agent, or nobody for the person using ticketd.
    pub(crate) fn agent(&self) -> Option<String> {
        self.actor
            .clone()
            .filter(|actor| self.channel != Some(OriginChannel::Desktop) || actor != PERSON)
    }

    pub(crate) fn capture(
        connection: &Connection,
        created_at: String,
        agent: Option<&str>,
        source: Option<&str>,
    ) -> Result<Self, Error> {
        let key = conn_key(connection);
        let cached = ORIGIN_CONTEXT_CACHE.with(|cell| {
            cell.borrow()
                .get(&key)
                .and_then(|frames| frames.last())
                .cloned()
        });
        match cached {
            Some(Some(ctx)) => Ok(ctx.build(created_at, agent, source)),
            Some(None) => {
                let ctx = OriginContext::load(connection)?;
                let origin = ctx.build(created_at, agent, source);
                ORIGIN_CONTEXT_CACHE.with(|cell| {
                    if let Some(slot) = cell
                        .borrow_mut()
                        .get_mut(&key)
                        .and_then(|frames| frames.last_mut())
                    {
                        *slot = Some(ctx);
                    }
                });
                Ok(origin)
            }
            None => Ok(OriginContext::load(connection)?.build(created_at, agent, source)),
        }
    }
}

pub(crate) fn save(
    connection: &Connection,
    kind: Kind,
    record_id: &str,
    ticket_id: Option<&str>,
    origin: &RecordOrigin,
    transition: Option<(&str, &str)>,
) -> Result<(), Error> {
    let channel = origin.channel.map(|channel| match channel {
        OriginChannel::CommandLine => "command_line",
        OriginChannel::Desktop => "desktop",
        OriginChannel::Automation => "automation",
    });
    connection
        .prepare_cached(
            "INSERT OR IGNORE INTO record_origins(
            id, kind, record_id, ticket_id, created_at, actor, device_label,
            checkout_label, channel, source_label, from_status, to_status, work_action, agent_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?
        .execute(params![
            origin.id,
            kind.key(),
            record_id,
            ticket_id,
            origin.created_at,
            origin.actor,
            origin.device_label,
            origin.checkout_label,
            channel,
            origin.source_label,
            transition.map(|(from, _)| from),
            transition.map(|(_, to)| to),
            origin.work_action.map(TicketWorkAction::key),
            origin.agent_id,
        ])?;
    Ok(())
}

// Use the same projection in row lists, without one query per item.
pub(crate) fn projection(kind: Kind, record_id: &str, ticket_id: &str) -> String {
    let order = match kind {
        Kind::AttachmentLink | Kind::DocumentLink => "DESC",
        _ => "ASC",
    };
    format!(
        "(SELECT json_object('id', o.id, 'created_at', o.created_at, 'actor', o.actor,
                    'device_label', o.device_label, 'checkout_label', o.checkout_label,
                    'channel', o.channel, 'source_label', o.source_label, 'work_action', o.work_action,
                    'outcome', json(o.workflow_outcome), 'agent_id', o.agent_id)
            FROM record_origins o WHERE o.kind = '{}' AND o.record_id = {record_id}
               AND o.ticket_id IS {ticket_id}
            ORDER BY o.created_at {order}, o.id {order} LIMIT 1)",
        kind.key()
    )
}

pub(crate) fn validate_sync_record(record: &SyncRecord) -> Result<(), Error> {
    let field = |name| sync_files::text(&record.fields, name);
    let kind = field("record_kind").and_then(Kind::parse).ok_or_else(|| {
        Error::SyncFile("field 'record_kind' must name an attributable record".into())
    })?;
    if let Some(value) = field("outcome") {
        let outcome: crate::WorkflowResultOrigin = serde_json::from_str(value)
            .map_err(|error| Error::SyncFile(format!("invalid outcome origin: {error}")))?;
        if !matches!(kind, Kind::Status | Kind::Activity)
            || Uuid::parse_str(&outcome.id).is_err()
            || outcome.name.trim().is_empty()
        {
            return Err(Error::SyncFile(
                "an outcome origin must identify a status or update result".into(),
            ));
        }
    }
    let scoped = !matches!(kind, Kind::Attachment | Kind::Document);
    if scoped != field("ticket_id").is_some() {
        return Err(Error::SyncFile(
            "field 'ticket_id' must be present for an origin tied to a ticket".into(),
        ));
    }
    let (from, to) = (field("from_status"), field("to_status"));
    if field("work_action").is_some() && !matches!(kind, Kind::Activity) {
        return Err(Error::SyncFile(
            "only an Activity origin can describe a work action".into(),
        ));
    }
    if let Some(day) = field("today_day")
        && (!matches!(kind, Kind::Status)
            || !matches!((from, to), (Some("Done"), _) | (_, Some("Done")))
            || !day
                .parse::<chrono::NaiveDate>()
                .is_ok_and(|date| date.to_string() == day))
    {
        return Err(Error::SyncFile(
            "invalid Today day on a status transition".into(),
        ));
    }
    if field("today_order").is_some() && field("today_day").is_none() {
        return Err(Error::SyncFile(
            "a Today transition order needs its effective day".into(),
        ));
    }
    if let Some(previous) = field("today_predecessor")
        && (field("today_day").is_none() || previous == record.id)
    {
        return Err(Error::SyncFile(
            "a Today transition predecessor needs an effective day and a different origin".into(),
        ));
    }
    if let Some(wall_day) = field("today_wall_day")
        && !wall_day.parse::<chrono::NaiveDate>().is_ok_and(|date| {
            date.to_string() == wall_day
                && field("today_day")
                    .and_then(|day| day.parse::<chrono::NaiveDate>().ok())
                    .is_some_and(|day| date < day)
        })
    {
        return Err(Error::SyncFile(
            "the Today wall-clock day must precede the effective day".into(),
        ));
    }
    if matches!(kind, Kind::Status) {
        // A move within a kind is between two statuses of one kind.
        let within = field("from_status_id") != field("to_status_id");
        if field("record_id") != Some(&record.id)
            || from.is_none()
            || to.is_none()
            || (from == to && !within)
        {
            return Err(Error::SyncFile(
                "a status origin must identify its own transition between different statuses"
                    .into(),
            ));
        }
    } else if from.is_some()
        || to.is_some()
        || field("from_status_id").is_some()
        || field("to_status_id").is_some()
    {
        return Err(Error::SyncFile(
            "only a status origin can carry a status transition".into(),
        ));
    }
    Ok(())
}

pub(crate) fn apply_sync_record(connection: &Connection, record: &SyncRecord) -> Result<(), Error> {
    if let Some(existing) = sync_files::find_record(connection, record.kind, &record.id)? {
        if existing == *record {
            return Ok(());
        }
        let mut previous = record.clone();
        for name in ["outcome", "agent"] {
            if !existing.fields.contains_key(name) {
                previous.fields.remove(name);
            }
        }
        if existing == previous {
            connection.execute(
                "UPDATE record_origins SET workflow_outcome = COALESCE(workflow_outcome, ?2),
                    agent_id = COALESCE(agent_id, ?3) WHERE id = ?1",
                params![
                    record.id,
                    sync_files::text(&record.fields, "outcome"),
                    sync_files::text(&record.fields, "agent")
                ],
            )?;
            return Ok(());
        }
        return Err(Error::SyncFile("a record origin cannot be edited".into()));
    }
    let field = |name| sync_files::text(&record.fields, name);
    let required = |name| {
        field(name).ok_or_else(|| Error::SyncFile(format!("a record origin is missing '{name}'")))
    };
    let kind = Kind::parse(required("record_kind")?)
        .ok_or_else(|| Error::SyncFile("unknown kind of record origin".into()))?;
    let origin = RecordOrigin {
        id: record.id.clone(),
        created_at: required("created_at")?.to_owned(),
        actor: field("actor").map(str::to_owned),
        agent_id: field("agent").map(str::to_owned),
        device_label: field("device_label").map(str::to_owned),
        checkout_label: field("checkout_label").map(str::to_owned),
        channel: field("channel").and_then(OriginChannel::parse),
        source_label: field("source_label").map(str::to_owned),
        work_action: field("work_action").and_then(TicketWorkAction::parse),
        outcome: field("outcome").map(serde_json::from_str).transpose()?,
    };
    save(
        connection,
        kind,
        required("record_id")?,
        field("ticket_id"),
        &origin,
        field("from_status").zip(field("to_status")),
    )?;
    connection
        .prepare_cached(
            "UPDATE record_origins SET from_status_id = ?2, to_status_id = ?3, today_day = ?4,
                today_order = ?5, today_wall_day = ?6, today_predecessor = ?7,
                workflow_outcome = ?8 WHERE id = ?1",
        )?
        .execute(params![
            record.id,
            field("from_status_id"),
            field("to_status_id"),
            field("today_day"),
            field("today_order"),
            field("today_wall_day"),
            field("today_predecessor"),
            origin
                .outcome
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
        ])?;
    if matches!(kind, Kind::Status)
        && let Some(ticket) = field("ticket_id")
    {
        crate::today::reconcile_today_ticket(connection, ticket)?;
    }
    Ok(())
}

pub(crate) fn projected(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<RecordOrigin>> {
    row.get::<_, Option<String>>(index)?
        .map(|value| {
            serde_json::from_str(&value).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    index,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })
        })
        .transpose()
}

impl Workspace {
    /// Mark writes from this CLI connection. A native Chat may supply more
    /// specific attribution for the same operation.
    pub fn act_from_command_line(&mut self) -> Result<(), Error> {
        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS origin_command_line (marker INTEGER)",
        )?;
        Ok(())
    }
}

pub(crate) fn record_workflow_result(
    connection: &Connection,
    ticket: &str,
    activity: Option<&crate::Activity>,
    result: &crate::WorkflowResultOrigin,
) -> Result<(), Error> {
    let mut result = result.clone();
    result.activity_id = activity.map(|activity| activity.id.clone());
    result.visit = connection
        .prepare_cached(
            "SELECT origin_id FROM ticket_history WHERE ticket_id = ?1 AND kind = 'status'
          ORDER BY number DESC LIMIT 1",
        )?
        .query_row([ticket], |row| row.get(0))?;
    connection.execute(
        "UPDATE record_origins SET workflow_outcome = ?2
          WHERE id = (
              SELECT origin_id FROM ticket_history
               WHERE ticket_id = ?1 AND kind = 'status' ORDER BY number DESC LIMIT 1)
             OR (kind = 'activity' AND ticket_id = ?1 AND record_id = ?3)",
        params![
            ticket,
            serde_json::to_value(&result)?.to_string(),
            activity.map(|activity| &activity.id)
        ],
    )?;
    Ok(())
}
