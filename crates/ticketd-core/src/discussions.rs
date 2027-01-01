//! Discussions: comment threads owned by a source record (a Document, a Ticket or one of its
//! updates), attached to the whole record or to a passage in it. Reading or writing a discussion never creates a Chat or a Turn.
//!
//! The source is a `(kind, id)` pair so other records can own discussions without changing
//! this storage. A passage keeps the words the person selected; where it is now is worked
//! out on every read, so an edit can never move a discussion to different content.

pub(crate) mod artifacts;
mod feedback;
pub(crate) mod outcomes;
pub(crate) mod revisions;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

mod files;
pub use feedback::{ArtifactFeedback, ArtifactFeedbackComment};
pub(crate) use files::pin as pin_file;
pub use files::{
    ArtifactSpot, FileAnchor, FileLocator, FileRevisionRef, HtmlStep, REGION_SCALE, WishedSize,
};

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Error, Workspace, read_scope};

pub(crate) use outcomes::STORAGE as OUTCOME_STORAGE;
pub use outcomes::{
    DiscussionOutcome, DiscussionOutcomeKind, OutcomeTarget, OutcomeTicket, TicketDiscussionOrigin,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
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
        },
        Migration {
            id: "discussions.file_anchors",
            requires: &["discussions.create"],
            apply: |tx| {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS discussion_file_anchors (
                   discussion_id TEXT NOT NULL PRIMARY KEY REFERENCES discussions(id),
                   pinned TEXT NOT NULL, original TEXT NOT NULL);",
                )?;
                Ok(())
            },
            tables: &[Table::exported(
                "discussion_file_anchors",
                "discussion_id, pinned, original",
                Moves,
            )],
        },
        Migration {
            id: "discussions.sync",
            requires: &[
                "discussions.create",
                "discussions.file_anchors",
                "discussions.outcomes",
            ],
            // Change capture for the tables a discussion's file is made of; sync uploads
            // the discussions already there.
            apply: |tx| crate::sync::migrate_capture(tx),
            tables: &[],
        },
    ],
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
    Attachment,
    /// The whole Plan. A requirement in its spec belongs to the spec Document.
    Plan,
    /// An Artifact. Each discussion on it names one exact version, member and place.
    Artifact,
}

impl DiscussionSourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Ticket => "ticket",
            Self::TicketUpdate => "ticket_update",
            Self::Attachment => "attachment",
            Self::Plan => "plan",
            Self::Artifact => "artifact",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [
            Self::Document,
            Self::Ticket,
            Self::TicketUpdate,
            Self::Attachment,
            Self::Plan,
            Self::Artifact,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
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

    pub fn plan(id: impl Into<String>) -> Self {
        Self {
            kind: DiscussionSourceKind::Plan,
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
            DiscussionSourceKind::TicketUpdate => self.update_ids().map(|ids| ids.0),
            DiscussionSourceKind::Document
            | DiscussionSourceKind::Attachment
            | DiscussionSourceKind::Plan
            | DiscussionSourceKind::Artifact => None,
        }
    }

    /// The Ticket and Activity ids of an update source.
    pub fn update_ids(&self) -> Option<(&str, &str)> {
        match self.kind {
            DiscussionSourceKind::TicketUpdate => self.id.split_once('/'),
            DiscussionSourceKind::Document
            | DiscussionSourceKind::Ticket
            | DiscussionSourceKind::Attachment
            | DiscussionSourceKind::Plan
            | DiscussionSourceKind::Artifact => None,
        }
    }

    pub fn artifact(id: impl Into<String>) -> Self {
        Self {
            kind: DiscussionSourceKind::Artifact,
            id: id.into(),
        }
    }

    pub fn attachment(id: impl Into<String>) -> Self {
        Self {
            kind: DiscussionSourceKind::Attachment,
            id: id.into(),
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
    /// The File's bytes are no longer the ones the pin was made on.
    Changed,
    /// The File, or the bytes the pin was made on, cannot be read.
    Unavailable,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discussion {
    pub id: String,
    pub source: DiscussionSource,
    pub anchor: Option<DiscussionAnchor>,
    /// Set for a discussion on a File.
    pub file: Option<FileAnchor>,
    pub anchor_state: AnchorState,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub entry_count: u32,
    /// The comment that started the thread, so a list reads without opening each one.
    pub first_entry: Option<DiscussionEntry>,
    /// What was made from the conclusion, oldest first.
    pub outcomes: Vec<DiscussionOutcome>,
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

/// The source's readable text, with white space stripped. Matching ignores white space
/// so a selection copied from the rendered Document matches its Markdown.
struct SourceText {
    compact: String,
    is_ascii: bool,
    revision: String,
}

impl SourceText {
    fn of_markdown(body: &str) -> Self {
        let mut compact = String::with_capacity(body.len());
        for event in Parser::new_ext(body, Options::all()) {
            if let Event::Text(part) | Event::Code(part) = event {
                push_compact(&mut compact, &part);
            }
        }
        let is_ascii = compact.is_ascii();
        let revision = sha256_hex(compact.as_bytes());
        Self {
            compact,
            is_ascii,
            revision,
        }
    }

    /// Every occurrence of `quote` in `self.compact` as `(byte_start, char_start)`,
    /// including overlapping matches, in ascending order.
    fn occurrences(&self, quote: &str) -> Vec<(usize, usize)> {
        if quote.is_empty() || quote.len() > self.compact.len() {
            return Vec::new();
        }
        let mut results = Vec::new();
        let mut search_from = 0;
        let mut counted_byte = 0;
        let mut counted_char = 0;
        while let Some(rel) = self.compact[search_from..].find(quote) {
            let byte_start = search_from + rel;
            let char_start = if self.is_ascii {
                byte_start
            } else {
                counted_char += self.compact[counted_byte..byte_start].chars().count();
                counted_byte = byte_start;
                counted_char
            };
            results.push((byte_start, char_start));
            if self.is_ascii {
                search_from = byte_start + 1;
            } else {
                let Some(first) = self.compact[byte_start..].chars().next() else {
                    break;
                };
                search_from = byte_start + first.len_utf8();
            }
        }
        results
    }

    /// How many characters before and after the passage at `byte_start` still match.
    fn context_match(
        &self,
        byte_start: usize,
        quote_byte_len: usize,
        prefix: &str,
        suffix: &str,
    ) -> (usize, usize) {
        let before = self.compact[..byte_start]
            .chars()
            .rev()
            .zip(prefix.chars().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let after = self.compact[byte_start + quote_byte_len..]
            .chars()
            .zip(suffix.chars())
            .take_while(|(a, b)| a == b)
            .count();
        (before, after)
    }

    fn locate(&self, anchor: &DiscussionAnchor) -> AnchorState {
        let quote = compact_string(&anchor.quote);
        let starts = self.occurrences(&quote);
        if starts.is_empty() {
            return AnchorState::Missing;
        }
        let position = anchor.position as usize;
        if anchor.revision == self.revision
            && let Some(occurrence) = starts
                .iter()
                .position(|&(_, char_start)| char_start == position)
        {
            return AnchorState::Attached {
                occurrence: occurrence as u32,
            };
        }
        let prefix = compact_string(&anchor.prefix);
        let suffix = compact_string(&anchor.suffix);
        let prefix_chars = prefix.chars().count();
        let suffix_chars = suffix.chars().count();
        let side = |matched: usize, kept: usize| {
            matched >= CONTEXT_MATCH || (matched == kept && matched >= CONTEXT_MATCH_MINIMUM)
        };
        let mut supported = starts.iter().enumerate().filter(|&(_, &(byte_start, _))| {
            let (before, after) = self.context_match(byte_start, quote.len(), &prefix, &suffix);
            side(before, prefix_chars) || side(after, suffix_chars)
        });
        match (supported.next(), supported.next()) {
            (Some((occurrence, _)), None) => AnchorState::Attached {
                occurrence: occurrence as u32,
            },
            (None, _) if starts.len() == 1 && quote.chars().count() >= DISTINCTIVE => {
                AnchorState::Attached { occurrence: 0 }
            }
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
        let quote = compact_string(&quote_text);
        let prefix = compact_string(&selection.prefix);
        let suffix = compact_string(&selection.suffix);
        let scored: Vec<(usize, usize, usize)> = self
            .occurrences(&quote)
            .into_iter()
            .map(|(byte_start, char_start)| {
                let (before, after) = self.context_match(byte_start, quote.len(), &prefix, &suffix);
                (byte_start, char_start, before + after)
            })
            .collect();
        let best = scored
            .iter()
            .map(|&(_, _, score)| score)
            .max()
            .ok_or(Error::SelectionNotFound)?;
        let mut matches = scored.iter().filter(|&&(_, _, score)| score == best);
        let (Some(&(byte_start, char_start, _)), None) = (matches.next(), matches.next()) else {
            return Err(Error::SelectionAmbiguous);
        };
        let prefix_start = self.compact[..byte_start]
            .char_indices()
            .rev()
            .nth(CONTEXT.saturating_sub(1))
            .map_or(0, |(idx, _)| idx);
        let byte_end = byte_start + quote.len();
        let suffix_end = self.compact[byte_end..]
            .char_indices()
            .nth(CONTEXT)
            .map_or(self.compact.len(), |(rel, _)| byte_end + rel);
        Ok(DiscussionAnchor {
            original_quote: quote_text.clone(),
            quote: quote_text,
            prefix: self.compact[prefix_start..byte_start].to_owned(),
            suffix: self.compact[byte_end..suffix_end].to_owned(),
            position: u32::try_from(char_start).map_err(|_| Error::SelectionTooLong)?,
            revision: self.revision.clone(),
        })
    }
}

fn push_compact(out: &mut String, text: &str) {
    let mut start = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = start.take() {
                out.push_str(&text[s..idx]);
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        out.push_str(&text[s..]);
    }
}

fn compact_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_compact(&mut out, text);
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut buf = [0u8; 64];
    for (i, byte) in digest.iter().enumerate() {
        buf[i * 2] = HEX[(byte >> 4) as usize];
        buf[i * 2 + 1] = HEX[(byte & 0x0f) as usize];
    }
    std::str::from_utf8(&buf)
        .map(str::to_owned)
        .unwrap_or_default()
}

/// The readable paragraph of a Document that holds `quote`, matched ignoring white space.
pub(crate) fn paragraph_around(body: &str, quote: &str) -> Option<String> {
    let quote = compact_string(quote);
    body.split("\n\n").map(visible_text).find_map(|paragraph| {
        let text = compact_string(&paragraph);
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
    let kind = row.get::<_, String>(12)?;
    let kind = DiscussionSourceKind::parse(&kind)
        .ok_or_else(|| rusqlite::Error::InvalidColumnType(12, kind, Type::Text))?;
    Ok(Discussion {
        id: row.get(0)?,
        source: DiscussionSource {
            kind,
            id: row.get(1)?,
        },
        anchor,
        file: None,
        anchor_state: AnchorState::Whole,
        resolved_at: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        entry_count: row.get(11)?,
        first_entry: None,
        outcomes: Vec::new(),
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

/// The source as it reads now, against which every pin on it is checked.
enum SourceView {
    Document(SourceText),
    File(files::FileView),
    Artifact(artifacts::ArtifactView),
    /// A Plan has no passages to check.
    Plan,
}

/// Read a source. A missing Document is an error. A missing File is not, because its
/// discussions keep their record of what was reviewed.
fn view(conn: &Connection, source: &DiscussionSource) -> Result<SourceView, Error> {
    match source.kind {
        DiscussionSourceKind::Document => {
            let (body, _) = document_body(conn, &source.id)?;
            Ok(SourceView::Document(SourceText::of_markdown(&body)))
        }
        DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
            Ok(SourceView::Document(source_record(conn, source)?.text()))
        }
        DiscussionSourceKind::Attachment => {
            files::FileView::read(conn, &source.id).map(SourceView::File)
        }
        DiscussionSourceKind::Plan => {
            crate::plans::get(conn, &source.id)?;
            Ok(SourceView::Plan)
        }
        DiscussionSourceKind::Artifact => {
            artifacts::ArtifactView::read(conn, &source.id).map(SourceView::Artifact)
        }
    }
}

/// Fill in what a stored row cannot say on its own.
fn complete(
    conn: &Connection,
    discussion: &mut Discussion,
    view: &SourceView,
) -> Result<(), Error> {
    match view {
        SourceView::Document(text) => {
            if let Some(anchor) = &discussion.anchor {
                discussion.anchor_state = text.locate(anchor);
            }
        }
        SourceView::File(file) => file.complete(conn, discussion)?,
        SourceView::Artifact(artifact) => artifact.complete(conn, discussion)?,
        SourceView::Plan => {}
    }
    discussion.first_entry = entries(conn, &discussion.id, 1, 0)?.pop();
    discussion.outcomes = outcomes::of_discussion(conn, &discussion.id)?;
    Ok(())
}

/// A source as it reads now, for sources that have text.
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

/// A Document's current Markdown and whether it is in Trash.
fn document_body(conn: &Connection, id: &str) -> Result<(String, bool), Error> {
    conn.query_row(
        "SELECT body, trashed FROM documents WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))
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
        DiscussionSourceKind::Document => {
            let (body, trashed) = document_body(conn, &source.id)?;
            Ok(SourceRecord {
                body: Some(body),
                trashed,
            })
        }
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
        DiscussionSourceKind::Attachment => Err(Error::FileLocation("a File has no text")),
        DiscussionSourceKind::Artifact => Err(Error::FileLocation("an Artifact has no text")),
        // Only a whole Plan is discussed, so no passage is ever found in one.
        DiscussionSourceKind::Plan => Ok(SourceRecord {
            body: None,
            trashed: crate::plans::get(conn, &source.id)?.archived,
        }),
    }
}

/// The source for a write: Trash is read-only until restored.
fn writable_source(conn: &Connection, source: &DiscussionSource) -> Result<SourceRecord, Error> {
    let record = source_record(conn, source)?;
    if record.trashed {
        return Err(match source.kind {
            DiscussionSourceKind::Document => Error::DocumentTrashed(source.id.clone()),
            DiscussionSourceKind::Attachment => Error::FileLocation("a File has no text"),
            DiscussionSourceKind::Artifact => Error::FileLocation("an Artifact has no text"),
            DiscussionSourceKind::Plan => Error::PlanArchived,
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

/// Whether comments and resolution may change. A File that is gone keeps its thread open;
/// an archived Plan is read-only.
fn ensure_writable(conn: &Connection, source: &DiscussionSource) -> Result<(), Error> {
    match source.kind {
        DiscussionSourceKind::Attachment | DiscussionSourceKind::Artifact => Ok(()),
        DiscussionSourceKind::Document
        | DiscussionSourceKind::Ticket
        | DiscussionSourceKind::TicketUpdate
        | DiscussionSourceKind::Plan => writable_source(conn, source).map(drop),
    }
}

/// The record a discussion belongs to, without loading or checking its content.
pub(crate) fn source_of(conn: &Connection, id: &str) -> Result<DiscussionSource, Error> {
    conn.prepare_cached("SELECT source_kind, source_id FROM discussions WHERE id = ?1")?
        .query_row([id], |row| {
            let kind = row.get::<_, String>(0)?;
            let kind = DiscussionSourceKind::parse(&kind)
                .ok_or_else(|| rusqlite::Error::InvalidColumnType(0, kind, Type::Text))?;
            Ok(DiscussionSource {
                kind,
                id: row.get(1)?,
            })
        })
        .optional()?
        .ok_or_else(|| Error::DiscussionNotFound(id.to_owned()))
}

pub(crate) fn exists(conn: &Connection, id: &str) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM discussions WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )?)
}

/// Mark a discussion as changed, where it is still there.
pub(crate) fn touch_known(conn: &Connection, id: &str) -> Result<(), Error> {
    if exists(conn, id)? {
        touch(conn, id)?;
    }
    Ok(())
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

/// Verify a text-bearing source exists without reading its body or parsing Markdown.
fn ensure_text_source_exists(conn: &Connection, source: &DiscussionSource) -> Result<(), Error> {
    match source.kind {
        DiscussionSourceKind::Document => {
            let exists: bool = conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM documents WHERE id = ?1)")?
                .query_row([&source.id], |row| row.get(0))?;
            if !exists {
                return Err(Error::DocumentNotFound(source.id.clone()));
            }
            Ok(())
        }
        DiscussionSourceKind::Ticket => {
            let exists: bool = conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM tickets WHERE id = ?1)")?
                .query_row([&source.id], |row| row.get(0))?;
            if !exists {
                return Err(Error::NotFound(source.id.clone()));
            }
            Ok(())
        }
        DiscussionSourceKind::TicketUpdate => {
            let (ticket, _) = source
                .update_ids()
                .ok_or_else(|| Error::ActivityNotFound(source.id.clone()))?;
            let exists: bool = conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM tickets WHERE id = ?1)")?
                .query_row([ticket], |row| row.get(0))?;
            if !exists {
                return Err(Error::NotFound(ticket.to_owned()));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn load_text_source(conn: &Connection, source: &DiscussionSource) -> Result<SourceText, Error> {
    match source.kind {
        DiscussionSourceKind::Document => {
            let (body, _) = document_body(conn, &source.id)?;
            Ok(SourceText::of_markdown(&body))
        }
        DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
            Ok(source_record(conn, source)?.text())
        }
        _ => Err(Error::FileLocation("this source has no text")),
    }
}

enum LazySourceView {
    Text(Option<SourceText>),
    File(files::FileView),
    Artifact(artifacts::ArtifactView),
    Plan,
}

fn lazy_view(conn: &Connection, source: &DiscussionSource) -> Result<LazySourceView, Error> {
    match source.kind {
        DiscussionSourceKind::Document
        | DiscussionSourceKind::Ticket
        | DiscussionSourceKind::TicketUpdate => {
            ensure_text_source_exists(conn, source)?;
            Ok(LazySourceView::Text(None))
        }
        DiscussionSourceKind::Attachment => {
            files::FileView::read(conn, &source.id).map(LazySourceView::File)
        }
        DiscussionSourceKind::Plan => {
            crate::plans::get(conn, &source.id)?;
            Ok(LazySourceView::Plan)
        }
        DiscussionSourceKind::Artifact => {
            artifacts::ArtifactView::read(conn, &source.id).map(LazySourceView::Artifact)
        }
    }
}

fn get(conn: &Connection, id: &str) -> Result<Discussion, Error> {
    let mut discussion = find(conn, id)?;
    if discussion.anchor.is_none()
        && matches!(
            discussion.source.kind,
            DiscussionSourceKind::Document
                | DiscussionSourceKind::Ticket
                | DiscussionSourceKind::TicketUpdate
        )
    {
        ensure_text_source_exists(conn, &discussion.source)?;
        discussion.first_entry = entries(conn, &discussion.id, 1, 0)?.pop();
        discussion.outcomes = outcomes::of_discussion(conn, &discussion.id)?;
        return Ok(discussion);
    }
    let view = view(conn, &discussion.source)?;
    complete(conn, &mut discussion, &view)?;
    Ok(discussion)
}

pub(crate) fn comment_body(body: &str) -> Result<&str, Error> {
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
    // Another desktop's clock may run ahead: a reply still sorts after what it answers.
    conn.execute(
        "INSERT INTO discussion_entries
           (id, discussion_id, parent_id, body, editing_agent, created_at, updated_at)
         SELECT ?1, ?2, ?3, ?4, ?5, stamp, stamp FROM (
           SELECT max(strftime('%Y-%m-%dT%H:%M:%fZ','now'), coalesce(
             (SELECT strftime('%Y-%m-%dT%H:%M:%fZ', created_at, '+0.001 seconds')
                FROM discussion_entries WHERE id = ?3), '')) AS stamp)",
        params![id, discussion_id, parent_id, body, agent],
    )?;
    Ok(conn.query_row(
        &format!("SELECT {ENTRY_COLUMNS} FROM discussion_entries WHERE id = ?1"),
        [&id],
        entry_row,
    )?)
}

/// The person's answer to a question: one more entry, unless it says this already.
pub(crate) fn add_answer(conn: &Connection, id: &str, body: &str) -> Result<(), Error> {
    let said: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM discussion_entries
         WHERE discussion_id = ?1 AND editing_agent IS NULL AND body = ?2)",
        params![id, body],
        |row| row.get(0),
    )?;
    if !said {
        insert_entry(conn, id, None, body, None)?;
        touch(conn, id)?;
    }
    Ok(())
}

/// The newest entry the person wrote, not an Agent.
pub(crate) fn newest_by_person(conn: &Connection, id: &str) -> Result<Option<String>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT body FROM discussion_entries
             WHERE discussion_id = ?1 AND editing_agent IS NULL
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )?
        .query_row([id], |row| row.get(0))
        .optional()?)
}

pub(crate) fn set_resolved(conn: &Connection, id: &str, resolved: bool) -> Result<(), Error> {
    conn.execute(
        "UPDATE discussions SET
           resolved_at = CASE WHEN ?2 THEN strftime('%Y-%m-%dT%H:%M:%fZ','now') END,
           updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE id = ?1 AND (resolved_at IS NOT NULL) <> ?2",
        params![id, resolved],
    )?;
    Ok(())
}

/// A comment that reached nobody goes again. One that a sync folder already holds,
/// or that somebody has since replied to, cannot be removed: it is resolved instead,
/// so that no Send takes it up.
pub(crate) fn take_away(conn: &Connection, id: &str) -> Result<(), Error> {
    let stays: bool = conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM sync_files WHERE kind = 'discussion' AND id = ?1)
                 OR EXISTS (SELECT 1 FROM discussion_outcomes WHERE discussion_id = ?1)
                 OR (SELECT COUNT(*) FROM discussion_entries WHERE discussion_id = ?1) > 1",
        )?
        .query_row([id], |row| row.get(0))?;
    if stays {
        return set_resolved(conn, id, true);
    }
    for sql in [
        "DELETE FROM discussion_file_anchors WHERE discussion_id = ?1",
        "DELETE FROM discussion_entries WHERE discussion_id = ?1",
        "DELETE FROM discussions WHERE id = ?1",
    ] {
        conn.execute(sql, [id])?;
    }
    Ok(())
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
            if source.kind == DiscussionSourceKind::Attachment {
                if selection.is_some() {
                    return Err(Error::FileLocation("a File has no text selection"));
                }
                let whole = FileLocator::Whole;
                return files::start(conn, &source.id, None, &whole, None, body, agent);
            }
            if source.kind == DiscussionSourceKind::Artifact {
                if selection.is_some() {
                    return Err(Error::FileLocation("an Artifact has no text selection"));
                }
                return artifacts::start_on_current(conn, &source.id, body, agent);
            }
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
            let source = source_of(conn, id)?;
            ensure_writable(conn, &source)?;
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
            let source = source_of(conn, id)?;
            ensure_writable(conn, &source)?;
            set_resolved(conn, id, resolved)?;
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
            if discussion.source.kind == DiscussionSourceKind::Attachment {
                if selection.is_some() {
                    return Err(Error::FileLocation("a File has no text selection"));
                }
                return files::relocate(conn, &discussion, None, &FileLocator::Whole, None);
            }
            if discussion.source.kind == DiscussionSourceKind::Artifact {
                return Err(Error::FileLocation(
                    "name the Artifact version and member to move the pin to",
                ));
            }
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
            let mut view = lazy_view(conn, source)?;
            let limit = limit.clamp(1, 100);
            let mut discussions = if source.kind == DiscussionSourceKind::Ticket {
                let mut statement = conn.prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM discussions d
                     WHERE ((d.source_kind = 'ticket' AND d.source_id = ?1)
                         OR (d.source_kind = 'ticket_update'
                             AND d.source_id >= ?1 || '/' AND d.source_id < ?1 || '0'))
                       AND (?2 OR d.resolved_at IS NULL)
                     ORDER BY d.created_at, d.id LIMIT ?3 OFFSET ?4"
                ))?;
                statement
                    .query_map(
                        params![source.id, include_resolved, limit + 1, offset],
                        discussion_row,
                    )?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                let mut statement = conn.prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM discussions d
                     WHERE d.source_kind = ?1 AND d.source_id = ?2
                       AND (?3 OR d.resolved_at IS NULL)
                     ORDER BY d.created_at, d.rowid LIMIT ?4 OFFSET ?5"
                ))?;
                statement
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
                    .collect::<Result<Vec<_>, _>>()?
            };
            let next_offset = (discussions.len() > limit as usize).then(|| offset + limit);
            discussions.truncate(limit as usize);
            if let LazySourceView::File(file) = &view
                && !file.exists()
                && discussions.is_empty()
            {
                return Err(Error::NotFound(source.id.clone()));
            }
            if let LazySourceView::Artifact(artifact) = &view
                && !artifact.exists()
                && discussions.is_empty()
            {
                return Err(Error::Artifact(format!("no Artifact '{}'", source.id)));
            }
            if !discussions.is_empty() {
                let ids_json = serde_json::to_string(
                    &discussions
                        .iter()
                        .map(|discussion| discussion.id.as_str())
                        .collect::<Vec<_>>(),
                )?;
                let mut first_entries: std::collections::HashMap<String, DiscussionEntry> = {
                    let mut stmt = conn.prepare_cached(
                        "SELECT e.id, e.discussion_id, e.parent_id, e.body, e.editing_agent, e.created_at, e.updated_at
                           FROM json_each(?1) j
                           JOIN discussion_entries e
                             ON e.id = (SELECT d_e.id FROM discussion_entries d_e
                                         WHERE d_e.discussion_id = j.value
                                         ORDER BY d_e.created_at, d_e.id LIMIT 1)",
                    )?;
                    let mut map = std::collections::HashMap::with_capacity(discussions.len());
                    let mut rows = stmt.query([&ids_json])?;
                    while let Some(row) = rows.next()? {
                        let entry = entry_row(row)?;
                        map.insert(entry.discussion_id.clone(), entry);
                    }
                    map
                };
                let mut all_outcomes = outcomes::of_discussions(conn, &ids_json)?;
                let needs_anchors = discussions.iter().any(|discussion| {
                    matches!(
                        discussion.source.kind,
                        DiscussionSourceKind::Attachment | DiscussionSourceKind::Artifact
                    )
                });
                let mut file_anchors: std::collections::HashMap<String, (String, String)> =
                    if needs_anchors {
                        let mut stmt = conn.prepare_cached(
                            "SELECT discussion_id, pinned, original
                               FROM discussion_file_anchors
                              WHERE discussion_id IN (SELECT value FROM json_each(?1))",
                        )?;
                        let mut map = std::collections::HashMap::new();
                        let mut rows = stmt.query([&ids_json])?;
                        while let Some(row) = rows.next()? {
                            map.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
                        }
                        map
                    } else {
                        std::collections::HashMap::new()
                    };
                let mut extra_views: std::collections::HashMap<(&'static str, String), SourceView> =
                    std::collections::HashMap::new();
                for discussion in &mut discussions {
                    if discussion.source == *source {
                        match &mut view {
                            LazySourceView::Text(cached) => {
                                if let Some(anchor) = &discussion.anchor {
                                    let text = match cached {
                                        Some(text) => text,
                                        None => cached.insert(load_text_source(conn, source)?),
                                    };
                                    discussion.anchor_state = text.locate(anchor);
                                }
                            }
                            LazySourceView::File(file) => {
                                let stored = file_anchors.remove(&discussion.id);
                                file.complete_with_anchor(conn, discussion, stored)?;
                            }
                            LazySourceView::Artifact(artifact) => {
                                let stored = file_anchors.remove(&discussion.id);
                                artifact.complete_with_anchor(conn, discussion, stored)?;
                            }
                            LazySourceView::Plan => {}
                        }
                    } else {
                        let is_text = matches!(
                            discussion.source.kind,
                            DiscussionSourceKind::Document
                                | DiscussionSourceKind::Ticket
                                | DiscussionSourceKind::TicketUpdate
                        );
                        if !is_text || discussion.anchor.is_some() {
                            let key = (
                                discussion.source.kind.as_str(),
                                discussion.source.id.clone(),
                            );
                            if !extra_views.contains_key(&key) {
                                let loaded = self::view(conn, &discussion.source)?;
                                extra_views.insert(key.clone(), loaded);
                            }
                            if let Some(loaded) = extra_views.get(&key) {
                                match loaded {
                                    SourceView::Document(text) => {
                                        if let Some(anchor) = &discussion.anchor {
                                            discussion.anchor_state = text.locate(anchor);
                                        }
                                    }
                                    SourceView::File(file) => {
                                        let stored = file_anchors.remove(&discussion.id);
                                        file.complete_with_anchor(conn, discussion, stored)?;
                                    }
                                    SourceView::Artifact(artifact) => {
                                        let stored = file_anchors.remove(&discussion.id);
                                        artifact.complete_with_anchor(conn, discussion, stored)?;
                                    }
                                    SourceView::Plan => {}
                                }
                            }
                        }
                    }
                    discussion.first_entry = first_entries.remove(&discussion.id);
                    discussion.outcomes = all_outcomes.remove(&discussion.id).unwrap_or_default();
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
