//! Whiteboard changes made in one write, all or none: what the command line
//! sends. Each operation is one of the board's own changes; this module only
//! runs them together and marks what an agent wrote.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::whiteboard_trash::writable;
use crate::whiteboards::{
    NOTE_WIDTH, NoteWrite, SCRATCHPAD_BOARD_ID, Writer, apply, attribute, read_note,
};
use crate::{Error, MoveTarget, Note, NoteChange, Workspace};

const COLUMNS: [i64; 3] = [84, 348, 612];
const COLUMNS_END: i64 = 868;
const GAP: i64 = 16;
const LINKS_HEIGHT: i64 = 28;
const TOP: i64 = 64;
const ROW: i64 = 112;
const BOARD_COLUMNS: [i64; 4] = [84, 348, 612, 876];
const WIDTHS: std::ops::RangeInclusive<i64> = 160..=560;
const REACH: i64 = 1_000_000;
const COLORS: [&str; 6] = ["red", "orange", "yellow", "green", "teal", "purple"];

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

    fn covers(&self, x: i64, y: i64, width: i64, height: i64) -> bool {
        x < self.x + self.width + GAP
            && x + width + GAP > self.x
            && y < self.y + self.height + GAP
            && y + height + GAP > self.y
    }
}

type PlacementCache = HashMap<String, (Vec<Bounds>, bool)>;

struct BatchActor {
    writer: Option<Writer>,
    has_chat_writer: bool,
    chat_receipt_id: Option<String>,
}

fn written(body: &str) -> Result<&str, Error> {
    let body = body.trim_end();
    if body.trim().is_empty() {
        return Err(Error::EmptyNote);
    }
    Ok(body)
}

fn foot_height(tags: &[String], named: bool) -> i64 {
    if tags.is_empty() && !named { 0 } else { 28 }
}

fn estimated_height(body: &str, width: i64) -> i64 {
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
        if line.is_empty() && !fenced {
            continue;
        }
        written += 1;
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
    24 + 20 * lines + 8 * (written - 1).max(0) + 150 * pictures
}

fn tenths(character: char) -> i64 {
    match character {
        'M' | 'W' | 'm' | 'w' | '@' => 14,
        '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' => 20,
        '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FF60}' | '\u{1F300}'..='\u{1FAFF}' => 20,
        c if c.is_uppercase() => 12,
        _ => 10,
    }
}

fn wells(notes: &[Note]) -> Vec<Bounds> {
    let mut groups = BTreeMap::<&str, (i64, i64, i64, i64)>::new();
    for note in notes {
        let Some(group) = note.group.as_deref() else {
            continue;
        };
        let b = Bounds::of(note);
        let (right, bottom) = (b.x + b.width, b.y + b.height);
        let all = groups.entry(group).or_insert((b.x, b.y, right, bottom));
        *all = (
            all.0.min(b.x),
            all.1.min(b.y),
            all.2.max(right),
            all.3.max(bottom),
        );
    }
    groups
        .into_values()
        .map(|(left, top, right, bottom)| Bounds {
            x: left - 8,
            y: top - 44,
            width: right - left + 16,
            height: bottom - top + 52,
        })
        .collect()
}

fn taken_on(c: &Connection, board_id: &str, notes: &[Note]) -> Result<Vec<Bounds>, Error> {
    let linked = crate::note_links::linked_notes(c, board_id)?;
    let mut taken: Vec<Bounds> = notes
        .iter()
        .map(|note| {
            let mut bounds = Bounds::of(note);
            if linked.contains(&note.id) && note.tags.is_empty() && note.author.is_none() {
                bounds.height += LINKS_HEIGHT;
            }
            bounds
        })
        .collect();
    taken.extend(wells(notes));
    Ok(taken)
}

fn on_top(taken: &[Bounds], height: i64) -> (i64, i64) {
    let in_columns = |b: &&Bounds| b.x < COLUMNS_END && b.x + b.width > COLUMNS[0] - GAP;
    let Some(top) = taken.iter().filter(in_columns).map(|b| b.y).min() else {
        return (COLUMNS[0], TOP);
    };
    let free = |x: i64| !taken.iter().any(|b| b.covers(x, top, NOTE_WIDTH, height));
    match COLUMNS.into_iter().find(|x| free(*x)) {
        Some(x) => (x, top),
        None => (COLUMNS[0], top - ROW.max((height + GAP + 7) / 8 * 8)),
    }
}

fn spot(taken: &[Bounds], (width, height): (i64, i64)) -> (i64, i64) {
    let mut best: Option<(i64, i64)> = None;
    let mut intervals = Vec::new();
    for x in BOARD_COLUMNS {
        intervals.clear();
        for b in taken {
            if x < b.x + b.width + GAP && x + width + GAP > b.x {
                let hi = b.y + b.height + GAP;
                if hi > TOP {
                    intervals.push((b.y - height - GAP + 1, hi));
                }
            }
        }
        intervals.sort_unstable_by_key(|&(lo, _)| lo);
        let mut y = TOP;
        for &(lo, hi) in &intervals {
            if lo > y {
                break;
            }
            if hi > y {
                y = TOP + (hi - TOP + 7).div_euclid(8) * 8;
            }
        }
        if best.is_none_or(|(_, best_y)| y < best_y) {
            best = Some((x, y));
            if y == TOP {
                break;
            }
        }
    }
    best.unwrap_or((BOARD_COLUMNS[0], TOP))
}

/// One change. Where an operation takes a board, note or group ID, `$name`
/// stands for what an earlier operation of the same batch made.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum BoardOperation {
    CreateBoard {
        #[serde(default)]
        name: Option<String>,
        title: String,
    },
    RenameBoard {
        board: String,
        title: String,
    },
    /// Without `x` and `y` the note takes free space.
    Add {
        #[serde(default)]
        name: Option<String>,
        board: String,
        body: String,
        #[serde(default)]
        x: Option<i64>,
        #[serde(default)]
        y: Option<i64>,
        #[serde(default)]
        width: Option<i64>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        tags: Vec<String>,
    },
    Change {
        note: String,
        #[serde(default)]
        body: Option<String>,
        /// The text the new body was made from.
        #[serde(default)]
        was: Option<String>,
        #[serde(default)]
        x: Option<i64>,
        #[serde(default)]
        y: Option<i64>,
        #[serde(default)]
        width: Option<i64>,
        #[serde(default)]
        color: Option<String>,
        /// A group of its board; empty takes it out.
        #[serde(default)]
        group: Option<String>,
    },
    Tag {
        notes: Vec<String>,
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
    Group {
        #[serde(default)]
        name: Option<String>,
        notes: Vec<String>,
        #[serde(default)]
        title: Option<String>,
    },
    RenameGroup {
        board: String,
        group: String,
        title: String,
    },
    Connect {
        from: String,
        to: String,
    },
    Disconnect {
        from: String,
        to: String,
    },
    /// To another board; each takes free space there.
    Move {
        notes: Vec<String>,
        board: String,
    },
    Trash {
        notes: Vec<String>,
    },
    Restore {
        notes: Vec<String>,
    },
}

/// Where a note an operation wrote lies now. Its text is not repeated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrittenNote {
    pub id: String,
    pub board_id: String,
    pub x: i64,
    pub y: i64,
}

/// What one operation made or changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardOperationResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<WrittenNote>,
    /// Something the agent should pass on: its rewrite went beside the note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

impl From<Vec<Note>> for BoardOperationResult {
    fn from(notes: Vec<Note>) -> Self {
        Self {
            notes: notes.into_iter().map(WrittenNote::from).collect(),
            ..Self::default()
        }
    }
}

impl From<Note> for WrittenNote {
    fn from(note: Note) -> Self {
        Self {
            id: note.id,
            board_id: note.board_id,
            x: note.x,
            y: note.y,
        }
    }
}

#[derive(Default)]
struct Names(HashMap<String, String>);

impl Names {
    fn get(&self, value: &str) -> Result<String, Error> {
        match value.strip_prefix('$') {
            Some(name) => self.0.get(name).cloned().ok_or_else(|| {
                Error::InvalidBatch(format!("no earlier operation is named '{name}'"))
            }),
            None => Ok(value.to_owned()),
        }
    }

    fn all(&self, values: &[String]) -> Result<Vec<String>, Error> {
        values.iter().map(|value| self.get(value)).collect()
    }

    fn keep(&mut self, name: Option<String>, id: &str) -> Result<(), Error> {
        let Some(name) = name else { return Ok(()) };
        if name.is_empty()
            || name.starts_with('$')
            || self.0.insert(name.clone(), id.to_owned()).is_some()
        {
            return Err(Error::InvalidBatch(format!(
                "invalid or duplicate local name '{name}'"
            )));
        }
        Ok(())
    }
}

impl Workspace {
    /// Apply up to 100 operations, all or none.
    pub fn apply_board_operations(
        &mut self,
        operations: Vec<BoardOperation>,
        agent: Option<&str>,
    ) -> Result<Vec<BoardOperationResult>, Error> {
        if operations.is_empty()
            || operations.len() > 100
            || serde_json::to_vec(&operations)?.len() > 1_048_576
        {
            return Err(Error::InvalidBatch(
                "supply 1 to 100 operations totaling at most 1 MiB".into(),
            ));
        }
        // Who the write is for when it is not the person: the agent named, else the
        // Harness of the Chat the command line runs in.
        let origin_chat = crate::chats::origin_chat(&self.connection)?;
        let chat_id = crate::chats::writer_chat(&self.connection)?;
        let has_chat_writer = origin_chat.is_some();
        let chat_receipt_id = if has_chat_writer {
            chat_id.clone()
        } else {
            None
        };
        let harness = match crate::history::clean_agent(agent) {
            Some(name) => Some(name.to_owned()),
            None => origin_chat.map(|chat| chat.0),
        };
        let actor = BatchActor {
            writer: harness.map(|harness| Writer { harness, chat_id }),
            has_chat_writer,
            chat_receipt_id,
        };
        self.in_write_scope(|workspace| {
            let mut names = Names::default();
            let mut placements = PlacementCache::new();
            operations
                .into_iter()
                .enumerate()
                .map(|(index, operation)| {
                    workspace
                        .apply_board_operation(operation, &actor, &mut names, &mut placements)
                        .map_err(|source| Error::BatchOperation {
                            index,
                            source: Box::new(source),
                        })
                })
                .collect()
        })
    }

    fn apply_board_operation(
        &mut self,
        operation: BoardOperation,
        actor: &BatchActor,
        names: &mut Names,
        placements: &mut PlacementCache,
    ) -> Result<BoardOperationResult, Error> {
        let writer = actor.writer.as_ref();
        Ok(match operation {
            BoardOperation::CreateBoard { name, title } => {
                let board = self.create_board(&title)?;
                placements.insert(board.id.clone(), (Vec::new(), true));
                names.keep(name, &board.id)?;
                BoardOperationResult {
                    board: Some(board.id),
                    ..Default::default()
                }
            }
            BoardOperation::RenameBoard { board, title } => {
                let board = names.get(&board)?;
                writable(&self.connection, &board)?;
                self.rename_board(&board, &title)?;
                BoardOperationResult {
                    board: Some(board),
                    ..Default::default()
                }
            }
            BoardOperation::Add {
                name,
                board,
                body,
                x,
                y,
                width,
                color,
                tags,
            } => {
                let explicit_place = match (x, y) {
                    (Some(x), Some(y)) => Some((x, y)),
                    (None, None) => None,
                    _ => {
                        return Err(Error::InvalidBatch(
                            "give both x and y, or neither to take free space".into(),
                        ));
                    }
                };
                let board_id = names.get(&board)?;
                let body = written(&body)?;
                if !placements.contains_key(&board_id) {
                    let exists: bool = self
                        .connection
                        .prepare_cached(
                            "SELECT EXISTS(SELECT 1 FROM boards WHERE id = ?1 AND NOT trashed)",
                        )?
                        .query_row([&board_id], |row| row.get(0))?;
                    if !exists {
                        return Err(Error::BoardNotFound(board_id));
                    }
                    placements.insert(board_id.clone(), (Vec::new(), false));
                }
                let (x, y) = match explicit_place {
                    Some(xy) => xy,
                    None => {
                        let Some(entry) = placements.get_mut(&board_id) else {
                            return Err(Error::BoardNotFound(board_id));
                        };
                        if !entry.1 {
                            let notes = self.board_notes(&board_id)?;
                            entry.0 = taken_on(&self.connection, &board_id, &notes)?;
                            entry.1 = true;
                        }
                        let height = estimated_height(body, NOTE_WIDTH)
                            + foot_height(&tags, actor.has_chat_writer);
                        if board_id == SCRATCHPAD_BOARD_ID {
                            on_top(&entry.0, height)
                        } else {
                            spot(&entry.0, (NOTE_WIDTH, height))
                        }
                    }
                };
                let has_change = width.is_some() || color.is_some();
                let color = match color.as_deref() {
                    None | Some("") => None,
                    Some(name) if COLORS.contains(&name) => Some(name),
                    Some(name) => return Err(Error::UnknownNoteColor(name.to_owned())),
                };
                let note_width =
                    width.map_or(NOTE_WIDTH, |w| w.clamp(*WIDTHS.start(), *WIDTHS.end()));
                let id = Uuid::new_v4().to_string();
                let clamped_x = x.clamp(-REACH, REACH);
                let clamped_y = y.clamp(-REACH, REACH);
                self.connection
                    .prepare_cached(
                        "INSERT INTO notes (id, board_id, body, x, y, width, color, created_at, changed_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, strftime('%Y-%m-%dT%H:%M:%fZ','now'),
                                 CASE WHEN ?8 THEN strftime('%Y-%m-%dT%H:%M:%fZ','now') END)",
                    )?
                    .execute(params![
                        id,
                        board_id,
                        body,
                        clamped_x,
                        clamped_y,
                        note_width,
                        color,
                        has_change,
                    ])?;
                crate::embedded_attachments::index(&self.connection, &id, body)?;
                for tag in &tags {
                    crate::note_tags::add(&self.connection, &id, tag, false)?;
                }
                if let Some(writer) = writer {
                    let chat = writer.chat_id.as_deref();
                    attribute(&self.connection, &id, &writer.harness, chat)?;
                }
                if let Some(chat_id) = actor.chat_receipt_id.as_deref() {
                    crate::chats::record_note_write(
                        &self.connection,
                        chat_id,
                        &NoteWrite::Added {
                            board_id: board_id.clone(),
                            id: id.clone(),
                            beside: false,
                        },
                    )?;
                }
                if let Some((taken, true)) = placements.get_mut(&board_id) {
                    let final_height = estimated_height(body, note_width)
                        + foot_height(&tags, writer.is_some() || actor.has_chat_writer);
                    taken.push(Bounds {
                        x: clamped_x,
                        y: clamped_y,
                        width: note_width,
                        height: final_height,
                    });
                }
                names.keep(name, &id)?;
                BoardOperationResult {
                    notes: vec![WrittenNote {
                        id,
                        board_id,
                        x: clamped_x,
                        y: clamped_y,
                    }],
                    ..Default::default()
                }
            }
            BoardOperation::Change {
                note,
                body,
                was,
                x,
                y,
                width,
                color,
                group,
            } => {
                let id = names.get(&note)?;
                let before = read_note(&self.connection, &id)?;
                let group = group.map(|group| names.get(&group)).transpose()?;
                if let Some(group) = group.as_deref().filter(|group| !group.is_empty()) {
                    known_group(&self.connection, &before.board_id, group)?;
                }
                let change = NoteChange {
                    id: id.clone(),
                    body,
                    was,
                    x,
                    y,
                    width,
                    color,
                    group,
                    ..Default::default()
                };
                let changed =
                    apply(&self.connection, &change, writer).map_err(|error| match error {
                        Error::NoteChanged => Error::BatchNamed {
                            message: format!(
                                "this note changed since the text the edit was based on. Read it \
                                 again with `ticketd board note {id}`, redo the edit on its \
                                 current body, and send that body as `was` (--was-file)"
                            ),
                            source: Box::new(Error::NoteChanged),
                        },
                        other => other,
                    })?;
                placements.remove(&before.board_id);
                match changed.beside {
                    Some(beside) => BoardOperationResult {
                        notice: Some(format!(
                            "Note {id} changed since the text you read, so it was left as it is. \
                             Your version is the new note beside it, joined by a line. Tell the \
                             person."
                        )),
                        ..vec![beside].into()
                    },
                    None => vec![changed.note].into(),
                }
            }
            BoardOperation::Tag { notes, add, remove } => {
                let ids = names.all(&notes)?;
                if add.is_empty() && remove.is_empty() {
                    return Err(Error::InvalidBatch("name a tag to add or remove".into()));
                }
                for tag in &add {
                    self.tag_notes(&ids, tag, true)?;
                }
                for tag in &remove {
                    self.tag_notes(&ids, tag, false)?;
                }
                placements.clear();
                self.written(&ids)?
            }
            BoardOperation::Group { name, notes, title } => {
                let ids = names.all(&notes)?;
                let group = self.group_notes(&ids)?;
                if let Some(title) = title {
                    let board = read_note(&self.connection, &ids[0])?.board_id;
                    self.rename_group(&board, &group.id, &title)?;
                }
                placements.clear();
                names.keep(name, &group.id)?;
                BoardOperationResult {
                    group: Some(group.id),
                    ..self.written(&ids)?
                }
            }
            BoardOperation::RenameGroup {
                board,
                group,
                title,
            } => {
                let (board, group) = (names.get(&board)?, names.get(&group)?);
                known_group(&self.connection, &board, &group)?;
                self.rename_group(&board, &group, &title)?;
                BoardOperationResult {
                    group: Some(group),
                    ..Default::default()
                }
            }
            BoardOperation::Connect { from, to } => {
                let ids = [names.get(&from)?, names.get(&to)?];
                self.connect_notes(&ids[0], &ids[1], true)?;
                self.written(&ids)?
            }
            BoardOperation::Disconnect { from, to } => {
                let ids = [names.get(&from)?, names.get(&to)?];
                self.connect_notes(&ids[0], &ids[1], false)?;
                self.written(&ids)?
            }
            BoardOperation::Move { notes, board } => {
                let ids = names.all(&notes)?;
                let board = names.get(&board)?;
                for id in &ids {
                    if read_note(&self.connection, id)?.board_id == board {
                        return Err(Error::InvalidBatch(format!(
                            "note {id} is already on that board; use change to place it"
                        )));
                    }
                }
                self.move_notes(&ids, MoveTarget::Board { id: board })?;
                placements.clear();
                self.written(&ids)?
            }
            BoardOperation::Trash { notes } => {
                let result = self.trash(&names.all(&notes)?, true)?;
                placements.clear();
                result
            }
            BoardOperation::Restore { notes } => {
                let result = self.trash(&names.all(&notes)?, false)?;
                placements.clear();
                result
            }
        })
    }

    fn written(&self, ids: &[String]) -> Result<BoardOperationResult, Error> {
        Ok(ids
            .iter()
            .map(|id| read_note(&self.connection, id))
            .collect::<Result<Vec<_>, _>>()?
            .into())
    }

    fn trash(&mut self, ids: &[String], trashed: bool) -> Result<BoardOperationResult, Error> {
        let mut notes = Vec::new();
        for id in ids {
            let (board_id, x, y): (String, i64, i64) = self
                .connection
                .query_row(
                    "SELECT board_id, x, y FROM notes WHERE id = ?1 AND NOT withdrawn",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| Error::NoteNotFound(id.clone()))?;
            writable(&self.connection, &board_id)?;
            notes.push(WrittenNote {
                id: id.clone(),
                board_id,
                x,
                y,
            });
        }
        self.set_notes_trashed(ids, trashed)?;
        Ok(BoardOperationResult {
            notes,
            ..Default::default()
        })
    }
}

/// A group is one of the board's own, even before a note is in it.
fn known_group(connection: &Connection, board_id: &str, group: &str) -> Result<(), Error> {
    let known: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM boards b, json_each(b.groups) g
             WHERE b.id = ?1 AND substr(g.value, 1, length(?2) + 1) = ?2 || ' ')",
        params![board_id, group],
        |row| row.get(0),
    )?;
    if !known {
        return Err(Error::InvalidBatch(format!(
            "the board has no group {group}"
        )));
    }
    Ok(())
}
