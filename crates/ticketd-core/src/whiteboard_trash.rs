//! Trash for notes and Whiteboards. Trash is a time on the record: nothing is
//! deleted or moved, so restoring puts it back as it was. A note taken back by
//! Undo (`withdrawn`) is not in Trash.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::format::named::Migration;
use crate::whiteboard_arrangement as arranged;
use crate::whiteboards::{NOTE_COLUMNS, note_from_row};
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

fn board(c: &Connection, id: &str) -> Result<Board, Error> {
    Ok(c.query_row(
        "SELECT id, name, created_at FROM boards WHERE id = ?1",
        [id],
        |row| {
            Ok(Board {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
            })
        },
    )?)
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
        crate::read_scope::run(&self.connection, |c| {
            let mut found = Vec::new();
            let mut boards = c.prepare(
                "SELECT b.id, b.trashed_at, (SELECT COUNT(*) FROM notes n
                     WHERE n.board_id = b.id AND NOT n.withdrawn AND n.trashed_at IS NULL)
                 FROM boards b WHERE b.trashed",
            )?;
            let mut rows = boards.query([])?;
            while let Some(row) = rows.next()? {
                found.push(Trashed {
                    board: board(c, &row.get::<_, String>(0)?)?,
                    note: None,
                    trashed_at: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    count: row.get(2)?,
                });
            }
            let mut notes = c.prepare(&format!(
                "SELECT {NOTE_COLUMNS}, {}, trashed_at FROM notes
                 WHERE trashed_at IS NOT NULL AND NOT withdrawn
                   AND board_id IN (SELECT id FROM boards WHERE NOT trashed)",
                arranged::COLUMNS
            ))?;
            let mut rows = notes.query([])?;
            while let Some(row) = rows.next()? {
                let note = note_from_row(row)?;
                found.push(Trashed {
                    board: board(c, &note.board_id)?,
                    trashed_at: row.get("trashed_at")?,
                    note: Some(note),
                    count: 0,
                });
            }
            found.sort_by(|a, z| {
                let id =
                    |item: &Trashed| item.note.as_ref().map_or(&item.board.id, |n| &n.id).clone();
                z.trashed_at
                    .cmp(&a.trashed_at)
                    .then_with(|| id(a).cmp(&id(z)))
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
