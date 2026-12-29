//! Groups and connectors on a board (ADR 0065). A note carries its group and the
//! notes it points at, and a board carries its groups' names, so two desktops
//! that arrange apart merge field by field. Nothing is cleaned up when a note
//! leaves: what a board shows is worked out as it is read, so Undo and Restore
//! bring connectors and groups back.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::whiteboard_trash::writable;
use crate::whiteboards::{Note, read_note};
use crate::{Error, Workspace, write_scope};

/// What a new group is called until the person names it.
const NEW_GROUP: &str = "New group";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A named group of notes on one board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
}

/// The note columns a board reads for its arrangement: the group, when the board
/// has it, and each connector whose other end is on the same board.
pub(crate) const COLUMNS: &str = "
    CASE WHEN notes.group_id IS NOT NULL
              AND EXISTS(SELECT 1 FROM boards b, json_each(b.groups) g
                          WHERE b.id = notes.board_id
                            AND substr(g.value, 1, length(notes.group_id) + 1) = notes.group_id || ' ')
         THEN group_id END,
    CASE WHEN notes.connects = '[]' THEN '[]'
         ELSE (SELECT json_group_array(t.id) FROM json_each(notes.connects) c
                 JOIN notes t ON t.id = c.value
                WHERE t.board_id = notes.board_id AND NOT t.withdrawn AND t.trashed_at IS NULL)
    END";

/// The group IDs defined on one board, read in a single row lookup.
pub(crate) fn board_group_ids(c: &Connection, board_id: &str) -> Result<HashSet<String>, Error> {
    let groups: Option<String> = c
        .prepare_cached("SELECT groups FROM boards WHERE id = ?1")?
        .query_row([board_id], |row| row.get(0))
        .optional()?;
    let Some(groups) = groups else {
        return Ok(HashSet::new());
    };
    if groups == "[]" {
        return Ok(HashSet::new());
    }
    let items: Vec<String> =
        serde_json::from_str(&groups).map_err(|error| Error::SyncFile(error.to_string()))?;
    Ok(items
        .into_iter()
        .filter_map(|item| item.split_once(' ').map(|(id, _)| id.to_owned()))
        .collect())
}

/// A board's groups as stored: `<id> <name>` items.
fn items(c: &Connection, board_id: &str) -> Result<Vec<String>, Error> {
    let mut statement = c.prepare(
        "SELECT g.value FROM boards b, json_each(b.groups) g WHERE b.id = ?1 ORDER BY g.value",
    )?;
    Ok(statement
        .query_map([board_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Keep a name for a group of a board, in place of any it had.
fn name_group(c: &Connection, board_id: &str, id: &str, name: &str) -> Result<(), Error> {
    let mut items = items(c, board_id)?;
    items.retain(|item| item.split_once(' ').is_none_or(|(other, _)| other != id));
    items.push(format!("{id} {name}"));
    items.sort();
    let items =
        serde_json::to_string(&items).map_err(|error| Error::SyncFile(error.to_string()))?;
    c.execute(
        "UPDATE boards SET groups = ?2 WHERE id = ?1",
        params![board_id, items],
    )?;
    Ok(())
}

impl Workspace {
    /// The groups that have a note on the board. Two names given to one group on
    /// two desktops both arrive; every desktop shows the same one of them.
    pub fn board_groups(&self, board_id: &str) -> Result<Vec<Group>, Error> {
        let mut names = BTreeMap::new();
        for item in items(&self.connection, board_id)? {
            if let Some((id, name)) = item.split_once(' ') {
                // The items are in order, so the last name of a group stands.
                names.insert(id.to_owned(), name.to_owned());
            }
        }
        let mut members = self.connection.prepare(
            "SELECT group_id FROM notes
             WHERE board_id = ?1 AND NOT withdrawn AND trashed_at IS NULL AND group_id IS NOT NULL
             GROUP BY group_id ORDER BY MIN(created_at), MIN(rowid)",
        )?;
        let ids = members
            .query_map([board_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids
            .into_iter()
            .filter_map(|id| names.remove(&id).map(|name| Group { id, name }))
            .collect())
    }

    /// Put notes of one board into a new group.
    pub fn group_notes(&mut self, ids: &[String]) -> Result<Group, Error> {
        write_scope::run(&self.connection, |tx| {
            let notes = same_board(tx, ids)?;
            writable(tx, &notes[0].board_id)?;
            let group = Group {
                id: Uuid::new_v4().to_string(),
                name: NEW_GROUP.to_owned(),
            };
            name_group(tx, &notes[0].board_id, &group.id, &group.name)?;
            for note in notes {
                tx.execute(
                    "UPDATE notes SET group_id = ?2,
                            changed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                     WHERE id = ?1",
                    params![note.id, group.id],
                )?;
            }
            Ok(group)
        })
    }

    pub fn rename_group(&mut self, board_id: &str, id: &str, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyTitle);
        }
        write_scope::run(&self.connection, |tx| {
            writable(tx, board_id)?;
            name_group(tx, board_id, id, name)
        })
    }

    /// Draw the connector from one note to another on its board, or take it off.
    pub fn connect_notes(&mut self, from: &str, to: &str, connected: bool) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            let board: String = tx
                .query_row("SELECT board_id FROM notes WHERE id = ?1", [from], |row| {
                    row.get(0)
                })
                .optional()?
                .ok_or_else(|| Error::NoteNotFound(from.to_owned()))?;
            writable(tx, &board)?;
            if connected {
                if from == to {
                    return Err(Error::NotesNotOnOneBoard);
                }
                same_board(tx, &[from.to_owned(), to.to_owned()])?;
            }
            set_connector(tx, from, to, connected)
        })
    }
}

/// Add a note's connector to another, or take it off, in what is stored.
pub(crate) fn set_connector(
    tx: &Connection,
    from: &str,
    to: &str,
    connected: bool,
) -> Result<(), Error> {
    // The stored set also holds connectors that nothing shows now.
    let stored: String =
        tx.query_row("SELECT connects FROM notes WHERE id = ?1", [from], |row| {
            row.get(0)
        })?;
    let mut targets: Vec<String> =
        serde_json::from_str(&stored).map_err(|error| Error::SyncFile(error.to_string()))?;
    targets.retain(|id| id != to);
    if connected {
        targets.push(to.to_owned());
        targets.sort();
    }
    let targets =
        serde_json::to_string(&targets).map_err(|error| Error::SyncFile(error.to_string()))?;
    tx.execute(
        "UPDATE notes SET connects = ?2,
                changed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE id = ?1",
        params![from, targets],
    )?;
    Ok(())
}

/// The named notes, which must share a board.
pub(crate) fn same_board(c: &Connection, ids: &[String]) -> Result<Vec<Note>, Error> {
    let notes = ids
        .iter()
        .map(|id| read_note(c, id))
        .collect::<Result<Vec<_>, _>>()?;
    match notes.first() {
        Some(first) if notes.iter().all(|note| note.board_id == first.board_id) => Ok(notes),
        _ => Err(Error::NotesNotOnOneBoard),
    }
}
