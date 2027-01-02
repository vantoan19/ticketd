//! The retrieved conversation of an external ticket: its source comments and
//! timeline events.
//!
//! These are a mirror of what the source said, kept apart from locally
//! authored notes and from ticketd's own history. They carry the source's
//! authors, never an editing-agent attribution, and nothing here can be written
//! by a client: only refresh replaces them, and a failed refresh keeps what was
//! retrieved earlier.

use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "source_conversation",
    "ticket_id, kind, entry_id, position, actor, event, state_category, subject, body, url, created_at, edited_at",
    Moves,
).legacy_export_order(50)]);

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Conversation, ExternalEventKind, StateCategory};
use crate::{Error, Workspace};

/// One entry of the source conversation, in source chronological order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConversationEntry {
    Comment {
        id: String,
        /// The source's author handle.
        author: String,
        body: String,
        /// Where to view or reply to the comment at the source.
        url: String,
        created_at: String,
        /// Set when the comment was edited after it was written.
        edited_at: Option<String>,
    },
    Event {
        id: String,
        /// The neutral source timeline event name.
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state_category: Option<StateCategory>,
        actor: Option<String>,
        /// The assignee, destination workflow state, or related issue when known.
        subject: Option<String>,
        created_at: String,
    },
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE source_conversation (\
            ticket_id TEXT NOT NULL REFERENCES tickets(id), \
            kind TEXT NOT NULL CHECK (kind IN ('comment', 'event')), \
            entry_id TEXT NOT NULL, \
            position INTEGER NOT NULL, \
            actor TEXT, \
            event TEXT, \
            subject TEXT, \
            body TEXT, \
            url TEXT, \
            created_at TEXT NOT NULL, \
            edited_at TEXT, \
            PRIMARY KEY (ticket_id, kind, entry_id)); \
         ALTER TABLE source_sync ADD COLUMN conversation_updated_at TEXT;",
    )?;
    Ok(())
}

pub(super) fn migrate_state_categories(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE source_conversation ADD COLUMN state_category TEXT
             CHECK (state_category IN ('open', 'completed', 'not_planned', 'duplicate', 'unknown'));
         UPDATE source_conversation SET state_category = CASE event
             WHEN 'closed_completed' THEN 'completed'
             WHEN 'closed_not_planned' THEN 'not_planned'
             WHEN 'closed_duplicate' THEN 'duplicate'
             WHEN 'closed' THEN 'unknown'
             WHEN 'reopened' THEN 'open'
         END, event = CASE WHEN event IN ('closed_completed', 'closed_not_planned', 'closed_duplicate')
                          THEN 'closed' ELSE event END
         WHERE kind = 'event' AND event IN (
             'closed_completed', 'closed_not_planned', 'closed_duplicate', 'closed', 'reopened'
         );",
    )?;
    Ok(())
}

fn event_parts(kind: ExternalEventKind) -> Option<(&'static str, Option<StateCategory>)> {
    Some(match kind {
        ExternalEventKind::Closed(category) => ("closed", Some(category)),
        ExternalEventKind::Reopened => ("reopened", Some(StateCategory::Open)),
        ExternalEventKind::StateChanged(category) => ("state_changed", Some(category)),
        ExternalEventKind::MarkedDuplicate => ("marked_duplicate", None),
        ExternalEventKind::UnmarkedDuplicate => ("unmarked_duplicate", None),
        ExternalEventKind::DuplicateAdded => ("duplicate_added", None),
        ExternalEventKind::DuplicateRemoved => ("duplicate_removed", None),
        ExternalEventKind::Assigned => ("assigned", None),
        ExternalEventKind::Unassigned => ("unassigned", None),
        ExternalEventKind::Unsupported => return None,
    })
}

fn entries_of(conversation: &Conversation) -> Vec<ConversationEntry> {
    let mut entries: Vec<ConversationEntry> = conversation
        .comments
        .iter()
        .map(|comment| ConversationEntry::Comment {
            id: comment.id.clone(),
            author: comment.author.clone(),
            body: comment.body.clone(),
            url: comment.url.clone(),
            created_at: comment.created_at.clone(),
            edited_at: (!comment.updated_at.is_empty() && comment.updated_at != comment.created_at)
                .then(|| comment.updated_at.clone()),
        })
        .chain(conversation.events.iter().filter_map(|event| {
            let (kind, state_category) = event_parts(event.kind)?;
            Some(ConversationEntry::Event {
                id: event.id.clone(),
                event: kind.to_owned(),
                state_category,
                actor: event.actor.clone(),
                subject: event.subject.clone(),
                created_at: event.created_at.clone(),
            })
        }))
        .collect();
    // Stable: a comment stays ahead of an event written in the same second.
    entries.sort_by_cached_key(|entry| chronological_key(created_at(entry)));
    entries
}

pub(super) fn chronological_key(at: &str) -> (bool, Option<chrono::DateTime<chrono::FixedOffset>>) {
    // Keep entries with unknown times visible after all dated entries.
    let time = chrono::DateTime::parse_from_rfc3339(at).ok();
    (time.is_none(), time)
}

fn created_at(entry: &ConversationEntry) -> &str {
    match entry {
        ConversationEntry::Comment { created_at, .. }
        | ConversationEntry::Event { created_at, .. } => created_at,
    }
}

fn key(entry: &ConversationEntry) -> (&'static str, &str) {
    match entry {
        ConversationEntry::Comment { id, .. } => ("comment", id),
        ConversationEntry::Event { id, .. } => ("event", id),
    }
}

pub(crate) fn load(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Vec<ConversationEntry>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT kind, entry_id, actor, event, subject, body, url, created_at, edited_at, state_category \
         FROM source_conversation WHERE ticket_id = ?1 ORDER BY position, rowid",
    )?;
    let rows = statement
        .query_map([ticket_id], |row| {
            let kind: String = row.get(0)?;
            Ok(if kind == "comment" {
                ConversationEntry::Comment {
                    id: row.get(1)?,
                    author: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    body: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    url: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    created_at: row.get(7)?,
                    edited_at: row.get(8)?,
                }
            } else {
                ConversationEntry::Event {
                    id: row.get(1)?,
                    event: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    state_category: row
                        .get::<_, Option<String>>(9)?
                        .as_deref()
                        .map(StateCategory::parse),
                    actor: row.get(2)?,
                    subject: row.get(4)?,
                    created_at: row.get(7)?,
                }
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// When the newest closure, or reopening, of a conversation just read happened.
pub(super) fn latest_event_time(conversation: &Conversation, reopened: bool) -> Option<String> {
    conversation
        .events
        .iter()
        .filter(|event| match event.kind {
            ExternalEventKind::Closed(_) => !reopened,
            ExternalEventKind::Reopened => reopened,
            _ => false,
        })
        .filter_map(|event| {
            let at = chrono::DateTime::parse_from_rfc3339(&event.created_at).ok()?;
            Some((at, &event.created_at))
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, at)| at.clone())
}

/// A closure time is evidence from the latest lifecycle event, never a sync time.
/// A retained conversation may be stale after an issue changes or a read fails.
pub(super) fn latest_lifecycle(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Option<(String, String, String)>, Error> {
    let mut statement = connection.prepare(
            "SELECT c.entry_id, c.event, c.created_at FROM source_sync s \
             JOIN source_conversation c ON c.ticket_id = s.ticket_id \
             WHERE s.ticket_id = ?1 AND s.state_category <> 'open' \
               AND s.external_updated_at <> '' AND s.conversation_updated_at = s.external_updated_at \
               AND c.kind = 'event' AND c.event IN ('closed', 'reopened') \
             ORDER BY c.position, c.rowid",
        )?;
    let rows = statement.query_map([ticket_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut latest = None;
    for row in rows {
        let (id, kind, at) = row?;
        // An invalid lifecycle timestamp means we cannot establish which event
        // is latest. Compare instants, since offsets need not sort as strings.
        let Ok(time) = chrono::DateTime::parse_from_rfc3339(&at) else {
            return Ok(None);
        };
        if latest
            .as_ref()
            .is_none_or(|(previous, _, _, _)| time >= *previous)
        {
            latest = Some((time, id, kind, at));
        }
    }
    Ok(latest.map(|(_, id, kind, at)| (id, kind, at)))
}

pub(crate) fn closed_at(connection: &Connection, ticket_id: &str) -> Result<Option<String>, Error> {
    Ok(latest_lifecycle(connection, ticket_id)?
        .and_then(|(_, kind, at)| (kind != "reopened").then_some(at)))
}

/// Present legacy conversations using only current, fresh source evidence. The
/// stored timeline stays untouched, and no earlier closure borrows today's state.
pub(crate) fn present(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Vec<ConversationEntry>, Error> {
    let mut entries = load(connection, ticket_id)?;
    let current: Option<(String, Option<String>)> = connection
        .query_row(
            "SELECT s.state_category, CASE WHEN d.last_known = 0 THEN d.locator ELSE NULL END \
             FROM source_sync s LEFT JOIN external_duplicate_targets d ON d.ticket_id = s.ticket_id \
             WHERE s.ticket_id = ?1 AND s.state_category <> 'open' \
               AND s.external_updated_at <> '' AND s.conversation_updated_at = s.external_updated_at",
            [ticket_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let latest = latest_lifecycle(connection, ticket_id)?;
    if let (Some((category, target)), Some((latest_id, kind, _))) = (current, latest)
        && kind == "closed"
        && let Some(ConversationEntry::Event {
            state_category,
            subject,
            ..
        }) = entries
            .iter_mut()
            .find(|entry| matches!(entry, ConversationEntry::Event { id, .. } if id == &latest_id))
    {
        if *state_category == Some(StateCategory::Unknown) {
            *state_category = Some(StateCategory::parse(&category));
        }
        if *state_category == Some(StateCategory::Duplicate) && subject.is_none() {
            *subject = target.filter(|value| !value.is_empty());
        }
    }
    Ok(entries)
}

fn upsert_entry(
    connection: &Connection,
    ticket_id: &str,
    position: usize,
    entry: &ConversationEntry,
) -> Result<(), Error> {
    let (kind, id) = key(entry);
    let position = i64::try_from(position).unwrap_or(i64::MAX);
    match entry {
        ConversationEntry::Comment {
            author,
            body,
            url,
            created_at,
            edited_at,
            ..
        } => {
            connection
                .prepare_cached(
                    "INSERT INTO source_conversation (ticket_id, kind, entry_id, position, actor, body, url, created_at, edited_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                     ON CONFLICT(ticket_id, kind, entry_id) DO UPDATE SET position = excluded.position, actor = excluded.actor, \
                     body = excluded.body, url = excluded.url, created_at = excluded.created_at, edited_at = excluded.edited_at",
                )?
                .execute(params![
                    ticket_id, kind, id, position, author, body, url, created_at, edited_at
                ])?;
        }
        ConversationEntry::Event {
            event,
            state_category,
            actor,
            subject,
            created_at,
            ..
        } => {
            connection
                .prepare_cached(
                    "INSERT INTO source_conversation (ticket_id, kind, entry_id, position, actor, event, subject, created_at, state_category) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                     ON CONFLICT(ticket_id, kind, entry_id) DO UPDATE SET position = excluded.position, actor = excluded.actor, \
                     event = excluded.event, subject = excluded.subject, created_at = excluded.created_at, state_category = excluded.state_category",
                )?
                .execute(params![
                    ticket_id,
                    kind,
                    id,
                    position,
                    actor,
                    event,
                    subject,
                    created_at,
                    state_category.map(StateCategory::as_str)
                ])?;
        }
    }
    Ok(())
}

/// Makes the stored conversation entries of `ticket_id` equal `conversation`.
/// Entries the source no longer lists are removed; entries already stored are
/// left as they are. When `known_empty` is true (a newly inserted ticket),
/// skips reading existing rows. The caller records `conversation_updated_at`
/// on `source_sync` in the same transaction. Returns whether anything changed.
pub(crate) fn store_entries(
    connection: &Connection,
    ticket_id: &str,
    conversation: &Conversation,
    known_empty: bool,
) -> Result<bool, Error> {
    let incoming = entries_of(conversation);
    if known_empty {
        if incoming.is_empty() {
            return Ok(false);
        }
        for (position, entry) in incoming.iter().enumerate() {
            upsert_entry(connection, ticket_id, position, entry)?;
        }
        return Ok(true);
    }
    let existing = load(connection, ticket_id)?;
    let before: HashMap<_, (usize, &ConversationEntry)> = existing
        .iter()
        .enumerate()
        .map(|(position, entry)| (key(entry), (position, entry)))
        .collect();
    let mut changed = existing.len() != incoming.len();
    for (position, entry) in incoming.iter().enumerate() {
        if before.get(&key(entry)) == Some(&(position, entry)) {
            continue;
        }
        changed = true;
        upsert_entry(connection, ticket_id, position, entry)?;
    }
    let kept: std::collections::HashSet<_> = incoming.iter().map(key).collect();
    for entry in &existing {
        if !kept.contains(&key(entry)) {
            let (kind, id) = key(entry);
            connection
                .prepare_cached(
                    "DELETE FROM source_conversation WHERE ticket_id = ?1 AND kind = ?2 AND entry_id = ?3",
                )?
                .execute(params![ticket_id, kind, id])?;
        }
    }
    Ok(changed)
}

/// Whether the conversation of an issue observed at `issue_updated_at` must be
/// read: true for an externally owned ticket whose stored conversation was not
/// read at that update time. Never true for a ticket that is no longer
/// externally owned.
pub(crate) fn needs_reading_for(
    authority: Option<&str>,
    conversation_updated_at: Option<&str>,
    issue_updated_at: &str,
) -> bool {
    authority == Some("external")
        && (issue_updated_at.is_empty() || conversation_updated_at != Some(issue_updated_at))
}

impl Workspace {
    /// The source comments and events retrieved for a ticket, oldest first.
    /// Empty for a ticket that never had a source or whose source offers none.
    /// Retained when the source is unavailable or ownership was taken.
    pub fn source_conversation(&self, reference: &str) -> Result<Vec<ConversationEntry>, Error> {
        let id = crate::relationships::id(&self.connection, reference)?;
        present(&self.connection, &id)
    }
}
