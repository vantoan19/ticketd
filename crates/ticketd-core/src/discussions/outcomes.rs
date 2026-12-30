//! What a discussion's conclusion became. The link row is written in the same transaction
//! as its destination and keyed by the action ID, so it is also the receipt of the write:
//! it outlives request bookkeeping and travels with the discussion.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::{
    COLUMNS, Discussion, DiscussionEntry, DiscussionSourceKind, ENTRY_COLUMNS, LazySourceView,
    discussion_row, ensure_writable, entry_row, find, lazy_view, load_text_source,
};
use crate::format::{ChangeToken::Moves, Storage, Table, add_column_if_missing, named::Migration};
use crate::{Error, Ticket, TicketPatch, Workspace, read_scope};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[CREATE, CHANGES],
};

const CHANGES: Migration = Migration {
    id: "discussions.change_outcomes",
    requires: &["discussions.outcomes"],
    apply: |tx| {
        add_column_if_missing(tx, "discussion_outcomes", "revision", "TEXT")?;
        add_column_if_missing(
            tx,
            "discussion_outcomes",
            "partial",
            "INTEGER NOT NULL DEFAULT 0",
        )
    },
    tables: &[Table::exported(
        "discussion_outcomes",
        "id, discussion_id, kind, target_id, quote, editing_agent, created_at, revision, partial",
        Moves,
    )],
};

const CREATE: Migration = Migration {
    id: "discussions.outcomes",
    requires: &["discussions.create"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS discussion_outcomes (
                   id TEXT NOT NULL PRIMARY KEY,
                   discussion_id TEXT NOT NULL REFERENCES discussions(id),
                   kind TEXT NOT NULL,
                   target_id TEXT NOT NULL,
                   quote TEXT,
                   editing_agent TEXT,
                   created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
                 CREATE INDEX IF NOT EXISTS discussion_outcomes_by_discussion
                   ON discussion_outcomes(discussion_id, created_at, id);
                 CREATE INDEX IF NOT EXISTS discussion_outcomes_by_target
                   ON discussion_outcomes(target_id);",
        )?;
        Ok(())
    },
    tables: &[Table::exported(
        "discussion_outcomes",
        "id, discussion_id, kind, target_id, quote, editing_agent, created_at",
        Moves,
    )],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The kinds of record a conclusion can become.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscussionOutcomeKind {
    Ticket,
    /// An edit of a Document that was read back and confirmed.
    Document,
    /// An implementation seen in a folder and confirmed.
    Implementation,
    /// The requested revision of an Artifact. Its `revision` is the version saved, and is
    /// absent where the Files already held the change.
    Artifact,
}

impl DiscussionOutcomeKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::Document => "document",
            Self::Implementation => "implementation",
            Self::Artifact => "artifact",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "ticket" => Some(Self::Ticket),
            "document" => Some(Self::Document),
            "implementation" => Some(Self::Implementation),
            "artifact" => Some(Self::Artifact),
            _ => None,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The destination as it reads now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeTarget {
    /// What a person calls it, such as a ticket reference.
    pub reference: String,
    pub title: String,
    pub trashed: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionOutcome {
    /// The action ID of the request that made it.
    pub id: String,
    pub discussion_id: String,
    pub kind: DiscussionOutcomeKind,
    pub target_id: String,
    /// The passage the discussion was on when the conclusion was drawn.
    pub quote: Option<String>,
    /// The agent that made it; none means the person.
    pub editing_agent: Option<String>,
    pub created_at: String,
    /// For a change, identifies what was read from the target when the person confirmed it.
    pub revision: Option<String>,
    /// The person recorded that only part of what was asked is there.
    pub partial: bool,
    /// None when the destination is not in this Workspace.
    pub target: Option<OutcomeTarget>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A discussion a ticket came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketDiscussionOrigin {
    pub outcome: DiscussionOutcome,
    pub discussion: Discussion,
    /// The heading of the record the discussion is on.
    pub source_title: String,
    /// Set when the discussion is on a Ticket, which opens by reference.
    pub source_ticket_reference: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The ticket asked for from a conclusion.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeTicket {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// The agent creating it; none means the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Make the local person follow the new ticket.
    #[serde(default)]
    pub follow: bool,
}

/// `documents` is aliased `d` for [`crate::documents::HEADING`].
fn select() -> String {
    format!(
        "SELECT o.id, o.discussion_id, o.kind, o.target_id, o.quote, o.editing_agent,
         o.created_at, t.reference, t.title, t.trashed, o.revision, o.partial,
         CASE WHEN d.id IS NOT NULL THEN {} END, d.trashed, a.title, v.number
         FROM discussion_outcomes o
         LEFT JOIN tickets t ON o.kind = 'ticket' AND t.id = o.target_id
         LEFT JOIN documents d ON o.kind = 'document' AND d.id = o.target_id
         LEFT JOIN artifacts a ON o.kind = 'artifact' AND a.id = o.target_id
         LEFT JOIN artifact_versions v ON v.artifact_id = a.id AND v.id = o.revision",
        crate::documents::HEADING
    )
}

fn outcome_row(row: &Row<'_>) -> rusqlite::Result<DiscussionOutcome> {
    let kind: String = row.get(2)?;
    let kind = DiscussionOutcomeKind::parse(&kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            format!("unknown outcome kind '{kind}'").into(),
        )
    })?;
    let target_id: String = row.get(3)?;
    let target = match kind {
        DiscussionOutcomeKind::Ticket => match row.get::<_, Option<String>>(7)? {
            None => None,
            Some(reference) => Some(OutcomeTarget {
                reference,
                title: row.get(8)?,
                trashed: row.get(9)?,
            }),
        },
        DiscussionOutcomeKind::Document => match row.get::<_, Option<String>>(12)? {
            None => None,
            Some(title) => Some(OutcomeTarget {
                reference: "Document".into(),
                title,
                trashed: row.get(13)?,
            }),
        },
        DiscussionOutcomeKind::Artifact => match row.get::<_, Option<String>>(14)? {
            None => None,
            Some(title) => Some(OutcomeTarget {
                reference: row
                    .get::<_, Option<u32>>(15)?
                    .map(|number| format!("v{number}"))
                    .unwrap_or_default(),
                title,
                trashed: false,
            }),
        },
        // A folder is named by its path; whether it exists is this device's business.
        DiscussionOutcomeKind::Implementation => Some(OutcomeTarget {
            reference: std::path::Path::new(&target_id).file_name().map_or_else(
                || target_id.clone(),
                |name| name.to_string_lossy().into_owned(),
            ),
            title: target_id.clone(),
            trashed: false,
        }),
    };
    Ok(DiscussionOutcome {
        id: row.get(0)?,
        discussion_id: row.get(1)?,
        kind,
        target_id,
        quote: row.get(4)?,
        editing_agent: row.get(5)?,
        created_at: row.get(6)?,
        revision: row.get(10)?,
        partial: row.get(11)?,
        target,
    })
}

fn outcomes_where(
    conn: &Connection,
    condition: &str,
    value: &str,
) -> Result<Vec<DiscussionOutcome>, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "{} WHERE {condition} ORDER BY o.created_at, o.id",
        select()
    ))?;
    Ok(statement
        .query_map([value], outcome_row)?
        .collect::<Result<_, _>>()?)
}

pub(super) fn of_discussion(
    conn: &Connection,
    discussion_id: &str,
) -> Result<Vec<DiscussionOutcome>, Error> {
    outcomes_where(conn, "o.discussion_id = ?1", discussion_id)
}

pub(super) fn of_discussions(
    conn: &Connection,
    ids_json: &str,
) -> Result<HashMap<String, Vec<DiscussionOutcome>>, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "{} WHERE o.discussion_id IN (SELECT value FROM json_each(?1)) ORDER BY o.discussion_id, o.created_at, o.id",
        select()
    ))?;
    let mut grouped: HashMap<String, Vec<DiscussionOutcome>> = HashMap::new();
    let mut rows = statement.query([ids_json])?;
    while let Some(row) = rows.next()? {
        let outcome = outcome_row(row)?;
        grouped
            .entry(outcome.discussion_id.clone())
            .or_default()
            .push(outcome);
    }
    Ok(grouped)
}

fn by_action(conn: &Connection, action_id: &str) -> Result<Option<DiscussionOutcome>, Error> {
    Ok(conn
        .query_row(
            &format!("{} WHERE o.id = ?1", select()),
            [action_id],
            outcome_row,
        )
        .optional()?)
}

/// The destination an earlier run of this action made, if any. The same ID asked for
/// another discussion or kind is refused.
pub(crate) fn already_made(
    conn: &Connection,
    action_id: &str,
    discussion_id: &str,
    kind: DiscussionOutcomeKind,
) -> Result<Option<String>, Error> {
    if action_id.trim().is_empty() {
        return Err(Error::EmptyRequestId);
    }
    match by_action(conn, action_id)? {
        Some(made) if made.discussion_id != discussion_id || made.kind != kind => {
            Err(Error::RequestConflict(action_id.to_owned()))
        }
        made => Ok(made.map(|made| made.target_id)),
    }
}

/// Link a destination to the discussion it came from. Call it in the same write scope as
/// the change to the destination, after [`already_made`] found nothing.
pub(crate) fn record(
    conn: &Connection,
    action_id: &str,
    discussion: &Discussion,
    kind: DiscussionOutcomeKind,
    target_id: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO discussion_outcomes (id, discussion_id, kind, target_id, quote, editing_agent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            action_id,
            discussion.id,
            kind.as_str(),
            target_id,
            discussion.anchor.as_ref().map(|anchor| &anchor.quote),
            agent,
        ],
    )?;
    Ok(())
}

impl Workspace {
    /// Link a change the caller has just read from its target. `action_id` names the
    /// outcome, so recording it again returns the first link.
    pub(crate) fn link_change_outcome(
        &mut self,
        action_id: &str,
        discussion_id: &str,
        kind: DiscussionOutcomeKind,
        target_id: &str,
        revision: &str,
        partial: bool,
    ) -> Result<DiscussionOutcome, Error> {
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            if already_made(conn, action_id, discussion_id, kind)?.is_none() {
                let discussion = find(conn, discussion_id)?;
                ensure_writable(conn, &discussion.source)?;
                record(conn, action_id, &discussion, kind, target_id, None)?;
                conn.execute(
                    "UPDATE discussion_outcomes SET revision = ?2, partial = ?3 WHERE id = ?1",
                    params![action_id, revision, partial],
                )?;
            }
            by_action(conn, action_id)?
                .ok_or_else(|| Error::DiscussionNotFound(discussion_id.to_owned()))
        })
    }

    /// Create a ticket from a discussion's conclusion and link the two in one write.
    /// Repeating `action_id` returns the ticket it already made and changes nothing.
    pub fn create_ticket_from_discussion(
        &mut self,
        action_id: &str,
        discussion_id: &str,
        ticket: &OutcomeTicket,
    ) -> Result<Ticket, Error> {
        let kind = DiscussionOutcomeKind::Ticket;
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            if let Some(made) = already_made(conn, action_id, discussion_id, kind)? {
                let reference: String = conn.query_row(
                    "SELECT reference FROM tickets WHERE id = ?1",
                    [&made],
                    |row| row.get(0),
                )?;
                return workspace.show_ticket(&reference);
            }
            let discussion = find(conn, discussion_id)?;
            ensure_writable(conn, &discussion.source)?;
            let mut created =
                workspace.create_ticket_in_project(&ticket.title, ticket.project_id.as_deref())?;
            if ticket.follow {
                crate::inbox::follow(&workspace.connection, &created.id)?;
            }
            if !ticket.body.is_empty() {
                created = workspace.change_ticket(
                    &created.reference,
                    TicketPatch {
                        body: Some(ticket.body.clone()),
                        editing_agent: ticket.agent.clone(),
                        ..Default::default()
                    },
                )?;
            }
            record(
                &workspace.connection,
                action_id,
                &discussion,
                kind,
                &created.id,
                ticket.agent.as_deref(),
            )?;
            Ok(created)
        })
    }

    /// What an action made, if it was saved. Ask this before offering to try again after a
    /// reply was lost.
    pub fn discussion_outcome(&self, action_id: &str) -> Result<Option<DiscussionOutcome>, Error> {
        read_scope::run(&self.connection, |conn| by_action(conn, action_id))
    }

    /// The discussions a ticket was created from, oldest first.
    pub fn ticket_discussion_origins(
        &self,
        reference: &str,
    ) -> Result<Vec<TicketDiscussionOrigin>, Error> {
        read_scope::run(&self.connection, |conn| {
            let ticket_id = crate::relationships::id(conn, reference)?;
            let outcomes =
                outcomes_where(conn, "o.kind = 'ticket' AND o.target_id = ?1", &ticket_id)?;
            if outcomes.is_empty() {
                return Ok(Vec::new());
            }

            let mut unique_ids: Vec<&str> = Vec::with_capacity(outcomes.len());
            let mut id_counts: HashMap<&str, usize> = HashMap::with_capacity(outcomes.len());
            for outcome in &outcomes {
                let count = id_counts.entry(outcome.discussion_id.as_str()).or_insert(0);
                if *count == 0 {
                    unique_ids.push(outcome.discussion_id.as_str());
                }
                *count += 1;
            }
            let ids_json = serde_json::to_string(&unique_ids)?;

            // 1. Batch-load candidate discussions.
            let mut raw_discussions: HashMap<String, Discussion> = {
                let mut stmt = conn.prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM discussions d
                     WHERE d.id IN (SELECT value FROM json_each(?1))"
                ))?;
                let mut map = HashMap::with_capacity(unique_ids.len());
                let mut rows = stmt.query([&ids_json])?;
                while let Some(row) = rows.next()? {
                    let discussion = discussion_row(row)?;
                    map.insert(discussion.id.clone(), discussion);
                }
                map
            };

            // 2. Batch-load first discussion_entries via window function.
            let mut first_entries: HashMap<String, DiscussionEntry> = {
                let mut stmt = conn.prepare_cached(&format!(
                    "SELECT {ENTRY_COLUMNS}
                       FROM (
                           SELECT {ENTRY_COLUMNS},
                                  ROW_NUMBER() OVER (
                                      PARTITION BY discussion_id ORDER BY created_at, id
                                  ) AS rn
                             FROM discussion_entries
                            WHERE discussion_id IN (SELECT value FROM json_each(?1))
                       )
                      WHERE rn = 1"
                ))?;
                let mut map = HashMap::with_capacity(unique_ids.len());
                let mut rows = stmt.query([&ids_json])?;
                while let Some(row) = rows.next()? {
                    let entry = entry_row(row)?;
                    map.insert(entry.discussion_id.clone(), entry);
                }
                map
            };

            // 3. Batch-load outcomes for all candidate discussions.
            let mut all_outcomes = of_discussions(conn, &ids_json)?;

            let needs_anchors = raw_discussions.values().any(|discussion| {
                matches!(
                    discussion.source.kind,
                    DiscussionSourceKind::Attachment | DiscussionSourceKind::Artifact
                )
            });
            let mut file_anchors: HashMap<String, (String, String)> = if needs_anchors {
                let mut stmt = conn.prepare_cached(
                    "SELECT discussion_id, pinned, original
                       FROM discussion_file_anchors
                      WHERE discussion_id IN (SELECT value FROM json_each(?1))",
                )?;
                let mut map = HashMap::new();
                let mut rows = stmt.query([&ids_json])?;
                while let Some(row) = rows.next()? {
                    map.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
                }
                map
            } else {
                HashMap::new()
            };

            let mut source_views: HashMap<(&'static str, String), Option<LazySourceView>> =
                HashMap::new();
            let mut completed: HashMap<String, Option<Discussion>> =
                HashMap::with_capacity(unique_ids.len());
            let mut doc_ids: HashSet<String> = HashSet::new();
            let mut ticket_ids: HashSet<String> = HashSet::new();
            let mut plan_ids: HashSet<String> = HashSet::new();
            let mut artifact_ids: HashSet<String> = HashSet::new();

            for &disc_id in &unique_ids {
                let Some(mut discussion) = raw_discussions.remove(disc_id) else {
                    return Err(Error::DiscussionNotFound(disc_id.to_owned()));
                };
                let source_key = (
                    discussion.source.kind.as_str(),
                    discussion.source.id.clone(),
                );
                if !source_views.contains_key(&source_key) {
                    // Sync can bring the ticket before the record it was discussed on;
                    // the link shows once that record is here.
                    let loaded = match lazy_view(conn, &discussion.source) {
                        Err(
                            Error::DocumentNotFound(_)
                            | Error::NotFound(_)
                            | Error::PlanNotFound(_),
                        ) => None,
                        other => Some(other?),
                    };
                    source_views.insert(source_key.clone(), loaded);
                }
                let Some(view) = source_views.get_mut(&source_key).and_then(Option::as_mut) else {
                    completed.insert(disc_id.to_owned(), None);
                    continue;
                };
                match view {
                    LazySourceView::Text(cached) => {
                        if let Some(anchor) = &discussion.anchor {
                            let text = match cached {
                                Some(text) => text,
                                None => cached.insert(load_text_source(conn, &discussion.source)?),
                            };
                            discussion.anchor_state = text.locate(anchor);
                        }
                    }
                    LazySourceView::File(file) => {
                        let stored = file_anchors.remove(&discussion.id);
                        file.complete_with_anchor(conn, &mut discussion, stored)?;
                    }
                    LazySourceView::Artifact(artifact) => {
                        let stored = file_anchors.remove(&discussion.id);
                        artifact.complete_with_anchor(conn, &mut discussion, stored)?;
                    }
                    LazySourceView::Plan => {}
                }
                discussion.first_entry = first_entries.remove(&discussion.id);
                discussion.outcomes = all_outcomes.remove(&discussion.id).unwrap_or_default();

                match discussion.source.kind {
                    DiscussionSourceKind::Document => {
                        doc_ids.insert(discussion.source.id.clone());
                    }
                    DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                        if let Some(tid) = discussion.source.ticket_id() {
                            ticket_ids.insert(tid.to_owned());
                        }
                    }
                    DiscussionSourceKind::Plan => {
                        plan_ids.insert(discussion.source.id.clone());
                    }
                    DiscussionSourceKind::Artifact => {
                        artifact_ids.insert(discussion.source.id.clone());
                    }
                    DiscussionSourceKind::Attachment => {}
                }
                completed.insert(disc_id.to_owned(), Some(discussion));
            }

            let doc_titles: HashMap<String, String> = if doc_ids.is_empty() {
                HashMap::new()
            } else {
                let json = serde_json::to_string(&doc_ids.iter().collect::<Vec<_>>())?;
                let mut stmt = conn.prepare_cached(&format!(
                    "SELECT d.id, {} FROM documents d WHERE d.id IN (SELECT value FROM json_each(?1))",
                    crate::documents::HEADING
                ))?;
                stmt.query_map([&json], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<Result<_, _>>()?
            };

            let ticket_meta: HashMap<String, (String, String)> = if ticket_ids.is_empty() {
                HashMap::new()
            } else {
                let json = serde_json::to_string(&ticket_ids.iter().collect::<Vec<_>>())?;
                let mut stmt = conn.prepare_cached(
                    "SELECT id, reference, reference || ' ' || title
                       FROM tickets
                      WHERE id IN (SELECT value FROM json_each(?1))",
                )?;
                stmt.query_map([&json], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
                    .collect::<Result<_, _>>()?
            };

            let plan_titles: HashMap<String, String> = if plan_ids.is_empty() {
                HashMap::new()
            } else {
                let json = serde_json::to_string(&plan_ids.iter().collect::<Vec<_>>())?;
                let mut stmt = conn.prepare_cached(
                    "SELECT id, name FROM plans WHERE id IN (SELECT value FROM json_each(?1))",
                )?;
                stmt.query_map([&json], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<Result<_, _>>()?
            };

            let artifact_titles: HashMap<String, String> = if artifact_ids.is_empty() {
                HashMap::new()
            } else {
                let json = serde_json::to_string(&artifact_ids.iter().collect::<Vec<_>>())?;
                let mut stmt = conn.prepare_cached(
                    "SELECT id, title FROM artifacts WHERE id IN (SELECT value FROM json_each(?1))",
                )?;
                stmt.query_map([&json], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<Result<_, _>>()?
            };

            let mut remaining: HashMap<String, usize> = id_counts
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
            let mut origins = Vec::with_capacity(outcomes.len());
            for outcome in outcomes {
                let left = remaining
                    .get_mut(&outcome.discussion_id)
                    .map(|count| {
                        *count = count.saturating_sub(1);
                        *count
                    })
                    .unwrap_or(0);
                let discussion = if left == 0 {
                    completed.remove(&outcome.discussion_id).flatten()
                } else {
                    completed
                        .get(&outcome.discussion_id)
                        .and_then(Option::as_ref)
                        .cloned()
                };
                let Some(discussion) = discussion else {
                    continue;
                };
                let (source_title, source_ticket_reference) = match discussion.source.kind {
                    DiscussionSourceKind::Document => {
                        let title = doc_titles
                            .get(&discussion.source.id)
                            .cloned()
                            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                        (title, None)
                    }
                    DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                        let (reference, title) = discussion
                            .source
                            .ticket_id()
                            .and_then(|tid| ticket_meta.get(tid))
                            .cloned()
                            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                        (title, Some(reference))
                    }
                    // The name that was reviewed, which outlives the File.
                    DiscussionSourceKind::Attachment => (
                        discussion
                            .file
                            .as_ref()
                            .map(|file| file.pinned.filename.clone())
                            .unwrap_or_default(),
                        None,
                    ),
                    DiscussionSourceKind::Plan => {
                        let title = plan_titles
                            .get(&discussion.source.id)
                            .cloned()
                            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                        (title, None)
                    }
                    // The reviewed File's name while the Artifact is not here.
                    DiscussionSourceKind::Artifact => {
                        let title = artifact_titles
                            .get(&discussion.source.id)
                            .cloned()
                            .or_else(|| discussion.file.as_ref().map(|f| f.pinned.filename.clone()))
                            .unwrap_or_default();
                        (title, None)
                    }
                };
                origins.push(TicketDiscussionOrigin {
                    source_ticket_reference,
                    outcome,
                    discussion,
                    source_title,
                });
            }
            Ok(origins)
        })
    }
}
