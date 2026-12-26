//! Whiteboards: boards and the notes on them (ADR 0065).

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Error, Workspace, embedded_attachments, write_scope};

/// The permanent board every Workspace has. The ID is the same everywhere, so two
/// desktops converge on one Scratchpad.
pub const SCRATCHPAD_BOARD_ID: &str = "6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11";
/// The width of a new note, in canvas pixels.
pub const NOTE_WIDTH: i64 = 240;

/// Scratchpad keeps what you write or capture in three columns beside its sheet.
const COLUMNS: [i64; 3] = [84, 348, 612];
const COLUMNS_END: i64 = 868;
const GAP: i64 = 16;
const TOP: i64 = 64;
/// A row is at least this tall, so short and long thoughts still line up.
const ROW: i64 = 112;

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
}

const NOTE_COLUMNS: &str = "id, board_id, body, x, y, width, color, created_at";

fn note_from_row(row: &Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get(0)?,
        board_id: row.get(1)?,
        body: row.get(2)?,
        x: row.get(3)?,
        y: row.get(4)?,
        width: row.get(5)?,
        color: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn read_note(c: &Connection, id: &str) -> Result<Note, Error> {
    c.query_row(
        &format!("SELECT {NOTE_COLUMNS} FROM notes WHERE id = ?1 AND NOT withdrawn"),
        [id],
        note_from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NoteNotFound(id.to_owned()))
}

fn read_notes(c: &Connection, board_id: &str) -> Result<Vec<Note>, Error> {
    let mut statement = c.prepare(&format!(
        "SELECT {NOTE_COLUMNS} FROM notes WHERE board_id = ?1 AND NOT withdrawn
         ORDER BY created_at, rowid"
    ))?;
    Ok(statement
        .query_map([board_id], note_from_row)?
        .collect::<Result<_, _>>()?)
}

/// Where a note lies, with the height the core estimates for it.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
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
    let free = |x: i64| {
        !taken.iter().any(|b| {
            x < b.x + b.width + GAP
                && x + NOTE_WIDTH + GAP > b.x
                && top < b.y + b.height + GAP
                && top + height + GAP > b.y
        })
    };
    match COLUMNS.into_iter().find(|x| free(*x)) {
        Some(x) => (x, top),
        // Rounded up to the 8px grid.
        None => (COLUMNS[0], top - ROW.max((height + GAP + 7) / 8 * 8)),
    }
}

impl Workspace {
    /// Every board, Scratchpad first, then by age.
    pub fn boards(&self) -> Result<Vec<Board>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, created_at FROM boards WHERE NOT trashed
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

    /// One note, wherever it lies: how a link to it finds its board.
    pub fn note(&self, id: &str) -> Result<Note, Error> {
        read_note(&self.connection, id)
    }

    /// The notes of one board, oldest first.
    pub fn board_notes(&self, board_id: &str) -> Result<Vec<Note>, Error> {
        read_notes(&self.connection, board_id)
    }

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

    /// Move a named board to Trash, or bring it back. Scratchpad cannot be trashed.
    pub fn set_board_trashed(&mut self, id: &str, trashed: bool) -> Result<(), Error> {
        self.change_board(id, "trashed", trashed)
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
    /// not Trash, and nothing is deleted: the text and its pictures stay.
    pub fn set_note_withdrawn(&mut self, id: &str, withdrawn: bool) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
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
        let body = body.trim_end();
        if body.trim().is_empty() {
            return Err(Error::EmptyNote);
        }
        write_scope::run(&self.connection, |tx| {
            let taken: Vec<Bounds> = read_notes(tx, SCRATCHPAD_BOARD_ID)?
                .into_iter()
                .map(|note| Bounds {
                    x: note.x,
                    y: note.y,
                    width: note.width,
                    height: estimated_height(&note.body, note.width),
                })
                .collect();
            let (x, y) = on_top(&taken, estimated_height(body, NOTE_WIDTH));
            let id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO notes (id, board_id, body, x, y, width, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
                params![id, SCRATCHPAD_BOARD_ID, body, x, y, NOTE_WIDTH],
            )?;
            embedded_attachments::index(tx, &id, body)?;
            read_note(tx, &id)
        })
    }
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
}
