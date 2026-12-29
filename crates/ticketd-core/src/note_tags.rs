//! Tags on notes: a note takes the Workspace's ungrouped tags.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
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
        .prepare_cached("SELECT tag_name FROM note_tags WHERE note_id = ?1 ORDER BY rowid")?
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
    let grouped: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM ticket_tag_definitions
             WHERE tag_name = ?1 AND group_id IS NOT NULL)",
        )?
        .query_row([&name], |row| row.get(0))?;
    if grouped && !kept {
        return Err(Error::TagBecameGroupChoice);
    }
    tags::ensure_name(connection, &name)?;
    Ok(connection
        .prepare_cached("INSERT OR IGNORE INTO note_tags (note_id, tag_name) VALUES (?1, ?2)")?
        .execute(params![note_id, name])?
        != 0)
}

struct RawNoteRow {
    note: Note,
    raw_group: Option<String>,
    raw_connects: Vec<String>,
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

fn raw_note_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawNoteRow> {
    let raw_connects: String = row.get(10)?;
    let parsed_connects: Vec<String> = if raw_connects == "[]" {
        Vec::new()
    } else {
        serde_json::from_str(&raw_connects).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, error.into())
        })?
    };
    Ok(RawNoteRow {
        note: Note {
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
        raw_group: row.get(9)?,
        raw_connects: parsed_connects,
    })
}

fn hydrate_raw_notes(
    connection: &Connection,
    rows: &mut [RawNoteRow],
    board_groups: &HashMap<String, HashSet<String>>,
) -> Result<(), Error> {
    if rows.is_empty() {
        return Ok(());
    }
    let note_ids: Vec<&str> = rows.iter().map(|row| row.note.id.as_str()).collect();
    let note_ids_json = serde_json::to_string(&note_ids)?;

    let mut chat_by_note: HashMap<String, String> = HashMap::new();
    {
        let mut stmt = connection.prepare_cached(
            "SELECT note_id, chat_id FROM note_chat_origins
             WHERE note_id IN (SELECT value FROM json_each(?1)) AND current",
        )?;
        let mut cursor = stmt.query([&note_ids_json])?;
        while let Some(row) = cursor.next()? {
            chat_by_note.entry(row.get(0)?).or_insert(row.get(1)?);
        }
    }

    let mut tags_by_note: HashMap<String, Vec<String>> = HashMap::with_capacity(rows.len());
    {
        let mut stmt = connection.prepare_cached(
            "SELECT note_id, tag_name FROM note_tags
             WHERE note_id IN (SELECT value FROM json_each(?1))
             ORDER BY note_id, rowid",
        )?;
        let mut cursor = stmt.query([&note_ids_json])?;
        while let Some(row) = cursor.next()? {
            tags_by_note
                .entry(row.get(0)?)
                .or_default()
                .push(row.get(1)?);
        }
    }

    let mut target_ids: Vec<&str> = Vec::new();
    let mut seen_targets: HashSet<&str> = HashSet::new();
    for row in rows.iter() {
        for target in &row.raw_connects {
            if seen_targets.insert(target.as_str()) {
                target_ids.push(target.as_str());
            }
        }
    }
    let mut active_target_boards: HashMap<String, String> = HashMap::new();
    if !target_ids.is_empty() {
        let targets_json = serde_json::to_string(&target_ids)?;
        let mut stmt = connection.prepare_cached(
            "SELECT id, board_id FROM notes
             WHERE id IN (SELECT value FROM json_each(?1))
               AND NOT withdrawn AND trashed_at IS NULL",
        )?;
        let mut cursor = stmt.query([&targets_json])?;
        while let Some(row) = cursor.next()? {
            active_target_boards.insert(row.get(0)?, row.get(1)?);
        }
    }

    for row in rows.iter_mut() {
        row.note.chat_id = chat_by_note.remove(&row.note.id);
        if let Some(note_tags) = tags_by_note.remove(&row.note.id) {
            row.note.tags = note_tags;
        }
        if let Some(group_id) = row.raw_group.take()
            && board_groups
                .get(&row.note.board_id)
                .is_some_and(|groups| groups.contains(&group_id))
        {
            row.note.group = Some(group_id);
        }
        if !row.raw_connects.is_empty() {
            let mut visible: Vec<String> = std::mem::take(&mut row.raw_connects)
                .into_iter()
                .filter(|target| {
                    active_target_boards
                        .get(target.as_str())
                        .is_some_and(|board_id| board_id == &row.note.board_id)
                })
                .collect();
            visible.sort();
            row.note.connects = visible;
        }
    }
    Ok(())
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
        let mut seen = HashSet::with_capacity(tags.len());
        let unique_tags: Vec<&str> = tags
            .iter()
            .map(String::as_str)
            .filter(|tag| seen.insert(*tag))
            .collect();
        let mut raw_notes: Vec<RawNoteRow> = Vec::new();
        let mut metadata: Vec<(String, String)> = Vec::new();
        let mut board_groups: HashMap<String, HashSet<String>> = HashMap::new();
        if unique_tags.is_empty() {
            let mut statement = self.connection.prepare_cached(
                "SELECT n.id, n.board_id, n.body, n.x, n.y, n.width, n.color, n.created_at,
                        n.author, n.group_id, n.connects, b.name, b.groups,
                        COALESCE(n.changed_at, n.created_at) AS changed
                 FROM notes n
                 JOIN boards b ON b.id = n.board_id
                 WHERE NOT n.withdrawn AND n.trashed_at IS NULL AND NOT b.trashed
                 ORDER BY changed DESC, n.created_at DESC, n.rowid DESC",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let raw = raw_note_from_row(row)?;
                if raw.raw_group.is_some() && !board_groups.contains_key(&raw.note.board_id) {
                    let groups_json = row.get_ref(12)?.as_str().map_err(rusqlite::Error::from)?;
                    board_groups
                        .insert(raw.note.board_id.clone(), parse_board_groups(groups_json)?);
                }
                metadata.push((row.get(11)?, row.get(13)?));
                raw_notes.push(raw);
            }
        } else {
            let wanted = serde_json::to_string(&unique_tags)?;
            let wanted_count = unique_tags.len() as i64;
            let mut statement = self.connection.prepare_cached(
                "WITH matched(note_id) AS (
                     SELECT note_id FROM note_tags
                     WHERE tag_name IN (SELECT value FROM json_each(?1))
                     GROUP BY note_id
                     HAVING COUNT(*) = ?2
                 )
                 SELECT n.id, n.board_id, n.body, n.x, n.y, n.width, n.color, n.created_at,
                        n.author, n.group_id, n.connects, b.name, b.groups,
                        COALESCE(n.changed_at, n.created_at) AS changed
                 FROM matched m
                 JOIN notes n ON n.id = m.note_id
                 JOIN boards b ON b.id = n.board_id
                 WHERE NOT n.withdrawn AND n.trashed_at IS NULL AND NOT b.trashed
                 ORDER BY changed DESC, n.created_at DESC, n.rowid DESC",
            )?;
            let mut rows = statement.query(params![wanted, wanted_count])?;
            while let Some(row) = rows.next()? {
                let raw = raw_note_from_row(row)?;
                if raw.raw_group.is_some() && !board_groups.contains_key(&raw.note.board_id) {
                    let groups_json = row.get_ref(12)?.as_str().map_err(rusqlite::Error::from)?;
                    board_groups
                        .insert(raw.note.board_id.clone(), parse_board_groups(groups_json)?);
                }
                metadata.push((row.get(11)?, row.get(13)?));
                raw_notes.push(raw);
            }
        }
        hydrate_raw_notes(&self.connection, &mut raw_notes, &board_groups)?;
        Ok(raw_notes
            .into_iter()
            .zip(metadata)
            .map(|(raw, (board, changed_at))| TaggedNote {
                note: raw.note,
                board,
                changed_at,
            })
            .collect())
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
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        write_scope::run(&self.connection, |tx| {
            let ids_json = serde_json::to_string(ids)?;
            let mut loaded: HashMap<String, (String, bool, bool)> =
                HashMap::with_capacity(ids.len());
            {
                let mut stmt = tx.prepare_cached(
                    "SELECT n.id, n.board_id, COALESCE(b.trashed, 0),
                            EXISTS(SELECT 1 FROM note_tags nt
                                   WHERE nt.note_id = n.id AND nt.tag_name = ?2)
                     FROM notes n
                     LEFT JOIN boards b ON b.id = n.board_id
                     WHERE n.id IN (SELECT DISTINCT value FROM json_each(?1))
                       AND NOT n.withdrawn AND n.trashed_at IS NULL",
                )?;
                let mut rows = stmt.query(params![ids_json, name])?;
                while let Some(row) = rows.next()? {
                    loaded.insert(row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?));
                }
            }
            let mut tag_prepared = false;
            let mut changed_ids: Vec<&str> = Vec::with_capacity(ids.len());
            for id in ids {
                let Some((board_id, board_trashed, has_tag)) = loaded.get_mut(id) else {
                    return Err(Error::NoteNotFound(id.clone()));
                };
                if *board_trashed {
                    return Err(Error::BoardNotFound(board_id.clone()));
                }
                if present && !tag_prepared {
                    tags::normalize_new(&name)?;
                    let grouped: bool = tx
                        .prepare_cached(
                            "SELECT EXISTS(SELECT 1 FROM ticket_tag_definitions
                             WHERE tag_name = ?1 AND group_id IS NOT NULL)",
                        )?
                        .query_row([&name], |row| row.get(0))?;
                    if grouped && !kept {
                        return Err(Error::TagBecameGroupChoice);
                    }
                    tags::ensure_name(tx, &name)?;
                    tag_prepared = true;
                }
                if *has_tag != present {
                    *has_tag = present;
                    changed_ids.push(id.as_str());
                }
            }
            if changed_ids.is_empty() {
                return Ok(Vec::new());
            }
            let changed_json = serde_json::to_string(&changed_ids)?;
            if present {
                tx.prepare_cached(
                    "INSERT OR IGNORE INTO note_tags (note_id, tag_name)
                     SELECT value, ?2 FROM json_each(?1) ORDER BY key",
                )?
                .execute(params![changed_json, name])?;
            } else {
                tx.prepare_cached(
                    "DELETE FROM note_tags
                     WHERE tag_name = ?2 AND note_id IN (SELECT value FROM json_each(?1))",
                )?
                .execute(params![changed_json, name])?;
            }
            tx.prepare_cached(
                "UPDATE notes SET changed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )?
            .execute([&changed_json])?;

            let mut raw_notes: Vec<RawNoteRow> = Vec::with_capacity(changed_ids.len());
            let mut board_groups: HashMap<String, HashSet<String>> = HashMap::new();
            {
                let mut stmt = tx.prepare_cached(
                    "SELECT n.id, n.board_id, n.body, n.x, n.y, n.width, n.color, n.created_at,
                            n.author, n.group_id, n.connects, COALESCE(b.groups, '[]')
                     FROM notes n
                     LEFT JOIN boards b ON b.id = n.board_id
                     WHERE n.id IN (SELECT value FROM json_each(?1))
                       AND NOT n.withdrawn AND n.trashed_at IS NULL",
                )?;
                let mut rows = stmt.query([&changed_json])?;
                while let Some(row) = rows.next()? {
                    let raw = raw_note_from_row(row)?;
                    if raw.raw_group.is_some() && !board_groups.contains_key(&raw.note.board_id) {
                        let groups_json =
                            row.get_ref(11)?.as_str().map_err(rusqlite::Error::from)?;
                        board_groups
                            .insert(raw.note.board_id.clone(), parse_board_groups(groups_json)?);
                    }
                    raw_notes.push(raw);
                }
            }
            hydrate_raw_notes(tx, &mut raw_notes, &board_groups)?;
            let mut by_id: HashMap<String, Note> = raw_notes
                .into_iter()
                .map(|raw| (raw.note.id.clone(), raw.note))
                .collect();
            let mut changed = Vec::with_capacity(changed_ids.len());
            for id in changed_ids {
                let note = by_id
                    .remove(id)
                    .ok_or_else(|| Error::NoteNotFound(id.to_owned()))?;
                changed.push(note);
            }
            Ok(changed)
        })
    }
}
