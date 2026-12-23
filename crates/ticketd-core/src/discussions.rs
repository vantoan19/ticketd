//! Discussions: comment threads owned by a source record (a Document, a Ticket or one of its
//! updates), attached to the whole record or to a passage in it. Reading or writing a discussion never creates a Chat or a Turn.
//!
//! The source is a `(kind, id)` pair so other records can own discussions without changing
//! this storage. A passage keeps the words the person selected; where it is now is worked
//! out on every read, so an edit can never move a discussion to different content.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{ChatLink, ChatLinkKind, Error, Workspace, read_scope};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "discussions.create",
        requires: &[],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS discussions (
                   id TEXT NOT NULL PRIMARY KEY,
                   source_kind TEXT NOT NULL, source_id TEXT NOT NULL,
                   quote TEXT, original_quote TEXT, prefix TEXT, suffix TEXT,
                   position INTEGER, revision TEXT,
                   resolved_at TEXT,
                   created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
                 CREATE INDEX IF NOT EXISTS discussions_by_source
                   ON discussions(source_kind, source_id, created_at, id);
                 CREATE TABLE IF NOT EXISTS discussion_entries (
                   id TEXT NOT NULL PRIMARY KEY,
                   discussion_id TEXT NOT NULL REFERENCES discussions(id),
                   parent_id TEXT REFERENCES discussion_entries(id),
                   kind TEXT NOT NULL DEFAULT 'comment',
                   body TEXT NOT NULL,
                   editing_agent TEXT,
                   created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
                 CREATE INDEX IF NOT EXISTS discussion_entries_by_discussion
                   ON discussion_entries(discussion_id, created_at, id);",
            )?;
            Ok(())
        },
        tables: &[
            Table::exported(
                "discussions",
                "id, source_kind, source_id, quote, original_quote, prefix, suffix, position, revision, resolved_at, created_at, updated_at",
                Moves,
            ),
            Table::exported(
                "discussion_entries",
                "id, discussion_id, parent_id, kind, body, editing_agent, created_at, updated_at",
                Moves,
            ),
        ],
    }],
};

/// How much text on each side of a passage is kept to tell repeats apart.
const CONTEXT: usize = 40;
/// A side of the context counts as matching from this many characters, or when it matches
/// all that was kept and that is not trivially short.
const CONTEXT_MATCH: usize = 12;
const CONTEXT_MATCH_MINIMUM: usize = 4;
/// An only occurrence of a passage this long is followed even when both sides changed.
const DISTINCTIVE: usize = 24;
const MAX_ENTRY_CHARS: usize = 20_000;
const MAX_QUOTE_CHARS: usize = 2_000;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The kinds of record that can own a discussion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscussionSourceKind {
    Document,
    /// A Ticket or a passage of its description.
    Ticket,
    /// One authored update on a Ticket.
    TicketUpdate,
}

impl DiscussionSourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Ticket => "ticket",
            Self::TicketUpdate => "ticket_update",
        }
    }

    fn parse(value: &str) -> rusqlite::Result<Self> {
        match value {
            "document" => Ok(Self::Document),
            "ticket" => Ok(Self::Ticket),
            "ticket_update" => Ok(Self::TicketUpdate),
            _ => Err(rusqlite::Error::InvalidColumnType(
                12,
                value.to_owned(),
                rusqlite::types::Type::Text,
            )),
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionSource {
    pub kind: DiscussionSourceKind,
    pub id: String,
}

impl DiscussionSource {
    pub fn document(id: impl Into<String>) -> Self {
        Self {
            kind: DiscussionSourceKind::Document,
            id: id.into(),
        }
    }

    pub fn ticket(ticket_id: impl Into<String>) -> Self {
        Self {
            kind: DiscussionSourceKind::Ticket,
            id: ticket_id.into(),
        }
    }

    /// The id keeps the Ticket with the update, so a deleted update's threads stay with it.
    pub fn ticket_update(ticket_id: &str, activity_id: &str) -> Self {
        Self {
            kind: DiscussionSourceKind::TicketUpdate,
            id: format!("{ticket_id}/{activity_id}"),
        }
    }

    /// The Ticket a source is on, for sources on one.
    pub fn ticket_id(&self) -> Option<&str> {
        match self.kind {
            DiscussionSourceKind::Ticket => Some(&self.id),
            _ => self.update_ids().map(|ids| ids.0),
        }
    }

    /// The Ticket and Activity ids of an update source.
    pub fn update_ids(&self) -> Option<(&str, &str)> {
        match self.kind {
            DiscussionSourceKind::TicketUpdate => self.id.split_once('/'),
            _ => None,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A passage a person selected, as it reads on screen, with the text around it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSelection {
    pub quote: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The words a discussion was attached to and the evidence used to find them again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionAnchor {
    /// The words the discussion is attached to now; a relocation replaces them.
    pub quote: String,
    /// The words first selected. Never changes.
    pub original_quote: String,
    pub prefix: String,
    pub suffix: String,
    /// Where the passage started, counted in visible characters without white space.
    pub position: u32,
    /// Fingerprint of the Document text when the passage was recorded.
    pub revision: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Where the passage is in the source as it reads now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AnchorState {
    /// A discussion on the whole record.
    Whole,
    /// Found with confidence; `occurrence` counts matches of the quote from 0.
    Attached { occurrence: u32 },
    /// The words appear, but not confidently where they were.
    Ambiguous,
    /// The words are no longer there.
    Missing,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discussion {
    pub id: String,
    pub source: DiscussionSource,
    pub anchor: Option<DiscussionAnchor>,
    pub anchor_state: AnchorState,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub entry_count: u32,
    /// The comment that started the thread, so a list reads without opening each one.
    pub first_entry: Option<DiscussionEntry>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionEntry {
    pub id: String,
    pub discussion_id: String,
    pub parent_id: Option<String>,
    pub body: String,
    /// The agent that wrote it; none means the person.
    pub editing_agent: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionPage {
    pub discussions: Vec<Discussion>,
    pub next_offset: Option<u32>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A discussion with one page of its entries, oldest first: a reply never precedes what it
/// answers, and replies to the same entry keep this order on every device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionThread {
    pub discussion: Discussion,
    pub entries: Vec<DiscussionEntry>,
    pub next_offset: Option<u32>,
}

/// The source's readable text, with and without white space. Matching ignores white space
/// so a selection copied from the rendered Document matches its Markdown.
struct SourceText {
    compact: Vec<char>,
    revision: String,
}

impl SourceText {
    fn of_markdown(body: &str) -> Self {
        let compact: Vec<char> = compact(&visible_text(body));
        let revision = Sha256::digest(compact.iter().collect::<String>())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self { compact, revision }
    }

    fn occurrences(&self, quote: &[char]) -> Vec<usize> {
        if quote.is_empty() || quote.len() > self.compact.len() {
            return Vec::new();
        }
        self.compact
            .windows(quote.len())
            .enumerate()
            .filter(|(_, window)| *window == quote)
            .map(|(start, _)| start)
            .collect()
    }

    /// How many characters before and after the passage at `start` still match.
    fn context_match(
        &self,
        start: usize,
        length: usize,
        prefix: &[char],
        suffix: &[char],
    ) -> (usize, usize) {
        let before = self.compact[..start]
            .iter()
            .rev()
            .zip(prefix.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let after = self.compact[start + length..]
            .iter()
            .zip(suffix)
            .take_while(|(a, b)| a == b)
            .count();
        (before, after)
    }

    fn locate(&self, anchor: &DiscussionAnchor) -> AnchorState {
        let quote = compact(&anchor.quote);
        let starts = self.occurrences(&quote);
        if starts.is_empty() {
            return AnchorState::Missing;
        }
        let attached = |start: usize| AnchorState::Attached {
            occurrence: starts.iter().position(|s| *s == start).unwrap_or(0) as u32,
        };
        let position = anchor.position as usize;
        if anchor.revision == self.revision && starts.contains(&position) {
            return attached(position);
        }
        let prefix = compact(&anchor.prefix);
        let suffix = compact(&anchor.suffix);
        let side = |matched: usize, kept: usize| {
            matched >= CONTEXT_MATCH || (matched == kept && matched >= CONTEXT_MATCH_MINIMUM)
        };
        let supported: Vec<usize> = starts
            .iter()
            .copied()
            .filter(|start| {
                let (before, after) = self.context_match(*start, quote.len(), &prefix, &suffix);
                side(before, prefix.len()) || side(after, suffix.len())
            })
            .collect();
        match supported.as_slice() {
            [start] => attached(*start),
            [] if starts.len() == 1 && quote.len() >= DISTINCTIVE => attached(starts[0]),
            _ => AnchorState::Ambiguous,
        }
    }

    /// Record a new selection, refusing words that are not there or could be several places.
    fn anchor(&self, selection: &NewSelection) -> Result<DiscussionAnchor, Error> {
        let quote_text = selection
            .quote
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if quote_text.chars().count() > MAX_QUOTE_CHARS {
            return Err(Error::SelectionTooLong);
        }
        let quote = compact(&quote_text);
        let prefix = compact(&selection.prefix);
        let suffix = compact(&selection.suffix);
        let scored: Vec<(usize, usize)> = self
            .occurrences(&quote)
            .into_iter()
            .map(|start| {
                let (before, after) = self.context_match(start, quote.len(), &prefix, &suffix);
                (start, before + after)
            })
            .collect();
        let best = scored
            .iter()
            .map(|(_, score)| *score)
            .max()
            .ok_or(Error::SelectionNotFound)?;
        let mut matches = scored.iter().filter(|(_, score)| *score == best);
        let (Some(&(start, _)), None) = (matches.next(), matches.next()) else {
            return Err(Error::SelectionAmbiguous);
        };
        let text = |range: std::ops::Range<usize>| self.compact[range].iter().collect::<String>();
        let end = start + quote.len();
        Ok(DiscussionAnchor {
            original_quote: quote_text.clone(),
            quote: quote_text,
            prefix: text(start.saturating_sub(CONTEXT)..start),
            suffix: text(end..(end + CONTEXT).min(self.compact.len())),
            position: u32::try_from(start).map_err(|_| Error::SelectionTooLong)?,
            revision: self.revision.clone(),
        })
    }
}

fn compact(text: &str) -> Vec<char> {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The readable paragraph of a Document that holds `quote`, matched ignoring white space.
pub(crate) fn paragraph_around(body: &str, quote: &str) -> Option<String> {
    let quote: String = compact(quote).into_iter().collect();
    body.split("\n\n").map(visible_text).find_map(|paragraph| {
        let text: String = compact(&paragraph).into_iter().collect();
        text.contains(&quote).then(|| paragraph.trim().to_owned())
    })
}

/// What the rendered Document reads as: Markdown marks and link targets are left out.
fn visible_text(body: &str) -> String {
    let mut text = String::new();
    for event in Parser::new_ext(body, Options::all()) {
        match event {
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => text.push(' '),
            Event::Start(Tag::TableCell) => text.push(' '),
            _ => {}
        }
    }
    text
}

const COLUMNS: &str = "d.id, d.source_id, d.quote, d.original_quote, d.prefix, d.suffix, \
    d.position, d.revision, d.resolved_at, d.created_at, d.updated_at, \
    (SELECT count(*) FROM discussion_entries e WHERE e.discussion_id = d.id), d.source_kind";

const ENTRY_COLUMNS: &str =
    "id, discussion_id, parent_id, body, editing_agent, created_at, updated_at";

fn entry_row(row: &Row<'_>) -> rusqlite::Result<DiscussionEntry> {
    Ok(DiscussionEntry {
        id: row.get(0)?,
        discussion_id: row.get(1)?,
        parent_id: row.get(2)?,
        body: row.get(3)?,
        editing_agent: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn discussion_row(row: &Row<'_>) -> rusqlite::Result<Discussion> {
    let anchor = match row.get::<_, Option<String>>(2)? {
        None => None,
        Some(quote) => Some(DiscussionAnchor {
            quote,
            original_quote: row.get(3)?,
            prefix: row.get(4)?,
            suffix: row.get(5)?,
            position: row.get(6)?,
            revision: row.get(7)?,
        }),
    };
    Ok(Discussion {
        id: row.get(0)?,
        source: DiscussionSource {
            kind: DiscussionSourceKind::parse(&row.get::<_, String>(12)?)?,
            id: row.get(1)?,
        },
        anchor,
        anchor_state: AnchorState::Whole,
        resolved_at: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        entry_count: row.get(11)?,
        first_entry: None,
    })
}

fn entries(
    conn: &Connection,
    discussion_id: &str,
    limit: u32,
    offset: u32,
) -> Result<Vec<DiscussionEntry>, Error> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {ENTRY_COLUMNS} FROM discussion_entries WHERE discussion_id = ?1
         ORDER BY created_at, id LIMIT ?2 OFFSET ?3"
    ))?;
    Ok(statement
        .query_map(params![discussion_id, limit, offset], entry_row)?
        .collect::<Result<_, _>>()?)
}

/// Fill in what a stored row cannot say on its own.
fn complete(
    conn: &Connection,
    discussion: &mut Discussion,
    text: &SourceText,
) -> Result<(), Error> {
    if let Some(anchor) = &discussion.anchor {
        discussion.anchor_state = text.locate(anchor);
    }
    discussion.first_entry = entries(conn, &discussion.id, 1, 0)?.pop();
    Ok(())
}

/// A source as it reads now.
struct SourceRecord {
    /// None when the source was deleted and its threads outlive it, as an update can be.
    body: Option<String>,
    trashed: bool,
}

impl SourceRecord {
    fn text(&self) -> SourceText {
        SourceText::of_markdown(self.body.as_deref().unwrap_or_default())
    }
}

/// The source's current Markdown. A missing Document or Ticket is an error, not an empty
/// text.
fn source_record(conn: &Connection, source: &DiscussionSource) -> Result<SourceRecord, Error> {
    let read = |sql: &str, id: &str| {
        conn.query_row(sql, [id], |row| {
            Ok(SourceRecord {
                body: row.get(0)?,
                trashed: row.get(1)?,
            })
        })
        .optional()
    };
    const TICKET: &str = "SELECT body, trashed FROM tickets WHERE id = ?1";
    match source.kind {
        DiscussionSourceKind::Document => read(
            "SELECT body, trashed FROM documents WHERE id = ?1",
            &source.id,
        )?
        .ok_or_else(|| Error::DocumentNotFound(source.id.clone())),
        DiscussionSourceKind::Ticket => {
            read(TICKET, &source.id)?.ok_or_else(|| Error::NotFound(source.id.clone()))
        }
        DiscussionSourceKind::TicketUpdate => {
            let (ticket, activity) = source
                .update_ids()
                .ok_or_else(|| Error::ActivityNotFound(source.id.clone()))?;
            let owner = read(TICKET, ticket)?.ok_or_else(|| Error::NotFound(ticket.to_owned()))?;
            let brief = conn
                .query_row(
                    "SELECT brief FROM activities WHERE ticket_id = ?1 AND id = ?2",
                    [ticket, activity],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(SourceRecord {
                body: brief,
                trashed: owner.trashed,
            })
        }
    }
}

/// What an invited Agent is told about a source.
pub struct DiscussionSubject {
    /// Short name for a Chat title.
    pub name: String,
    /// Says what the source is and how to read it.
    pub introduction: String,
    /// The source's Markdown; empty when the source was deleted.
    pub body: String,
    /// The record the Chat links to.
    pub link: ChatLink,
}

/// The source for a write: Trash is read-only until restored.
fn writable_source(conn: &Connection, source: &DiscussionSource) -> Result<SourceRecord, Error> {
    let record = source_record(conn, source)?;
    if record.trashed {
        return Err(match source.kind {
            DiscussionSourceKind::Document => Error::DocumentTrashed(source.id.clone()),
            DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                let ticket = source.update_ids().map_or(source.id.as_str(), |ids| ids.0);
                Error::Trashed(conn.query_row(
                    "SELECT reference FROM tickets WHERE id = ?1",
                    [ticket],
                    |row| row.get(0),
                )?)
            }
        });
    }
    Ok(record)
}

/// The words an anchor on the whole of `source` keeps. An update keeps all it said, so an
/// edit or removal shows as a changed source; other sources are just themselves.
fn anchor_for(
    source: &DiscussionSource,
    record: &SourceRecord,
    selection: Option<&NewSelection>,
) -> Result<Option<DiscussionAnchor>, Error> {
    if source.kind != DiscussionSourceKind::TicketUpdate {
        return selection.map(|s| record.text().anchor(s)).transpose();
    }
    let Some(brief) = record.body.as_deref() else {
        let id = source.update_ids().map_or(source.id.as_str(), |ids| ids.1);
        return Err(Error::ActivityNotFound(id.to_owned()));
    };
    let text = record.text();
    if let Some(selection) = selection {
        return text.anchor(selection).map(Some);
    }
    let said: String = visible_text(brief)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_QUOTE_CHARS)
        .collect();
    if said.is_empty() {
        return Ok(None);
    }
    text.anchor(&NewSelection {
        quote: said,
        ..Default::default()
    })
    .map(Some)
}

fn find(conn: &Connection, id: &str) -> Result<Discussion, Error> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM discussions d WHERE d.id = ?1"),
        [id],
        discussion_row,
    )
    .optional()?
    .ok_or_else(|| Error::DiscussionNotFound(id.to_owned()))
}

fn get(conn: &Connection, id: &str) -> Result<Discussion, Error> {
    let mut discussion = find(conn, id)?;
    let record = source_record(conn, &discussion.source)?;
    complete(conn, &mut discussion, &record.text())?;
    Ok(discussion)
}

fn comment_body(body: &str) -> Result<&str, Error> {
    let body = body.trim();
    if body.is_empty() {
        return Err(Error::EmptyComment);
    }
    if body.chars().count() > MAX_ENTRY_CHARS {
        return Err(Error::CommentTooLong);
    }
    Ok(body)
}

/// The anchor a discussion started now would get. Reads only.
pub(crate) fn preview_anchor(
    conn: &Connection,
    source: &DiscussionSource,
    selection: Option<&NewSelection>,
) -> Result<Option<DiscussionAnchor>, Error> {
    anchor_for(source, &writable_source(conn, source)?, selection)
}

fn insert_entry(
    conn: &Connection,
    discussion_id: &str,
    parent_id: Option<&str>,
    body: &str,
    agent: Option<&str>,
) -> Result<DiscussionEntry, Error> {
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO discussion_entries (id, discussion_id, parent_id, body, editing_agent)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, discussion_id, parent_id, body, agent],
    )?;
    Ok(conn.query_row(
        &format!("SELECT {ENTRY_COLUMNS} FROM discussion_entries WHERE id = ?1"),
        [&id],
        entry_row,
    )?)
}

fn touch(conn: &Connection, id: &str) -> Result<(), Error> {
    conn.execute(
        "UPDATE discussions SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

impl Workspace {
    /// The reference to open a source's Ticket by, for sources on one.
    pub fn discussion_ticket_reference(
        &self,
        source: &DiscussionSource,
    ) -> Result<Option<String>, Error> {
        let Some(ticket) = source.ticket_id() else {
            return Ok(None);
        };
        Ok(self
            .connection
            .query_row(
                "SELECT reference FROM tickets WHERE id = ?1",
                [ticket],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The source of a discussion as an Agent is told about it. A source in Trash is
    /// refused.
    pub fn discussion_subject(
        &self,
        source: &DiscussionSource,
    ) -> Result<DiscussionSubject, Error> {
        let conn = &self.connection;
        let record = writable_source(conn, source)?;
        let body = record.body.unwrap_or_default();
        Ok(match source.kind {
            DiscussionSourceKind::Document => {
                let document = self.show_document(&source.id)?;
                let title = document.title.unwrap_or(document.heading);
                DiscussionSubject {
                    introduction: format!(
                        "Document {title:?}. Read it with `ticketd document show {}`.",
                        source.id
                    ),
                    name: title,
                    body,
                    link: ChatLink {
                        kind: ChatLinkKind::Document,
                        id: source.id.clone(),
                    },
                }
            }
            DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                let ticket = source.update_ids().map_or(source.id.as_str(), |ids| ids.0);
                let (reference, title): (String, String) = conn.query_row(
                    "SELECT reference, title FROM tickets WHERE id = ?1",
                    [ticket],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let (name, about) = if source.kind == DiscussionSourceKind::Ticket {
                    (reference.clone(), "Ticket")
                } else {
                    (format!("an update on {reference}"), "An update on Ticket")
                };
                DiscussionSubject {
                    name,
                    introduction: format!(
                        "{about} {reference} {title:?}. Read it with `ticketd show {reference}`."
                    ),
                    body,
                    link: ChatLink {
                        kind: ChatLinkKind::Ticket,
                        id: ticket.to_owned(),
                    },
                }
            }
        })
    }

    /// Start a discussion on a record, or on a passage of it when `selection` is given.
    pub fn start_discussion(
        &mut self,
        source: &DiscussionSource,
        selection: Option<&NewSelection>,
        body: &str,
        agent: Option<&str>,
    ) -> Result<Discussion, Error> {
        let body = comment_body(body)?;
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            let record = writable_source(conn, source)?;
            let anchor = anchor_for(source, &record, selection)?;
            let id = Uuid::new_v4().to_string();
            let anchor = anchor.as_ref();
            conn.execute(
                "INSERT INTO discussions (id, source_kind, source_id, quote, original_quote,
                   prefix, suffix, position, revision)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    id,
                    source.kind.as_str(),
                    source.id,
                    anchor.map(|a| &a.quote),
                    anchor.map(|a| &a.original_quote),
                    anchor.map(|a| &a.prefix),
                    anchor.map(|a| &a.suffix),
                    anchor.map(|a| a.position),
                    anchor.map(|a| &a.revision),
                ],
            )?;
            insert_entry(conn, &id, None, body, agent)?;
            get(conn, &id)
        })
    }

    /// Add a comment to a discussion, answering `parent_id` or the thread itself.
    pub fn reply_to_discussion(
        &mut self,
        id: &str,
        parent_id: Option<&str>,
        body: &str,
        agent: Option<&str>,
    ) -> Result<DiscussionEntry, Error> {
        let body = comment_body(body)?;
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            let discussion = find(conn, id)?;
            writable_source(conn, &discussion.source)?;
            if let Some(parent) = parent_id {
                let known: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM discussion_entries WHERE id = ?1 AND discussion_id = ?2)",
                    params![parent, id],
                    |row| row.get(0),
                )?;
                if !known {
                    return Err(Error::CommentNotFound(parent.to_owned()));
                }
            }
            let entry = insert_entry(conn, id, parent_id, body, agent)?;
            touch(conn, id)?;
            Ok(entry)
        })
    }

    /// Resolve a discussion, or reopen it. Repeating the current state changes nothing.
    pub fn set_discussion_resolved(
        &mut self,
        id: &str,
        resolved: bool,
    ) -> Result<Discussion, Error> {
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            let discussion = find(conn, id)?;
            writable_source(conn, &discussion.source)?;
            conn.execute(
                "UPDATE discussions SET
                   resolved_at = CASE WHEN ?2 THEN strftime('%Y-%m-%dT%H:%M:%fZ','now') END,
                   updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                 WHERE id = ?1 AND (resolved_at IS NOT NULL) <> ?2",
                params![id, resolved],
            )?;
            get(conn, id)
        })
    }

    /// Attach a discussion to a passage the person picked, or to the whole record. The
    /// words first selected are kept.
    pub fn relocate_discussion(
        &mut self,
        id: &str,
        selection: Option<&NewSelection>,
    ) -> Result<Discussion, Error> {
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            let discussion = find(conn, id)?;
            let record = writable_source(conn, &discussion.source)?;
            let anchor = anchor_for(&discussion.source, &record, selection)?;
            let original = discussion.anchor.map(|a| a.original_quote);
            let anchor = anchor.as_ref();
            conn.execute(
                "UPDATE discussions SET quote = ?2, original_quote = COALESCE(?3, ?2),
                   prefix = ?4, suffix = ?5, position = ?6, revision = ?7,
                   updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                 WHERE id = ?1",
                params![
                    id,
                    anchor.map(|a| &a.quote),
                    anchor.and(original),
                    anchor.map(|a| &a.prefix),
                    anchor.map(|a| &a.suffix),
                    anchor.map(|a| a.position),
                    anchor.map(|a| &a.revision),
                ],
            )?;
            get(conn, id)
        })
    }

    /// The discussions of one source, oldest first. A Ticket's include those on its
    /// updates. Resolved ones only when asked for.
    pub fn discussions(
        &self,
        source: &DiscussionSource,
        include_resolved: bool,
        limit: u32,
        offset: u32,
    ) -> Result<DiscussionPage, Error> {
        read_scope::run(&self.connection, |conn| {
            let record = source_record(conn, source)?;
            let text = record.text();
            let limit = limit.clamp(1, 100);
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM discussions d
                 WHERE ((d.source_kind = ?1 AND d.source_id = ?2)
                     OR (?1 = 'ticket' AND d.source_kind = 'ticket_update'
                         AND d.source_id >= ?2 || '/' AND d.source_id < ?2 || '0'))
                   AND (?3 OR d.resolved_at IS NULL)
                 ORDER BY d.created_at, d.id LIMIT ?4 OFFSET ?5"
            ))?;
            let mut discussions = statement
                .query_map(
                    params![
                        source.kind.as_str(),
                        source.id,
                        include_resolved,
                        limit + 1,
                        offset
                    ],
                    discussion_row,
                )?
                .collect::<Result<Vec<_>, _>>()?;
            let next_offset = (discussions.len() > limit as usize).then(|| offset + limit);
            discussions.truncate(limit as usize);
            for discussion in &mut discussions {
                if discussion.source == *source {
                    complete(conn, discussion, &text)?;
                } else {
                    let own = source_record(conn, &discussion.source)?;
                    complete(conn, discussion, &own.text())?;
                }
            }
            Ok(DiscussionPage {
                discussions,
                next_offset,
            })
        })
    }

    pub fn discussion(&self, id: &str, limit: u32, offset: u32) -> Result<DiscussionThread, Error> {
        read_scope::run(&self.connection, |conn| {
            let discussion = get(conn, id)?;
            let limit = limit.clamp(1, 200);
            let mut entries = entries(conn, id, limit + 1, offset)?;
            let next_offset = (entries.len() > limit as usize).then(|| offset + limit);
            entries.truncate(limit as usize);
            Ok(DiscussionThread {
                discussion,
                entries,
                next_offset,
            })
        })
    }
}
