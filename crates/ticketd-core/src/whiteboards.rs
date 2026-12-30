//! Whiteboards: boards and the notes on them (ADR 0065).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::whiteboard_arrangement as arranged;
use crate::whiteboard_trash::writable;
use crate::{Error, Workspace, embedded_attachments, note_tags, write_scope};

/// The permanent board every Workspace has. The ID is the same everywhere, so two
/// desktops converge on one Scratchpad.
pub const SCRATCHPAD_BOARD_ID: &str = "6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11";
/// The width of a new note, in canvas pixels.
pub const NOTE_WIDTH: i64 = 240;

/// Scratchpad keeps what you write or capture in three columns beside its sheet.
const COLUMNS: [i64; 3] = [84, 348, 612];
const COLUMNS_END: i64 = 868;
const GAP: i64 = 16;
/// The row under a note's text that names what was made from it.
const LINKS_HEIGHT: i64 = 28;
const TOP: i64 = 64;
/// A row is at least this tall, so short and long thoughts still line up.
const ROW: i64 = 112;
/// A named board's columns for what arrives without a place.
const BOARD_COLUMNS: [i64; 4] = [84, 348, 612, 876];
const WIDTHS: std::ops::RangeInclusive<i64> = 160..=560;
/// How far a note can lie from the origin. Every desktop can read such a place
/// from a sync file, and arranging around it never overflows.
const REACH: i64 = 1_000_000;
const COLORS: [&str; 6] = ["red", "orange", "yellow", "green", "teal", "purple"];
/// What a board's card can show: the top left of the board, and the start of each text.
const CARD_SPAN: (i64, i64) = (1100, 720);
const CARD_TEXT: usize = 200;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "whiteboards.create",
            requires: &[],
            apply: |transaction| {
                transaction.execute_batch(
                "CREATE TABLE boards (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, created_at TEXT NOT NULL);
                 CREATE TABLE notes (
                     id TEXT PRIMARY KEY NOT NULL,
                     board_id TEXT NOT NULL,
                     body TEXT NOT NULL,
                     x INTEGER NOT NULL,
                     y INTEGER NOT NULL,
                     width INTEGER NOT NULL,
                     color TEXT,
                     created_at TEXT NOT NULL
                 );
                 CREATE INDEX notes_board ON notes(board_id);
                 INSERT INTO boards (id, name, created_at)
                 VALUES ('6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11', 'Scratchpad', '2026-12-26T00:00:00.000Z');",
            )?;
                // After the seed: every desktop makes its own Scratchpad, so it is not a change.
                crate::sync::migrate_capture(transaction)
            },
            tables: &[
                Table::omitted("boards", "export of Whiteboards comes later", Moves),
                Table::omitted("notes", "export of Whiteboards comes later", Moves),
            ],
        },
        // Both are flags, not deletions: sync carries records, never their removal.
        Migration {
            id: "whiteboards.hide",
            requires: &["whiteboards.create"],
            apply: |transaction| {
                Ok(transaction.execute_batch(
                    "ALTER TABLE boards ADD COLUMN trashed INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE notes ADD COLUMN withdrawn INTEGER NOT NULL DEFAULT 0;",
                )?)
            },
            tables: &[],
        },
        // A ticket or Document made from a note; the link is the note's to sync.
        Migration {
            id: "whiteboards.links",
            requires: &["whiteboards.create"],
            apply: |transaction| {
                transaction.execute_batch(
                    "CREATE TABLE note_links (
                         note_id TEXT NOT NULL,
                         kind TEXT NOT NULL,
                         record_id TEXT NOT NULL,
                         PRIMARY KEY (note_id, kind, record_id)
                     );",
                )?;
                crate::sync::capture::capture_table(
                    transaction,
                    "note_links",
                    crate::sync::RecordKind::Note,
                    "note_id",
                )
            },
            tables: &[Table::omitted(
                "note_links",
                "export of Whiteboards comes later",
                Moves,
            )],
        },
        // When a person last wrote or arranged a note, for its board's card. It is
        // this device's own, as a Document's is, so sync never compares it.
        Migration {
            id: "whiteboards.changed",
            requires: &["whiteboards.create"],
            apply: |transaction| {
                Ok(transaction.execute_batch("ALTER TABLE notes ADD COLUMN changed_at TEXT;")?)
            },
            tables: &[],
        },
        crate::whiteboard_trash::MIGRATION,
        // Sets and names are JSON arrays on the rows sync, backup and the change
        // token already carry (`whiteboard_arrangement`).
        Migration {
            id: "whiteboards.arrange",
            requires: &["whiteboards.create"],
            apply: |transaction| {
                Ok(transaction.execute_batch(
                    "ALTER TABLE notes ADD COLUMN group_id TEXT;
                 ALTER TABLE notes ADD COLUMN connects TEXT NOT NULL DEFAULT '[]';
                 ALTER TABLE boards ADD COLUMN groups TEXT NOT NULL DEFAULT '[]';",
                )?)
            },
            tables: &[],
        },
        // A board a move made, taken back with that move.
        Migration {
            id: "whiteboards.withdraw-board",
            requires: &["whiteboards.create"],
            apply: |transaction| {
                Ok(transaction.execute_batch(
                    "ALTER TABLE boards ADD COLUMN withdrawn INTEGER NOT NULL DEFAULT 0;",
                )?)
            },
            tables: &[],
        },
        // Who wrote a note that a person did not: its Harness, which syncs. The Chats
        // that wrote it stay on this device, as Chats do.
        Migration {
            id: "whiteboards.author",
            requires: &["whiteboards.create"],
            apply: |transaction| {
                Ok(transaction.execute_batch(
                    "ALTER TABLE notes ADD COLUMN author TEXT;
                 CREATE TABLE note_chat_origins (
                     note_id TEXT NOT NULL,
                     chat_id TEXT NOT NULL,
                     current INTEGER NOT NULL DEFAULT 1,
                     PRIMARY KEY (note_id, chat_id)
                 );",
                )?)
            },
            tables: &[Table::omitted(
                "note_chat_origins",
                "device-local Chats that wrote each note",
                Moves,
            )],
        },
    ],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A thought on a board. Position and width are canvas pixels; height follows the
/// text and is never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub board_id: String,
    /// Markdown. A picture is an Attachment embedded in it.
    pub body: String,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    #[serde(default)]
    pub color: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<Vec<String>>", optional))]
    pub tags: Vec<String>,
    /// The group of its board it is in.
    #[serde(default)]
    pub group: Option<String>,
    /// The notes on its board it points at.
    #[serde(default)]
    pub connects: Vec<String>,
    /// The Harness that wrote it, for a note taken from a Chat.
    #[serde(default)]
    pub author: Option<String>,
    /// The Chat it came from, when that Chat is on this device.
    #[serde(default)]
    pub chat_id: Option<String>,
}

/// The Chat a note's words came from, and who wrote them there.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteSource {
    pub author: String,
    pub chat_id: String,
}

/// Where a new note goes.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Place {
    /// Where the person put it.
    At { x: i64, y: i64 },
    /// The next free place: beside the note added before it (`after`), within the
    /// columns a view `view_width` canvas pixels wide can show. Scratchpad keeps
    /// its own rule.
    Free {
        after: Option<String>,
        view_width: Option<i64>,
    },
}

/// A note to put on a board.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewNote {
    pub body: String,
    pub place: Place,
    /// The tags the person chose while writing it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<Vec<String>>", optional))]
    pub tags: Vec<String>,
    #[serde(default)]
    pub from: Option<NoteSource>,
    /// The note this one rewrites: its tags carry over as they are.
    #[serde(default)]
    pub copy_of: Option<String>,
}

/// What changes on one note; an absent field stays.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoteChange {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The text the change was made from. If the note no longer says it, nothing changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i64>,
    /// Kept between 160 and 560.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    /// A tag tint's name; empty takes the color off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// A group of its board to be in; empty takes it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Who the text is by, as it was: Undo and Restore give an earlier text back
    /// with its name. A person's new text otherwise takes the name off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<NoteMark>,
    /// For the person's own editor: if an agent rewrote the note meanwhile, this
    /// text takes its place and the agent's goes beside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_mine: bool,
}

/// Who wrote a note's text: nobody named means the person.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteMark {
    pub author: Option<String>,
    pub chat_id: Option<String>,
}

/// An agent making a write, with the Chat it runs in when there is one.
pub(crate) struct Writer {
    pub harness: String,
    pub chat_id: Option<String>,
}

/// The agent behind a write on this connection: a command run in a Chat.
pub(crate) fn chat_writer(c: &Connection) -> Result<Option<Writer>, Error> {
    let Some((harness, ..)) = crate::chats::origin_chat(c)? else {
        return Ok(None);
    };
    Ok(Some(Writer {
        harness,
        chat_id: crate::chats::writer_chat(c)?,
    }))
}

/// A named board as its card in the gallery shows it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct BoardPreview {
    pub board: Board,
    /// Every note on the board.
    pub count: i64,
    /// The last time a note was written or arranged here, or the board was made.
    pub changed_at: String,
    /// The top left corner of everything on the board, and its width.
    pub left: i64,
    pub top: i64,
    pub width: i64,
    /// The notes the card has room for.
    pub notes: Vec<PreviewNote>,
}

/// A note on a board's card: its place and the start of its text.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct PreviewNote {
    pub id: String,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub color: Option<String>,
    /// At most 200 characters of its Markdown, without pictures.
    pub text: String,
    /// The first picture's link.
    pub picture: Option<String>,
    /// Its chips make the note taller on the card too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<Vec<String>>", optional))]
    pub tags: Vec<String>,
    pub group: Option<String>,
    pub connects: Vec<String>,
}

/// The first picture and the start of the text of a note's Markdown.
fn excerpt(body: &str) -> (Option<String>, String) {
    let mut picture = None;
    let mut text = String::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("![") && trimmed.ends_with(')') {
            picture = picture.or_else(|| {
                let (_, uri) = trimmed.rsplit_once("](")?;
                Some(uri.trim_end_matches(')').to_owned())
            });
        } else if !(trimmed.is_empty() && text.is_empty()) {
            text.push_str(line);
            text.push('\n');
        }
    }
    let text = text.chars().take(CARD_TEXT).collect::<String>();
    (picture, text.trim_end().to_owned())
}

/// A named board's next free place in reading order, never on top of a note.
fn spot(
    taken: &[Bounds],
    (width, height): (i64, i64),
    near: Option<(i64, i64)>,
    view_width: Option<i64>,
) -> (i64, i64) {
    // The first column always counts; the others only when they are in view.
    let mut columns = [0_i64; BOARD_COLUMNS.len()];
    let mut column_count = 0usize;
    for (index, x) in BOARD_COLUMNS.into_iter().enumerate() {
        let fits = view_width.is_none_or(|view| x + NOTE_WIDTH + 12 <= view);
        if index == 0 || fits {
            columns[column_count] = x;
            column_count += 1;
        }
    }
    let allowed = &columns[..column_count];
    if let Some((after_x, y)) = near
        && let Some(&x) = allowed
            .iter()
            .find(|&&x| x > after_x && !taken.iter().any(|b| b.covers(x, y, width, height)))
    {
        return (x, y);
    }
    let start_y = near.map_or(TOP, |(_, y)| y);
    let mut best: Option<(i64, i64)> = None;
    let mut intervals = Vec::new();
    for &x in allowed {
        intervals.clear();
        for b in taken {
            if x < b.x + b.width + GAP && x + width + GAP > b.x {
                let hi = b.y + b.height + GAP;
                if hi > start_y {
                    intervals.push((b.y - height - GAP + 1, hi));
                }
            }
        }
        intervals.sort_unstable_by_key(|&(lo, _)| lo);
        let mut y = start_y;
        for &(lo, hi) in &intervals {
            if lo > y {
                break;
            }
            if hi > y {
                // Signed-safe ceiling toward +inf onto the `start_y + 8*k` grid.
                y = start_y + (hi - start_y + 7).div_euclid(8) * 8;
            }
        }
        if best.is_none_or(|(_, best_y)| y < best_y) {
            best = Some((x, y));
            if y == start_y {
                break;
            }
        }
    }
    best.unwrap_or((BOARD_COLUMNS[0], start_y))
}

/// A note's own columns; [`note_columns`] adds the rest.
const NOTE_COLUMNS: &str = "id, board_id, body, x, y, width, color, created_at, author,
    (SELECT chat_id FROM note_chat_origins o WHERE o.note_id = notes.id AND o.current)";

/// Every column [`note_from_row`] reads: the note's, its group and connectors, its tags.
pub(crate) fn note_columns() -> String {
    format!(
        "{NOTE_COLUMNS}, {}, {}",
        arranged::COLUMNS,
        note_tags::COLUMN
    )
}

fn note_select(filter: &str) -> String {
    format!("SELECT {} FROM notes {filter}", note_columns())
}

/// The connectors, in one order whichever desktop drew them first.
fn connects(row: &Row<'_>, index: usize) -> rusqlite::Result<Vec<String>> {
    let mut ids: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(index)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                error.into(),
            )
        })?;
    ids.sort();
    Ok(ids)
}

pub(crate) fn note_from_row(row: &Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get(0)?,
        board_id: row.get(1)?,
        body: row.get(2)?,
        x: row.get(3)?,
        y: row.get(4)?,
        width: row.get(5)?,
        color: row.get(6)?,
        created_at: row.get(7)?,
        author: row.get(8)?,
        chat_id: row.get(9)?,
        group: row.get(10)?,
        connects: connects(row, 11)?,
        tags: note_tags::from_column(row.get(12)?),
    })
}

/// Mark a note's text as an agent's, with the Chat it came from when there is one.
pub(crate) fn attribute(
    c: &Connection,
    id: &str,
    author: &str,
    chat_id: Option<&str>,
) -> Result<(), Error> {
    set_mark(c, id, Some(author), chat_id)
}

fn set_mark(
    c: &Connection,
    id: &str,
    author: Option<&str>,
    chat_id: Option<&str>,
) -> Result<(), Error> {
    c.prepare_cached("UPDATE notes SET author = ?2 WHERE id = ?1")?
        .execute(params![id, author])?;
    // The Chat named is the one that wrote this text: without one, none did.
    // Those that wrote it before stay, for the note's menu.
    c.prepare_cached("UPDATE note_chat_origins SET current = 0 WHERE note_id = ?1")?
        .execute([id])?;
    if let Some(chat_id) = chat_id {
        c.prepare_cached(
            "INSERT INTO note_chat_origins (note_id, chat_id) VALUES (?1, ?2)
             ON CONFLICT(note_id, chat_id) DO UPDATE SET current = 1",
        )?
        .execute(params![id, chat_id])?;
    }
    Ok(())
}

/// What an agent did to a note, kept for its Chat's receipt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum NoteWrite {
    Added {
        board_id: String,
        id: String,
        beside: bool,
    },
    Rewrote {
        board_id: String,
        id: String,
        before: String,
        after: String,
        mark: NoteMark,
    },
}

/// `body` as a new note next to `note`, joined to it by a line. A retry finds the
/// one it made. `chat_id` is the Chat whose receipt says so.
fn put_beside(
    tx: &Connection,
    note: &Note,
    body: &str,
    mark: &NoteMark,
    chat_id: Option<&str>,
) -> Result<Note, Error> {
    for id in &note.connects {
        match read_note(tx, id) {
            Ok(made) if made.body == body && made.author == mark.author => return Ok(made),
            Ok(_) | Err(Error::NoteNotFound(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let (taken, _) = board_taken_bounds(tx, &note.board_id, None)?;
    let height =
        estimated_height(body, NOTE_WIDTH) + foot_height(&note.tags, mark.author.is_some());
    let (x, y) = spot(&taken, (NOTE_WIDTH, height), Some((note.x, note.y)), None);
    let made = insert(
        tx,
        &note.board_id,
        body,
        (x, y, NOTE_WIDTH),
        None,
        (&note.tags, Some(&note.id)),
    )?;
    set_mark(
        tx,
        &made.id,
        mark.author.as_deref(),
        mark.chat_id.as_deref(),
    )?;
    crate::whiteboard_arrangement::set_connector(tx, &note.id, &made.id, true)?;
    if let Some(chat_id) = chat_id {
        crate::chats::record_note_write(
            tx,
            chat_id,
            &NoteWrite::Added {
                board_id: note.board_id.clone(),
                id: made.id.clone(),
                beside: true,
            },
        )?;
    }
    read_note(tx, &made.id)
}

pub(crate) fn read_note(c: &Connection, id: &str) -> Result<Note, Error> {
    c.prepare_cached(&note_select(
        "WHERE id = ?1 AND NOT withdrawn AND trashed_at IS NULL",
    ))?
    .query_row([id], note_from_row)
    .optional()?
    .ok_or_else(|| Error::NoteNotFound(id.to_owned()))
}

fn parse_board_groups(groups: &str) -> Result<HashSet<String>, Error> {
    if groups == "[]" {
        return Ok(HashSet::new());
    }
    let items: Vec<String> =
        serde_json::from_str(groups).map_err(|error| Error::SyncFile(error.to_string()))?;
    Ok(items
        .into_iter()
        .filter_map(|item| item.split_once(' ').map(|(id, _)| id.to_owned()))
        .collect())
}

fn read_board_groups_map(
    c: &Connection,
    board_ids: &[&str],
) -> Result<HashMap<String, HashSet<String>>, Error> {
    let mut map = HashMap::new();
    if board_ids.is_empty() {
        return Ok(map);
    }
    let ids_json = serde_json::to_string(board_ids)?;
    let mut stmt = c.prepare_cached(
        "SELECT id, groups FROM boards
         WHERE id IN (SELECT DISTINCT value FROM json_each(?1)) AND groups != '[]'",
    )?;
    let mut rows = stmt.query([&ids_json])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let groups: String = row.get(1)?;
        map.insert(id, parse_board_groups(&groups)?);
    }
    Ok(map)
}

fn read_active_note_boards(c: &Connection, ids: &[&str]) -> Result<HashMap<String, String>, Error> {
    let mut map = HashMap::new();
    if ids.is_empty() {
        return Ok(map);
    }
    let ids_json = serde_json::to_string(ids)?;
    let mut stmt = c.prepare_cached(
        "SELECT id, board_id FROM notes
         WHERE id IN (SELECT DISTINCT value FROM json_each(?1))
           AND NOT withdrawn AND trashed_at IS NULL",
    )?;
    let mut rows = stmt.query([&ids_json])?;
    while let Some(row) = rows.next()? {
        map.insert(row.get(0)?, row.get(1)?);
    }
    Ok(map)
}

fn read_notes_by_ids(c: &Connection, ids: &[&str]) -> Result<HashMap<String, Note>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut seen = HashSet::with_capacity(ids.len());
    let unique: Vec<&str> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
    let ids_json = serde_json::to_string(&unique)?;
    let mut statement = c.prepare_cached(
        "SELECT id, board_id, body, x, y, width, color, created_at, author, group_id, connects
         FROM notes
         WHERE id IN (SELECT value FROM json_each(?1))
           AND NOT withdrawn AND trashed_at IS NULL",
    )?;
    let mut raw_notes: Vec<(Note, Option<String>, Vec<String>)> = statement
        .query_map([&ids_json], |row| {
            let raw_connects: String = row.get(10)?;
            let parsed_connects: Vec<String> = if raw_connects == "[]" {
                Vec::new()
            } else {
                serde_json::from_str(&raw_connects).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        10,
                        rusqlite::types::Type::Text,
                        error.into(),
                    )
                })?
            };
            Ok((
                Note {
                    id: row.get(0)?,
                    board_id: row.get(1)?,
                    body: row.get(2)?,
                    x: row.get(3)?,
                    y: row.get(4)?,
                    width: row.get(5)?,
                    color: row.get(6)?,
                    created_at: row.get(7)?,
                    author: row.get(8)?,
                    chat_id: None,
                    group: None,
                    connects: Vec::new(),
                    tags: Vec::new(),
                },
                row.get(9)?,
                parsed_connects,
            ))
        })?
        .collect::<Result<_, _>>()?;
    drop(statement);
    if raw_notes.is_empty() {
        return Ok(HashMap::new());
    }
    let group_boards: Vec<&str> = raw_notes
        .iter()
        .filter(|(_, group_id, _)| group_id.is_some())
        .map(|(note, _, _)| note.board_id.as_str())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let valid_groups = read_board_groups_map(c, &group_boards)?;
    let connect_targets: Vec<&str> = raw_notes
        .iter()
        .flat_map(|(_, _, connects)| connects.iter().map(String::as_str))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let active_targets = read_active_note_boards(c, &connect_targets)?;
    let found_ids_json = serde_json::to_string(
        &raw_notes
            .iter()
            .map(|(note, _, _)| note.id.as_str())
            .collect::<Vec<_>>(),
    )?;
    let mut tags_by_note = HashMap::<String, Vec<String>>::new();
    {
        let mut tag_stmt = c.prepare_cached(
            "SELECT nt.note_id, nt.tag_name
             FROM json_each(?1) j
             JOIN note_tags nt ON nt.note_id = j.value
             ORDER BY nt.rowid",
        )?;
        let mut rows = tag_stmt.query([&found_ids_json])?;
        while let Some(row) = rows.next()? {
            tags_by_note
                .entry(row.get(0)?)
                .or_default()
                .push(row.get(1)?);
        }
    }
    let mut chat_by_note = HashMap::<String, String>::new();
    {
        let mut chat_stmt = c.prepare_cached(
            "SELECT o.note_id, o.chat_id
             FROM json_each(?1) j
             JOIN note_chat_origins o ON o.note_id = j.value
             WHERE o.current",
        )?;
        let mut rows = chat_stmt.query([&found_ids_json])?;
        while let Some(row) = rows.next()? {
            chat_by_note.entry(row.get(0)?).or_insert(row.get(1)?);
        }
    }
    let mut notes = HashMap::with_capacity(raw_notes.len());
    for (mut note, group_id, mut raw_connects) in raw_notes.drain(..) {
        if let Some(group_id) = group_id
            && valid_groups
                .get(&note.board_id)
                .is_some_and(|groups| groups.contains(&group_id))
        {
            note.group = Some(group_id);
        }
        if !raw_connects.is_empty() {
            raw_connects.retain(|target| {
                active_targets
                    .get(target)
                    .is_some_and(|board| board == &note.board_id)
            });
            raw_connects.sort();
            note.connects = raw_connects;
        }
        if let Some(tags) = tags_by_note.remove(&note.id) {
            note.tags = tags;
        }
        note.chat_id = chat_by_note.remove(&note.id);
        notes.insert(note.id.clone(), note);
    }
    Ok(notes)
}

fn read_notes(c: &Connection, board_id: &str) -> Result<Vec<Note>, Error> {
    let mut statement = c.prepare_cached(
        "SELECT id, board_id, body, x, y, width, color, created_at, author, group_id, connects
         FROM notes
         WHERE board_id = ?1 AND NOT withdrawn AND trashed_at IS NULL
         ORDER BY created_at, rowid",
    )?;
    let mut raw_notes: Vec<(Note, Option<String>, String)> = statement
        .query_map([board_id], |row| {
            Ok((
                Note {
                    id: row.get(0)?,
                    board_id: row.get(1)?,
                    body: row.get(2)?,
                    x: row.get(3)?,
                    y: row.get(4)?,
                    width: row.get(5)?,
                    color: row.get(6)?,
                    created_at: row.get(7)?,
                    author: row.get(8)?,
                    chat_id: None,
                    group: None,
                    connects: Vec::new(),
                    tags: Vec::new(),
                },
                row.get(9)?,
                row.get(10)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    drop(statement);
    if raw_notes.is_empty() {
        return Ok(Vec::new());
    }
    let has_any_group = raw_notes.iter().any(|(_, group_id, _)| group_id.is_some());
    let valid_groups = if has_any_group {
        arranged::board_group_ids(c, board_id)?
    } else {
        std::collections::HashSet::new()
    };
    let has_any_connects = raw_notes.iter().any(|(_, _, connects)| connects != "[]");
    let active_ids: std::collections::HashSet<String> = if has_any_connects {
        raw_notes
            .iter()
            .map(|(note, _, _)| note.id.clone())
            .collect()
    } else {
        std::collections::HashSet::new()
    };
    let mut tags_by_note = std::collections::HashMap::<String, Vec<String>>::new();
    {
        let mut tag_stmt = c.prepare_cached(
            "SELECT nt.note_id, nt.tag_name
             FROM notes n
             JOIN note_tags nt ON nt.note_id = n.id
             WHERE n.board_id = ?1 AND NOT n.withdrawn AND n.trashed_at IS NULL
             ORDER BY nt.rowid",
        )?;
        let mut rows = tag_stmt.query([board_id])?;
        while let Some(row) = rows.next()? {
            tags_by_note
                .entry(row.get(0)?)
                .or_default()
                .push(row.get(1)?);
        }
    }
    let mut chat_by_note = std::collections::HashMap::<String, String>::new();
    {
        let mut chat_stmt = c.prepare_cached(
            "SELECT o.note_id, o.chat_id
             FROM notes n
             JOIN note_chat_origins o ON o.note_id = n.id
             WHERE n.board_id = ?1 AND NOT n.withdrawn AND n.trashed_at IS NULL AND o.current",
        )?;
        let mut rows = chat_stmt.query([board_id])?;
        while let Some(row) = rows.next()? {
            chat_by_note.entry(row.get(0)?).or_insert(row.get(1)?);
        }
    }
    let mut notes = Vec::with_capacity(raw_notes.len());
    for (mut note, group_id, raw_connects) in raw_notes.drain(..) {
        if let Some(group_id) = group_id
            && valid_groups.contains(&group_id)
        {
            note.group = Some(group_id);
        }
        if raw_connects != "[]" {
            let mut ids: Vec<String> = serde_json::from_str(&raw_connects)?;
            ids.retain(|id| active_ids.contains(id));
            ids.sort();
            note.connects = ids;
        }
        if let Some(tags) = tags_by_note.remove(&note.id) {
            note.tags = tags;
        }
        note.chat_id = chat_by_note.remove(&note.id);
        notes.push(note);
    }
    Ok(notes)
}

type TakenBounds = (Vec<Bounds>, Option<(i64, i64)>);

/// What already lies on a board: its notes (with the footer row for tags, agent name or
/// links) and its groups' boxes, plus the optional `(x, y)` of `near_id`.
fn board_taken_bounds(
    c: &Connection,
    board_id: &str,
    near_id: Option<&str>,
) -> Result<TakenBounds, Error> {
    let mut statement = c.prepare_cached(
        "SELECT n.id, n.body, n.x, n.y, n.width,
                n.author IS NOT NULL
                    OR EXISTS(SELECT 1 FROM note_tags nt WHERE nt.note_id = n.id),
                EXISTS(SELECT 1 FROM note_links nl WHERE nl.note_id = n.id),
                n.group_id
         FROM notes n
         WHERE n.board_id = ?1 AND NOT n.withdrawn AND n.trashed_at IS NULL",
    )?;
    let mut taken = Vec::new();
    let mut grouped: Vec<(String, Bounds)> = Vec::new();
    let mut near = None;
    let mut rows = statement.query([board_id])?;
    while let Some(row) = rows.next()? {
        let x: i64 = row.get(2)?;
        let y: i64 = row.get(3)?;
        if let Some(wanted) = near_id {
            let id = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            if id == wanted {
                near = Some((x, y));
            }
        }
        let body = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
        let width: i64 = row.get(4)?;
        let has_footer: bool = row.get(5)?;
        let has_link: bool = row.get(6)?;
        let base = Bounds {
            x,
            y,
            width,
            height: estimated_height(body, width) + if has_footer { 28 } else { 0 },
        };
        let mut note_bounds = base;
        // Chips, the name and links share one row.
        if has_link && !has_footer {
            note_bounds.height += LINKS_HEIGHT;
        }
        taken.push(note_bounds);
        if let Some(group_id) = row.get::<_, Option<String>>(7)? {
            grouped.push((group_id, base));
        }
    }
    drop(rows);
    drop(statement);
    if !grouped.is_empty() {
        let valid_groups = arranged::board_group_ids(c, board_id)?;
        if !valid_groups.is_empty() {
            let mut groups = std::collections::BTreeMap::<&str, (i64, i64, i64, i64)>::new();
            for (group_id, b) in &grouped {
                if !valid_groups.contains(group_id.as_str()) {
                    continue;
                }
                let (right, bottom) = (b.x + b.width, b.y + b.height);
                let all = groups
                    .entry(group_id.as_str())
                    .or_insert((b.x, b.y, right, bottom));
                *all = (
                    all.0.min(b.x),
                    all.1.min(b.y),
                    all.2.max(right),
                    all.3.max(bottom),
                );
            }
            taken.extend(
                groups
                    .into_values()
                    .map(|(left, top, right, bottom)| Bounds {
                        x: left - 8,
                        y: top - 44,
                        width: right - left + 16,
                        height: bottom - top + 52,
                    }),
            );
        }
    }
    Ok((taken, near))
}

/// Where a note lies, with the height the core estimates for it.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
}

impl Bounds {
    fn of(note: &Note) -> Self {
        Self {
            x: note.x,
            y: note.y,
            width: note.width,
            height: estimated_height(&note.body, note.width)
                + foot_height(&note.tags, note.author.is_some()),
        }
    }

    /// Whether a note of this size at (x, y) would come within the gap of this one.
    fn covers(&self, x: i64, y: i64, width: i64, height: i64) -> bool {
        x < self.x + self.width + GAP
            && x + width + GAP > self.x
            && y < self.y + self.height + GAP
            && y + height + GAP > self.y
    }
}

/// The card's one footer, holding tag chips and the agent's name, and the space
/// above it.
fn foot_height(tags: &[String], named: bool) -> i64 {
    if tags.is_empty() && !named { 0 } else { 28 }
}

/// The height of a note as the desktop draws it, estimated without drawing it:
/// Quick Capture saves while no board is on screen. 12px of padding above and
/// below, 20px a line and 150px a picture. Lines wrap a little earlier than the
/// font does, so the estimate is rarely short, and a new row never overlaps.
fn estimated_height(body: &str, width: i64) -> i64 {
    // Widths are in tenths of an ordinary 7.2px character.
    let per_line = ((width - 28) * 100 / 72).max(10);
    let (mut lines, mut written, mut pictures) = (0, 0, 0);
    let mut fenced = false;
    for raw in body.lines() {
        let line = raw.trim();
        pictures += line.matches("![").count() as i64;
        if line.starts_with("![") && line.ends_with(')') {
            continue;
        }
        fenced ^= line.starts_with("```") || line.starts_with("~~~");
        // Code keeps its blank lines; elsewhere they only part the blocks.
        if line.is_empty() && !fenced {
            continue;
        }
        written += 1;
        // Lists, quotes and indents leave less room, and a table cell has only
        // its share of the card.
        let indent = (raw.len() - raw.trim_start().len()) as i64;
        let marked = line.starts_with(['-', '*', '+', '>'])
            || line.starts_with(|c: char| c.is_ascii_digit());
        let per_line = if line.starts_with('|') {
            (per_line / (line.matches('|').count() as i64 - 1).max(1)).max(1)
        } else {
            (per_line - 10 * indent - if marked { 25 } else { 0 }).max(10)
        };
        let mut used = 0;
        lines += 1;
        for word in line.split_whitespace() {
            let size: i64 = word.chars().map(tenths).sum();
            if used > 0 && used + 10 + size <= per_line {
                used += 10 + size;
                continue;
            }
            if used > 0 {
                lines += 1;
            }
            lines += (size - 1).max(0) / per_line;
            used = (size - 1).max(0) % per_line + 1;
        }
    }
    if lines == 0 && pictures > 0 {
        return pictures * 150;
    }
    // 8px parts one written line from the next.
    24 + 20 * lines + 8 * (written - 1).max(0) + 150 * pictures
}

fn tenths(character: char) -> i64 {
    match character {
        'M' | 'W' | 'm' | 'w' | '@' => 14,
        // East Asian text and emoji are about twice as wide.
        '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' => 20,
        '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FF60}' | '\u{1F300}'..='\u{1FAFF}' => 20,
        c if c.is_uppercase() => 12,
        _ => 10,
    }
}

/// Scratchpad's place for a new note of `height`: the first free column of the top
/// row, then a new row above it. Notes already there never move, and notes a
/// person dragged away from the three columns don't count.
fn on_top(taken: &[Bounds], height: i64) -> (i64, i64) {
    let in_columns = |b: &&Bounds| b.x < COLUMNS_END && b.x + b.width > COLUMNS[0] - GAP;
    let Some(top) = taken.iter().filter(in_columns).map(|b| b.y).min() else {
        return (COLUMNS[0], TOP);
    };
    let free = |x: i64| !taken.iter().any(|b| b.covers(x, top, NOTE_WIDTH, height));
    match COLUMNS.into_iter().find(|x| free(*x)) {
        Some(x) => (x, top),
        // Rounded up to the 8px grid.
        None => (COLUMNS[0], top - ROW.max((height + GAP + 7) / 8 * 8)),
    }
}

impl Workspace {
    /// Every board, Scratchpad first, then by age.
    pub fn boards(&self) -> Result<Vec<Board>, Error> {
        let mut statement = self.connection.prepare_cached(
            // A board taken back shows again if a note reached it meanwhile.
            "SELECT id, name, created_at FROM boards
             WHERE NOT trashed AND (NOT withdrawn OR EXISTS(
                 SELECT 1 FROM notes n WHERE n.board_id = boards.id AND NOT n.withdrawn))
             ORDER BY id != ?1, created_at, id",
        )?;
        Ok(statement
            .query_map([SCRATCHPAD_BOARD_ID], |row| {
                Ok(Board {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// The notes of one board, oldest first.
    pub fn board_notes(&self, board_id: &str) -> Result<Vec<Note>, Error> {
        read_notes(&self.connection, board_id)
    }

    /// One note, wherever it lies: how a link to it finds its board.
    pub fn show_note(&self, id: &str) -> Result<Note, Error> {
        read_note(&self.connection, id)
    }

    /// Rename a named board. Scratchpad is permanent and keeps its name.
    pub fn rename_board(&mut self, id: &str, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyTitle);
        }
        self.change_board(id, "name", name)
    }

    fn change_board(
        &mut self,
        id: &str,
        column: &'static str,
        value: impl rusqlite::ToSql,
    ) -> Result<(), Error> {
        if id == SCRATCHPAD_BOARD_ID {
            return Err(Error::ScratchpadPermanent);
        }
        write_scope::run(&self.connection, |tx| {
            let changed = tx.execute(
                &format!("UPDATE boards SET {column} = ?2 WHERE id = ?1"),
                params![id, value],
            )?;
            if changed == 0 {
                return Err(Error::BoardNotFound(id.to_owned()));
            }
            Ok(())
        })
    }

    /// Take a note back off its board, or put it back, as Undo and Redo do. It is
    /// not Trash, and nothing is deleted: the text and its pictures stay. `was` is
    /// the text being taken back: a note that says something else by now stays.
    pub fn set_note_withdrawn(
        &mut self,
        id: &str,
        withdrawn: bool,
        was: Option<&str>,
    ) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            if let Some(was) = was
                && withdrawn
                && read_note(tx, id).is_ok_and(|note| note.body != was.trim_end())
            {
                return Err(Error::NoteChanged);
            }
            let changed = tx.execute(
                "UPDATE notes SET withdrawn = ?2 WHERE id = ?1",
                params![id, withdrawn],
            )?;
            if changed == 0 {
                return Err(Error::NoteNotFound(id.to_owned()));
            }
            Ok(())
        })
    }

    /// Put a new note on Scratchpad. It needs only text or a picture.
    pub fn create_note(&mut self, body: &str) -> Result<Note, Error> {
        self.create_note_tagged(body, Vec::new())
    }

    /// [`Self::create_note`], with the tags chosen while writing it.
    pub fn create_note_tagged(&mut self, body: &str, tags: Vec<String>) -> Result<Note, Error> {
        self.add_note(
            SCRATCHPAD_BOARD_ID,
            NewNote {
                body: body.to_owned(),
                place: Place::Free {
                    after: None,
                    view_width: None,
                },
                tags,
                from: None,
                copy_of: None,
            },
        )
    }

    /// Put a new note on a board. No note already there moves.
    pub fn add_note(&mut self, board_id: &str, note: NewNote) -> Result<Note, Error> {
        let body = written(&note.body)?;
        write_scope::run(&self.connection, |tx| {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM boards WHERE id = ?1 AND NOT trashed)",
                [board_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::BoardNotFound(board_id.to_owned()));
            }
            let (x, y) = match &note.place {
                Place::At { x, y } => (*x, *y),
                Place::Free { after, view_width } => {
                    let near_id = (board_id != SCRATCHPAD_BOARD_ID)
                        .then_some(after.as_deref())
                        .flatten();
                    let (taken, near) = board_taken_bounds(tx, board_id, near_id)?;
                    // Named below: by the Chat it came from, or the Chat running this.
                    let named = note.from.is_some() || chat_writer(tx)?.is_some();
                    let height =
                        estimated_height(body, NOTE_WIDTH) + foot_height(&note.tags, named);
                    if board_id == SCRATCHPAD_BOARD_ID {
                        on_top(&taken, height)
                    } else {
                        spot(&taken, (NOTE_WIDTH, height), near, *view_width)
                    }
                }
            };
            let added = insert(
                tx,
                board_id,
                body,
                (x, y, NOTE_WIDTH),
                None,
                (&note.tags, note.copy_of.as_deref()),
            )?;
            match &note.from {
                Some(from) => attribute(tx, &added.id, &from.author, Some(&from.chat_id))?,
                // A command run in a Chat is its agent's, whatever it says.
                None => {
                    let Some(writer) = chat_writer(tx)? else {
                        return Ok(added);
                    };
                    attribute(tx, &added.id, &writer.harness, writer.chat_id.as_deref())?;
                    if let Some(chat_id) = &writer.chat_id {
                        crate::chats::record_note_write(
                            tx,
                            chat_id,
                            &NoteWrite::Added {
                                board_id: added.board_id.clone(),
                                id: added.id.clone(),
                                beside: false,
                            },
                        )?;
                    }
                }
            }
            read_note(tx, &added.id)
        })
    }

    /// Change the text, place, width or color of notes, all or none. A note put
    /// beside another follows it in what comes back.
    pub fn change_notes(&mut self, changes: Vec<NoteChange>) -> Result<Vec<Note>, Error> {
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        write_scope::run(&self.connection, |tx| {
            let writer = chat_writer(tx)?;
            let ids: Vec<&str> = changes.iter().map(|change| change.id.as_str()).collect();
            let mut loaded = read_notes_by_ids(tx, &ids)?;
            let group_boards: Vec<&str> = changes
                .iter()
                .filter(|change| change.group.is_some())
                .filter_map(|change| loaded.get(&change.id).map(|note| note.board_id.as_str()))
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let valid_groups = read_board_groups_map(tx, &group_boards)?;
            let empty_groups = HashSet::new();
            let has_duplicate_ids = loaded.len() < changes.len();
            let mut writable_boards = HashSet::new();
            let mut notes = Vec::with_capacity(changes.len());
            for change in &changes {
                let note = loaded
                    .remove(&change.id)
                    .ok_or_else(|| Error::NoteNotFound(change.id.clone()))?;
                if !writable_boards.contains(&note.board_id) {
                    writable(tx, &note.board_id)?;
                    writable_boards.insert(note.board_id.clone());
                }
                let board_groups = change
                    .group
                    .as_ref()
                    .map(|_| valid_groups.get(&note.board_id).unwrap_or(&empty_groups));
                let changed = apply_loaded(tx, note, change, writer.as_ref(), board_groups)?;
                if has_duplicate_ids {
                    loaded.insert(changed.note.id.clone(), changed.note.clone());
                }
                notes.push(changed.note);
                notes.extend(changed.beside);
            }
            Ok(notes)
        })
    }

    /// Copy notes, each a little below and right of its original.
    pub fn duplicate_notes(&mut self, ids: &[String]) -> Result<Vec<Note>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        write_scope::run(&self.connection, |tx| {
            let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            let loaded = read_notes_by_ids(tx, &id_refs)?;
            let mut writable_boards = HashSet::new();
            let mut copies = Vec::with_capacity(ids.len());
            for id in ids {
                let note = loaded
                    .get(id)
                    .ok_or_else(|| Error::NoteNotFound(id.clone()))?;
                if !writable_boards.contains(&note.board_id) {
                    writable(tx, &note.board_id)?;
                    writable_boards.insert(note.board_id.clone());
                }
                let new_id = Uuid::new_v4().to_string();
                let x = (note.x + 20).clamp(-REACH, REACH);
                let y = (note.y + 20).clamp(-REACH, REACH);
                let created_at: String = tx
                    .prepare_cached(
                        "INSERT INTO notes (id, board_id, body, x, y, width, color, author, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, strftime('%Y-%m-%dT%H:%M:%fZ','now'))
                         RETURNING created_at",
                    )?
                    .query_row(
                        params![
                            new_id,
                            note.board_id,
                            note.body,
                            x,
                            y,
                            note.width,
                            note.color,
                            note.author
                        ],
                        |row| row.get(0),
                    )?;
                if note.body.contains("ticketd") || note.body.contains('&') {
                    embedded_attachments::index(tx, &new_id, &note.body)?;
                }
                if !note.tags.is_empty() {
                    let mut insert_tag = tx.prepare_cached(
                        "INSERT OR IGNORE INTO note_tags (note_id, tag_name) VALUES (?1, ?2)",
                    )?;
                    for tag in &note.tags {
                        insert_tag.execute(params![new_id, tag])?;
                    }
                }
                let chat_id = if note.author.is_some() {
                    if let Some(chat_id) = &note.chat_id {
                        tx.prepare_cached(
                            "INSERT INTO note_chat_origins (note_id, chat_id) VALUES (?1, ?2)
                             ON CONFLICT(note_id, chat_id) DO UPDATE SET current = 1",
                        )?
                        .execute(params![new_id, chat_id])?;
                    }
                    note.chat_id.clone()
                } else {
                    None
                };
                copies.push(Note {
                    id: new_id,
                    board_id: note.board_id.clone(),
                    body: note.body.clone(),
                    x,
                    y,
                    width: note.width,
                    color: note.color.clone(),
                    created_at,
                    tags: note.tags.clone(),
                    group: None,
                    connects: Vec::new(),
                    author: note.author.clone(),
                    chat_id,
                });
            }
            Ok(copies)
        })
    }

    /// Every named board with what its card shows, without the notes' full text.
    pub fn board_previews(&self) -> Result<Vec<BoardPreview>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let named: Vec<Board> = {
                let mut statement = tx.prepare_cached(
                    "SELECT id, name, created_at FROM boards
                     WHERE NOT trashed AND id != ?1 AND (NOT withdrawn OR EXISTS(
                         SELECT 1 FROM notes n WHERE n.board_id = boards.id AND NOT n.withdrawn))
                     ORDER BY created_at, id",
                )?;
                statement
                    .query_map([SCRATCHPAD_BOARD_ID], |row| {
                        Ok(Board {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            created_at: row.get(2)?,
                        })
                    })?
                    .collect::<Result<_, _>>()?
            };
            if named.is_empty() {
                return Ok(Vec::new());
            }
            let ids_json = serde_json::to_string(
                &named
                    .iter()
                    .map(|board| board.id.as_str())
                    .collect::<Vec<_>>(),
            )?;
            let mut totals_by_board: HashMap<String, (i64, i64, i64, i64, Option<String>)> =
                HashMap::with_capacity(named.len());
            {
                let mut totals_stmt = tx.prepare_cached(
                    "SELECT board_id, COUNT(*), COALESCE(MIN(x), 0), COALESCE(MIN(y), 0),
                            COALESCE(MAX(x + width), 0), MAX(COALESCE(changed_at, created_at))
                       FROM notes
                      WHERE board_id IN (SELECT value FROM json_each(?1))
                        AND NOT withdrawn AND trashed_at IS NULL
                      GROUP BY board_id",
                )?;
                let mut total_rows = totals_stmt.query([&ids_json])?;
                while let Some(row) = total_rows.next()? {
                    totals_by_board.insert(
                        row.get(0)?,
                        (
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ),
                    );
                }
            }

            let bounds_payload: Vec<(&str, i64, i64)> = named
                .iter()
                .filter_map(|board| {
                    let (count, left, top, _, _) = totals_by_board.get(&board.id)?;
                    (*count > 0).then_some((
                        board.id.as_str(),
                        left + CARD_SPAN.0,
                        top + CARD_SPAN.1,
                    ))
                })
                .collect();
            let mut notes_by_board: HashMap<String, Vec<PreviewNote>> =
                HashMap::with_capacity(bounds_payload.len());
            if !bounds_payload.is_empty() {
                let bounds_json = serde_json::to_string(&bounds_payload)?;
                let mut raw_shown: Vec<(String, PreviewNote, Option<String>, Vec<String>)> =
                    Vec::new();
                {
                    let mut shown_stmt = tx.prepare_cached(
                        "SELECT notes.board_id, notes.id, notes.x, notes.y, notes.width,
                                notes.color, substr(notes.body, 1, 1000),
                                notes.group_id, notes.connects
                           FROM json_each(?1) j
                           JOIN notes
                             ON notes.board_id = json_extract(j.value, '$[0]')
                            AND NOT notes.withdrawn AND notes.trashed_at IS NULL
                            AND notes.x < json_extract(j.value, '$[1]')
                            AND notes.y < json_extract(j.value, '$[2]')
                          ORDER BY notes.board_id, notes.created_at, notes.rowid",
                    )?;
                    let mut note_rows = shown_stmt.query([bounds_json])?;
                    while let Some(row) = note_rows.next()? {
                        let board_id: String = row.get(0)?;
                        let (picture, text) = excerpt(&row.get::<_, String>(6)?);
                        let raw_connects: String = row.get(8)?;
                        let parsed_connects: Vec<String> = if raw_connects == "[]" {
                            Vec::new()
                        } else {
                            serde_json::from_str(&raw_connects)?
                        };
                        raw_shown.push((
                            board_id,
                            PreviewNote {
                                id: row.get(1)?,
                                x: row.get(2)?,
                                y: row.get(3)?,
                                width: row.get(4)?,
                                color: row.get(5)?,
                                text,
                                picture,
                                group: None,
                                connects: Vec::new(),
                                tags: Vec::new(),
                            },
                            row.get(7)?,
                            parsed_connects,
                        ));
                    }
                }
                if !raw_shown.is_empty() {
                    let group_boards: Vec<&str> = raw_shown
                        .iter()
                        .filter(|(_, _, group_id, _)| group_id.is_some())
                        .map(|(board_id, _, _, _)| board_id.as_str())
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .collect();
                    let valid_groups = read_board_groups_map(tx, &group_boards)?;
                    let connect_targets: Vec<&str> = raw_shown
                        .iter()
                        .flat_map(|(_, _, _, connects)| connects.iter().map(String::as_str))
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .collect();
                    let active_targets = read_active_note_boards(tx, &connect_targets)?;
                    let shown_ids_json = serde_json::to_string(
                        &raw_shown
                            .iter()
                            .map(|(_, note, _, _)| note.id.as_str())
                            .collect::<Vec<_>>(),
                    )?;
                    let mut tags_by_note = HashMap::<String, Vec<String>>::new();
                    {
                        let mut tag_stmt = tx.prepare_cached(
                            "SELECT nt.note_id, nt.tag_name
                             FROM json_each(?1) j
                             JOIN note_tags nt ON nt.note_id = j.value
                             ORDER BY nt.rowid",
                        )?;
                        let mut rows = tag_stmt.query([&shown_ids_json])?;
                        while let Some(row) = rows.next()? {
                            tags_by_note
                                .entry(row.get(0)?)
                                .or_default()
                                .push(row.get(1)?);
                        }
                    }
                    for (board_id, mut note, group_id, mut raw_connects) in raw_shown {
                        if let Some(group_id) = group_id
                            && valid_groups
                                .get(&board_id)
                                .is_some_and(|groups| groups.contains(&group_id))
                        {
                            note.group = Some(group_id);
                        }
                        if !raw_connects.is_empty() {
                            raw_connects.retain(|target| {
                                active_targets
                                    .get(target)
                                    .is_some_and(|board| board == &board_id)
                            });
                            raw_connects.sort();
                            note.connects = raw_connects;
                        }
                        if let Some(tags) = tags_by_note.remove(&note.id) {
                            note.tags = tags;
                        }
                        notes_by_board.entry(board_id).or_default().push(note);
                    }
                }
            }
            Ok(named
                .into_iter()
                .map(|board| {
                    let (count, left, top, right, changed) = totals_by_board
                        .remove(&board.id)
                        .unwrap_or((0, 0, 0, 0, None));
                    let notes = notes_by_board.remove(&board.id).unwrap_or_default();
                    BoardPreview {
                        count,
                        changed_at: changed.unwrap_or_else(|| board.created_at.clone()),
                        left,
                        top,
                        width: right - left,
                        notes,
                        board,
                    }
                })
                .collect())
        })
    }

    /// How many notes a board has, and when one was last written or arranged
    /// here, or else when the board was made.
    pub fn board_activity(&self, board: &Board) -> Result<(i64, String), Error> {
        let (count, changed): (i64, Option<String>) = self.connection.query_row(
            "SELECT COUNT(*), MAX(COALESCE(changed_at, created_at)) FROM notes
             WHERE board_id = ?1 AND NOT withdrawn AND trashed_at IS NULL",
            [&board.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((count, changed.unwrap_or_else(|| board.created_at.clone())))
    }

    /// Note counts and latest change timestamps for each board in `ids` with active notes.
    pub fn board_activities(
        &self,
        ids: &[&str],
    ) -> Result<HashMap<String, (usize, Option<String>)>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids_json = serde_json::to_string(ids)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT board_id, COUNT(*), MAX(COALESCE(changed_at, created_at))
               FROM notes
              WHERE board_id IN (SELECT value FROM json_each(?1))
                AND NOT withdrawn AND trashed_at IS NULL
              GROUP BY board_id",
        )?;
        let mut activities = HashMap::with_capacity(ids.len());
        let mut rows = statement.query([ids_json])?;
        while let Some(row) = rows.next()? {
            let board_id: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            let changed_at: Option<String> = row.get(2)?;
            activities.insert(board_id, (usize::try_from(count).unwrap_or(0), changed_at));
        }
        Ok(activities)
    }

    /// Start a named board.
    pub fn create_board(&mut self, name: &str) -> Result<Board, Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyTitle);
        }
        write_scope::run(&self.connection, |tx| insert_board(tx, name))
    }
}

pub(crate) fn insert_board(tx: &Connection, name: &str) -> Result<Board, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::EmptyTitle);
    }
    let id = Uuid::new_v4().to_string();
    let created_at: String = tx.query_row(
        "INSERT INTO boards (id, name, created_at)
         VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ','now')) RETURNING created_at",
        params![id, name],
        |row| row.get(0),
    )?;
    Ok(Board {
        id,
        name: name.to_owned(),
        created_at,
    })
}

/// Where notes arriving from another board go, one after another: the next free
/// place in reading order. Read before they move, while their links are theirs.
pub(crate) fn free_spots(
    c: &Connection,
    board_id: &str,
    arriving: &[Note],
) -> Result<Vec<(i64, i64)>, Error> {
    let (mut taken, _) = board_taken_bounds(c, board_id, None)?;
    let mut linked_by_board: std::collections::HashMap<&str, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    let mut spots = Vec::with_capacity(arriving.len());
    for note in arriving {
        let mut bounds = Bounds::of(note);
        if note.tags.is_empty() && note.author.is_none() {
            if !linked_by_board.contains_key(note.board_id.as_str()) {
                let loaded: std::collections::HashSet<String> =
                    crate::note_links::linked_notes(c, &note.board_id)?
                        .into_iter()
                        .collect();
                linked_by_board.insert(note.board_id.as_str(), loaded);
            }
            if linked_by_board
                .get(note.board_id.as_str())
                .is_some_and(|linked| linked.contains(&note.id))
            {
                bounds.height += LINKS_HEIGHT;
            }
        }
        let (x, y) = spot(&taken, (note.width, bounds.height), None, None);
        taken.push(Bounds { x, y, ..bounds });
        spots.push((x, y));
    }
    Ok(spots)
}

/// A note's text as it is stored: it needs something in it.
fn written(body: &str) -> Result<&str, Error> {
    let body = body.trim_end();
    if body.trim().is_empty() {
        return Err(Error::EmptyNote);
    }
    Ok(body)
}

fn insert(
    tx: &Connection,
    board_id: &str,
    body: &str,
    (x, y, width): (i64, i64, i64),
    color: Option<&str>,
    (tags, copy_of): (&[String], Option<&str>),
) -> Result<Note, Error> {
    let had = match copy_of {
        Some(source) => note_tags::of(tx, source)?,
        None => Vec::new(),
    };
    let id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO notes (id, board_id, body, x, y, width, color, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        params![
            id,
            board_id,
            body,
            x.clamp(-REACH, REACH),
            y.clamp(-REACH, REACH),
            width,
            color
        ],
    )?;
    if body.contains("ticketd") || body.contains('&') {
        embedded_attachments::index(tx, &id, body)?;
    }
    for tag in tags {
        note_tags::add(tx, &id, tag, had.contains(tag))?;
    }
    read_note(tx, &id)
}

/// A change as it was made.
pub(crate) struct Changed {
    pub note: Note,
    /// The text that did not replace the note's, as a new note next to it.
    pub beside: Option<Note>,
}

/// One change of a note. An agent says which text it rewrote (`was`), and when
/// the note says something else by now, its words go beside it.
pub(crate) fn apply(
    tx: &Connection,
    change: &NoteChange,
    writer: Option<&Writer>,
) -> Result<Changed, Error> {
    let note = read_note(tx, &change.id)?;
    writable(tx, &note.board_id)?;
    apply_loaded(tx, note, change, writer, None)
}

fn apply_loaded(
    tx: &Connection,
    mut note: Note,
    change: &NoteChange,
    writer: Option<&Writer>,
    valid_groups: Option<&HashSet<String>>,
) -> Result<Changed, Error> {
    let mut body = change.body.as_deref().map(written).transpose()?;
    if writer.is_some() && body.is_some() && change.was.is_none() {
        return Err(Error::InvalidBatch(format!(
            "read note {} first and send the body you read as `was` (--was-file)",
            note.id
        )));
    }
    let stale = change
        .was
        .as_deref()
        .is_some_and(|was| was.trim_end() != note.body);
    let mut beside = None;
    if stale {
        match (writer, body) {
            (Some(writer), Some(new)) => {
                if new != note.body {
                    let mark = NoteMark {
                        author: Some(writer.harness.clone()),
                        chat_id: writer.chat_id.clone(),
                    };
                    beside = Some(put_beside(
                        tx,
                        &note,
                        new,
                        &mark,
                        writer.chat_id.as_deref(),
                    )?);
                }
                body = None;
            }
            // The person's editor: their words stay here, the agent's go beside.
            (None, Some(_)) if change.keep_mine && note.author.is_some() => {
                let theirs = NoteMark {
                    author: note.author.clone(),
                    chat_id: note.chat_id.clone(),
                };
                beside = Some(put_beside(tx, &note, &note.body, &theirs, None)?);
            }
            _ => return Err(Error::NoteChanged),
        }
    }
    let rewrite = body.filter(|body| *body != note.body);
    let next_color = match change.color.as_deref() {
        None => note.color.clone(),
        Some("") => None,
        Some(name) if COLORS.contains(&name) => Some(name.to_owned()),
        Some(name) => return Err(Error::UnknownNoteColor(name.to_owned())),
    };
    let next_width = change.width.map_or(note.width, |width| {
        width.clamp(*WIDTHS.start(), *WIDTHS.end())
    });
    let next_x = change.x.map_or(note.x, |x| x.clamp(-REACH, REACH));
    let next_y = change.y.map_or(note.y, |y| y.clamp(-REACH, REACH));
    // The name says who wrote the text, so only new text changes it. The person's
    // edit takes it off; the Chat it came from stays in the note's menu.
    match (writer, rewrite) {
        (Some(writer), Some(after)) => {
            attribute(tx, &note.id, &writer.harness, writer.chat_id.as_deref())?;
            if let Some(chat_id) = &writer.chat_id {
                crate::chats::record_note_write(
                    tx,
                    chat_id,
                    &NoteWrite::Rewrote {
                        board_id: note.board_id.clone(),
                        id: note.id.clone(),
                        before: note.body.clone(),
                        after: after.to_owned(),
                        mark: NoteMark {
                            author: note.author.clone(),
                            chat_id: note.chat_id.clone(),
                        },
                    },
                )?;
            }
            note.author = Some(writer.harness.clone());
            note.chat_id = writer.chat_id.clone();
        }
        (None, Some(_)) => match &change.mark {
            Some(mark) => {
                set_mark(
                    tx,
                    &note.id,
                    mark.author.as_deref(),
                    mark.chat_id.as_deref(),
                )?;
                note.author = mark.author.clone();
                note.chat_id = mark.chat_id.clone();
            }
            None => {
                tx.prepare_cached("UPDATE notes SET author = NULL WHERE id = ?1")?
                    .execute([&note.id])?;
                note.author = None;
            }
        },
        _ => {}
    }
    let next_body = body.unwrap_or(&note.body);
    // Untouched unless asked: a note can carry a group its board cannot show.
    if let Some(group) = change.group.as_deref() {
        tx.prepare_cached(
            "UPDATE notes SET body = ?2, x = ?3, y = ?4, width = ?5, color = ?6,
                    group_id = NULLIF(?7, ''),
                    changed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?1",
        )?
        .execute(params![
            note.id, next_body, next_x, next_y, next_width, next_color, group
        ])?;
        note.group = if group.is_empty() {
            None
        } else {
            let is_valid = match valid_groups {
                Some(groups) => groups.contains(group),
                None => arranged::board_group_ids(tx, &note.board_id)?.contains(group),
            };
            is_valid.then(|| group.to_owned())
        };
    } else {
        tx.prepare_cached(
            "UPDATE notes SET body = ?2, x = ?3, y = ?4, width = ?5, color = ?6,
                    changed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?1",
        )?
        .execute(params![
            note.id, next_body, next_x, next_y, next_width, next_color
        ])?;
    }
    if let Some(body) = body {
        embedded_attachments::index(tx, &note.id, body)?;
        note.body = body.to_owned();
    }
    note.x = next_x;
    note.y = next_y;
    note.width = next_width;
    note.color = next_color;
    let note = if beside.is_some() {
        read_note(tx, &note.id)?
    } else {
        note
    };
    Ok(Changed { note, beside })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i64, y: i64, height: i64) -> Bounds {
        Bounds {
            x,
            y,
            width: NOTE_WIDTH,
            height,
        }
    }

    #[test]
    fn a_new_note_takes_the_first_free_column_then_a_new_row_above() {
        let row = [at(84, 64, 64), at(348, 64, 64), at(612, 64, 64)];
        for (name, taken, height, expected) in [
            ("an empty board", vec![], 44, (84, 64)),
            ("the second column", row[..1].to_vec(), 44, (348, 64)),
            ("the third column", row[..2].to_vec(), 44, (612, 64)),
            ("a full row", row.to_vec(), 44, (84, -48)),
            (
                "a tall note rises by its own height",
                row.to_vec(),
                214,
                (84, -168),
            ),
            (
                "a gap in the top row is used first",
                vec![row[0], row[2]],
                44,
                (348, 64),
            ),
            (
                "a note dragged away changes nothing",
                vec![at(1200, -900, 64)],
                44,
                (84, 64),
            ),
            (
                "a note reaching into a column counts",
                vec![at(-100, 64, 64), at(60, 64, 64)],
                44,
                (348, 64),
            ),
            (
                "a dragged note below the top row keeps its column",
                vec![at(84, 64, 64), at(348, 100, 64)],
                44,
                (612, 64),
            ),
        ] {
            assert_eq!(on_top(&taken, height), expected, "{name}");
        }
    }

    #[test]
    fn rows_of_a_busy_day_match_the_design() {
        // Screen 2.2: rows at 64, -48 and -160.
        let mut taken = Vec::new();
        let mut seats = Vec::new();
        for _ in 0..7 {
            let (x, y) = on_top(&taken, 92);
            taken.push(at(x, y, 92));
            seats.push((x, y));
        }
        assert_eq!(seats[3], (84, -48));
        assert_eq!(seats[6], (84, -160));
    }

    #[test]
    fn height_is_estimated_from_lines_and_pictures() {
        for (body, height) in [
            ("Gift note at checkout?", 44),
            ("Print the edition number on the back, not the front.", 64),
            ("Ask Kozo Mill for a sample of the 80\u{a0}g sheet", 64),
            (
                "**For the studio sale**\n- Seconds in one box\n- Cash and card\n- Wrap them there",
                128,
            ),
            ("1. a\n\n```\nx\n\ny\n```", 184),
            ("![High tide](ticketd://attachment/w/a)", 150),
            (
                "Only the two boats on the postcard?\n\n![b](ticketd://attachment/w/a)",
                214,
            ),
        ] {
            assert_eq!(estimated_height(body, NOTE_WIDTH), height, "{body}");
        }
        assert!(estimated_height(&"W".repeat(100), NOTE_WIDTH) >= 24 + 20 * 5);
    }

    #[test]
    fn spot_interval_jumping_matches_linear_grid_scan() {
        fn spot_linear(
            taken: &[Bounds],
            (width, height): (i64, i64),
            near: Option<(i64, i64)>,
            view_width: Option<i64>,
        ) -> (i64, i64) {
            let free = |x: i64, y: i64| !taken.iter().any(|b| b.covers(x, y, width, height));
            let columns = BOARD_COLUMNS
                .into_iter()
                .enumerate()
                .filter_map(|(index, x)| {
                    let fits = view_width.is_none_or(|view| x + NOTE_WIDTH + 12 <= view);
                    (index == 0 || fits).then_some(x)
                });
            if let Some((after_x, y)) = near
                && let Some(x) = columns.clone().find(|x| *x > after_x && free(*x, y))
            {
                return (x, y);
            }
            let mut y = near.map_or(TOP, |(_, y)| y);
            loop {
                if let Some(x) = columns.clone().find(|x| free(*x, y)) {
                    return (x, y);
                }
                y += 8;
            }
        }

        let taken = vec![
            at(84, -520, 63),
            at(348, -512, 71),
            at(612, -500, 120),
            at(876, -500, 120),
            at(84, 64, 92),
            at(348, 64, 140),
            at(612, 64, 92),
            at(876, 64, 180),
            // Group well spanning multiple columns and overlapping notes
            Bounds {
                x: 76,
                y: 140,
                width: 520,
                height: 210,
            },
            at(612, 220, 111),
            at(876, 260, 45),
        ];
        for size in [(NOTE_WIDTH, 44), (NOTE_WIDTH, 92), (320, 157)] {
            for near in [
                None,
                Some((84, 64)),
                Some((348, 64)),
                Some((876, 64)),
                Some((84, -500)),
                Some((348, -501)),
                Some((612, 200)),
            ] {
                for view_width in [None, Some(300), Some(600), Some(900), Some(1400)] {
                    assert_eq!(
                        spot(&taken, size, near, view_width),
                        spot_linear(&taken, size, near, view_width),
                        "size={size:?} near={near:?} view_width={view_width:?}"
                    );
                }
            }
        }
    }
}
