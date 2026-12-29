//! Trash for notes and Whiteboards. Trash is a time on the record: nothing is
//! deleted or moved, so restoring puts it back as it was. A note taken back by
//! Undo (`withdrawn`) is not in Trash.

use std::sync::OnceLock;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::format::named::Migration;
use crate::whiteboards::{note_columns, note_from_row};
use crate::{Board, Error, Note, SCRATCHPAD_BOARD_ID, Workspace, write_scope};

pub(crate) const MIGRATION: Migration = Migration {
    id: "whiteboards.trash",
    requires: &["whiteboards.hide"],
    apply: |transaction| {
        Ok(transaction.execute_batch(
            "ALTER TABLE boards ADD COLUMN trashed_at TEXT;
             ALTER TABLE notes ADD COLUMN trashed_at TEXT;",
        )?)
    },
    tables: &[],
};

/// The time a record went to Trash, as SQL.
const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";

/// One thing in Whiteboards' Trash: a board, or a note whose board is not there.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trashed {
    /// The board in Trash, or the board the note belongs to.
    pub board: Board,
    /// Absent for a board.
    pub note: Option<Note>,
    /// The notes a board took with it.
    pub count: i64,
    pub trashed_at: String,
}

/// Refuses a change to what a board in Trash holds: it is read-only.
pub(crate) fn writable(c: &Connection, board_id: &str) -> Result<(), Error> {
    let trashed: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM boards WHERE id = ?1 AND trashed)",
        [board_id],
        |row| row.get(0),
    )?;
    if trashed {
        return Err(Error::BoardNotFound(board_id.to_owned()));
    }
    Ok(())
}

impl Workspace {
    /// Boards in Trash and the notes moved there by themselves, newest first. A
    /// board in Trash keeps its notes to itself.
    pub fn whiteboard_trash(&self) -> Result<Vec<Trashed>, Error> {
        static NOTES_SQL: OnceLock<String> = OnceLock::new();
        crate::read_scope::run(&self.connection, |c| {
            let mut found = Vec::new();
            let mut boards = c.prepare_cached(
                "SELECT b.id, b.name, b.created_at, b.trashed_at,
                        (SELECT COUNT(*) FROM notes n
                         WHERE n.board_id = b.id AND NOT n.withdrawn AND n.trashed_at IS NULL)
                 FROM boards b WHERE b.trashed",
            )?;
            let mut rows = boards.query([])?;
            while let Some(row) = rows.next()? {
                found.push(Trashed {
                    board: Board {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        created_at: row.get(2)?,
                    },
                    note: None,
                    trashed_at: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    count: row.get(4)?,
                });
            }
            drop(rows);
            drop(boards);
            let notes_sql = NOTES_SQL.get_or_init(|| {
                format!(
                    "SELECT {}, notes.trashed_at AS note_trashed_at, b.board_name, b.board_created_at
                     FROM notes
                     JOIN (SELECT id AS b_id, name AS board_name, created_at AS board_created_at
                           FROM boards WHERE NOT trashed) b
                       ON b.b_id = notes.board_id
                     WHERE notes.trashed_at IS NOT NULL AND NOT notes.withdrawn",
                    note_columns()
                )
            });
            let mut notes = c.prepare_cached(notes_sql)?;
            let mut rows = notes.query([])?;
            while let Some(row) = rows.next()? {
                let note = note_from_row(row)?;
                let board = Board {
                    id: note.board_id.clone(),
                    name: row.get("board_name")?,
                    created_at: row.get("board_created_at")?,
                };
                found.push(Trashed {
                    board,
                    trashed_at: row.get("note_trashed_at")?,
                    note: Some(note),
                    count: 0,
                });
            }
            found.sort_by(|a, z| {
                fn item_id(item: &Trashed) -> &str {
                    item.note
                        .as_ref()
                        .map_or(item.board.id.as_str(), |n| n.id.as_str())
                }
                z.trashed_at
                    .cmp(&a.trashed_at)
                    .then_with(|| item_id(a).cmp(item_id(z)))
            });
            Ok(found)
        })
    }

    /// Move notes to Trash, or bring them back to their boards, all or none.
    pub fn set_notes_trashed(&mut self, ids: &[String], trashed: bool) -> Result<(), Error> {
        // A note already in Trash keeps the time it went there.
        let time = if trashed {
            format!("COALESCE(trashed_at, {NOW})")
        } else {
            "NULL".to_owned()
        };
        write_scope::run(&self.connection, |tx| {
            for id in ids {
                let changed = tx.execute(
                    &format!(
                        "UPDATE notes SET trashed_at = {time} WHERE id = ?1 AND NOT withdrawn"
                    ),
                    [id],
                )?;
                if changed == 0 {
                    return Err(Error::NoteNotFound(id.clone()));
                }
            }
            Ok(())
        })
    }

    /// Move a named board and its notes to Trash, or bring them back.
    /// Scratchpad cannot be trashed.
    pub fn set_board_trashed(&mut self, id: &str, trashed: bool) -> Result<(), Error> {
        if id == SCRATCHPAD_BOARD_ID {
            return Err(Error::ScratchpadPermanent);
        }
        write_scope::run(&self.connection, |tx| {
            let changed = tx.execute(
                &format!(
                    "UPDATE boards SET trashed = ?2,
                         -- A merge can leave a restored board its old time.
                         trashed_at = CASE WHEN ?2
                             THEN COALESCE(CASE WHEN trashed THEN trashed_at END, {NOW}) END
                     WHERE id = ?1"
                ),
                params![id, trashed],
            )?;
            if changed == 0 {
                return Err(Error::BoardNotFound(id.to_owned()));
            }
            Ok(())
        })
    }
}
