//! The facts known when a ticket record was made. The target can arrive
//! separately from its origin, and edits never replace creation facts.

use std::path::Path;

use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Workspace, change_token, format, history};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
const LABEL_LEN: usize = 80;

/// Short labels captured at creation. The id identifies this fact, including
/// an individual link action when an item is reused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordOrigin {
    pub id: String,
    pub created_at: String,
    pub actor: Option<String>,
    pub device_label: Option<String>,
    pub checkout_label: Option<String>,
    pub channel: Option<OriginChannel>,
    pub source_label: Option<String>,
}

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
            to_status TEXT
        );
        CREATE INDEX record_origins_by_target
            ON record_origins(kind, record_id, ticket_id, created_at DESC);",
    )?;
    format::add_column_if_missing(connection, "ticket_history", "origin_id", "TEXT")?;
    change_token::track(connection, "record_origins")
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

pub(crate) fn now(connection: &Connection) -> Result<String, Error> {
    Ok(connection.query_row(&format!("SELECT {NOW}"), [], |row| row.get(0))?)
}

impl RecordOrigin {
    pub(crate) fn capture(
        connection: &Connection,
        created_at: String,
        agent: Option<&str>,
        source: Option<&str>,
    ) -> Result<Self, Error> {
        let chat = crate::chats::origin_chat(connection)?;
        let markers: (bool, bool) = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'origin_command_line'),
                    EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'acting_person')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let channel = if markers.0 || chat.is_some() {
            Some(OriginChannel::CommandLine)
        } else if crate::events::actor(connection)? == Some(crate::events::Acting::Automation) {
            Some(OriginChannel::Automation)
        } else if markers.1 {
            Some(OriginChannel::Desktop)
        } else {
            None
        };
        let actor = history::clean_agent(agent)
            .or(chat.as_ref().map(|(harness, _, _)| harness.as_str()))
            .or(match channel {
                Some(OriginChannel::Desktop) => Some("Person"),
                Some(OriginChannel::Automation) => Some("Automation"),
                _ => None,
            })
            .and_then(label);
        let checkout_label = chat.and_then(|(_, folder, managed)| {
            if managed {
                Some("Scratch".into())
            } else {
                short_folder(Path::new(&folder))
            }
        });
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            created_at,
            actor,
            device_label: crate::sync::known_desktop_name(connection)?
                .as_deref()
                .and_then(label),
            checkout_label,
            channel,
            source_label: source.and_then(label),
        })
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
            checkout_label, channel, source_label, from_status, to_status
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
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
            transition.map(|(_, to)| to)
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
                    'channel', o.channel, 'source_label', o.source_label)
            FROM record_origins o WHERE o.kind = '{}' AND o.record_id = {record_id}
               AND o.ticket_id IS {ticket_id}
            ORDER BY o.created_at {order}, o.rowid {order} LIMIT 1)",
        kind.key()
    )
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
