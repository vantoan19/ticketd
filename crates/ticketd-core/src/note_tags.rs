//! Tags on notes: a note takes the Workspace's ungrouped tags.

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::whiteboard_trash::writable;
use crate::whiteboards::{note_columns, note_from_row, read_note, touch};
use crate::{Error, Note, TicketTagColor, TicketTagIcon, Workspace, tags, write_scope};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "whiteboards.tags",
        requires: &["whiteboards.create"],
        apply: |transaction| {
            transaction.execute_batch(
                "CREATE TABLE note_tags (
                     note_id TEXT NOT NULL REFERENCES notes(id),
                     tag_name TEXT NOT NULL REFERENCES tags(name),
                     PRIMARY KEY (note_id, tag_name)
                 );
                 CREATE INDEX note_tags_by_name ON note_tags(tag_name);",
            )?;
            crate::sync::migrate_capture(transaction)
        },
        tables: &[Table::omitted(
            "note_tags",
            "export of Whiteboards comes later",
            Moves,
        )],
    }],
};

/// A tag as a note shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteTagChoice {
    pub name: String,
    pub color: TicketTagColor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<TicketTagIcon>,
    /// One value of a group such as Type: never offered on a note.
    pub grouped: bool,
    /// A note that shows has it, so a filter offers it.
    pub used: bool,
}

/// A note a tag filter found, with where it lies.
#[derive(Debug, Clone, Serialize)]
pub struct TaggedNote {
    pub note: Note,
    /// Its board's name.
    pub board: String,
    /// The last time it was written or arranged here.
    pub changed_at: String,
}

/// Selects a note's tags in the order they were added here, joined by the unit separator, which no tag holds.
pub(crate) const COLUMN: &str = "(SELECT group_concat(tag_name, char(31)) FROM
    (SELECT tag_name FROM note_tags WHERE note_id = notes.id ORDER BY rowid))";

pub(crate) fn from_column(joined: Option<String>) -> Vec<String> {
    joined.map_or_else(Vec::new, |joined| {
        joined.split('\u{1f}').map(str::to_owned).collect()
    })
}

/// A note's tags, in the order they were added here.
pub(crate) fn of(connection: &Connection, note_id: &str) -> Result<Vec<String>, Error> {
    Ok(connection
        .prepare("SELECT tag_name FROM note_tags WHERE note_id = ?1 ORDER BY rowid")?
        .query_map([note_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Put a tag on a note; false when it already had it. A grouped tag, one value of
/// Type or Readiness say, is never newly chosen: `kept` says a note had it already.
pub(crate) fn add(
    connection: &Connection,
    note_id: &str,
    name: &str,
    kept: bool,
) -> Result<bool, Error> {
    let name = tags::normalize_new(name)?;
    let grouped: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_tag_definitions
         WHERE tag_name = ?1 AND group_id IS NOT NULL)",
        [&name],
        |row| row.get(0),
    )?;
    if grouped && !kept {
        return Err(Error::TagBecameGroupChoice);
    }
    tags::ensure_name(connection, &name)?;
    Ok(connection.execute(
        "INSERT OR IGNORE INTO note_tags (note_id, tag_name) VALUES (?1, ?2)",
        params![note_id, name],
    )? != 0)
}

impl Workspace {
    /// Every tag, oldest first. A note takes the ungrouped ones.
    pub fn note_tag_choices(&self) -> Result<Vec<NoteTagChoice>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT tags.name, definition.color, definition.icon,
                    definition.group_id IS NOT NULL,
                    EXISTS(SELECT 1 FROM note_tags JOIN notes ON notes.id = note_tags.note_id
                           WHERE note_tags.tag_name = tags.name AND NOT notes.withdrawn
                             AND notes.trashed_at IS NULL
                             AND notes.board_id IN (SELECT id FROM boards WHERE NOT trashed))
             FROM tags
             JOIN ticket_tag_definitions AS definition ON definition.tag_name = tags.name
             ORDER BY tags.rowid",
        )?;
        Ok(statement
            .query_map([], |row| {
                Ok(NoteTagChoice {
                    name: row.get(0)?,
                    color: row.get(1)?,
                    icon: row
                        .get::<_, Option<String>>(2)?
                        .and_then(|icon| serde_json::from_str(&icon).ok()),
                    grouped: row.get(3)?,
                    used: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Every note with all of these tags, from every board, the last written first.
    pub fn tagged_notes(&self, tags: &[String]) -> Result<Vec<TaggedNote>, Error> {
        let wanted = serde_json::to_string(tags)?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT {}, (SELECT name FROM boards WHERE boards.id = board_id),
                    COALESCE(changed_at, created_at) AS changed
             FROM notes
             WHERE NOT withdrawn AND trashed_at IS NULL
               AND board_id IN (SELECT id FROM boards WHERE NOT trashed)
               AND NOT EXISTS (SELECT 1 FROM json_each(?1) AS wanted WHERE NOT EXISTS
                   (SELECT 1 FROM note_tags WHERE note_id = notes.id AND tag_name = wanted.value))
             ORDER BY changed DESC, created_at DESC, rowid DESC",
            note_columns()
        ))?;
        Ok(statement
            .query_map([wanted], |row| {
                Ok(TaggedNote {
                    note: note_from_row(row)?,
                    board: row.get(13)?,
                    changed_at: row.get(14)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Put a tag on notes, or take it off them, all or none. Returns the notes that
    /// changed, which is what Undo takes back.
    pub fn tag_notes(
        &mut self,
        ids: &[String],
        tag: &str,
        present: bool,
    ) -> Result<Vec<Note>, Error> {
        self.set_note_tag(ids, tag, present, false)
    }

    /// Undo and Redo put back a tag the notes had, even one that has since
    /// become a group's value.
    pub fn restore_note_tag(&mut self, ids: &[String], tag: &str) -> Result<Vec<Note>, Error> {
        self.set_note_tag(ids, tag, true, true)
    }

    fn set_note_tag(
        &mut self,
        ids: &[String],
        tag: &str,
        present: bool,
        kept: bool,
    ) -> Result<Vec<Note>, Error> {
        // A tag from before today's limits can still be taken off.
        let name = tags::normalize(tag)?;
        write_scope::run(&self.connection, |tx| {
            let mut changed = Vec::new();
            for id in ids {
                writable(tx, &read_note(tx, id)?.board_id)?;
                let wrote = if present {
                    add(tx, id, &name, kept)?
                } else {
                    tx.execute(
                        "DELETE FROM note_tags WHERE note_id = ?1 AND tag_name = ?2",
                        params![id, name],
                    )? != 0
                };
                if wrote {
                    touch(tx, id)?;
                    changed.push(read_note(tx, id)?);
                }
            }
            Ok(changed)
        })
    }
}
