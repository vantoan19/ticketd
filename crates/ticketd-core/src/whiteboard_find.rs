//! Finding notes across boards, and moving them between boards (ADR 0065).

use std::sync::OnceLock;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::whiteboard_arrangement::set_connectors;
use crate::whiteboard_trash::writable;
use crate::whiteboards::{Note, free_spots, insert_board, note_columns, note_from_row};
use crate::{Error, Workspace, write_scope};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A board whose name has the words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardMatch {
    pub id: String,
    pub name: String,
    /// Every note on the board.
    pub count: i64,
    pub changed_at: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A note with the words: the line that has them, never its whole text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteMatch {
    pub id: String,
    pub board_id: String,
    /// Its board's name.
    pub board: String,
    /// The first written line with the words, without Markdown marks.
    pub line: String,
    pub changed_at: String,
    pub tags: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WhiteboardMatches {
    pub boards: Vec<BoardMatch>,
    /// The note written last comes first.
    pub notes: Vec<NoteMatch>,
}

/// Where notes move to.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MoveTarget {
    Board {
        id: String,
    },
    /// A board made by the move.
    New {
        name: String,
    },
}

/// Where one note lay.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotePlace {
    pub id: String,
    pub board_id: String,
    pub x: i64,
    pub y: i64,
    pub group: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connector {
    pub from: String,
    pub to: String,
}

/// A move, with what it takes to take it back.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteMove {
    pub board_id: String,
    pub board_name: String,
    /// The move made the board.
    pub created: bool,
    pub before: Vec<NotePlace>,
    pub after: Vec<NotePlace>,
    /// The connectors to notes left behind, which the move removed.
    pub cut: Vec<Connector>,
}

/// The written lines of a note's Markdown, as words. A picture's description
/// counts only when nothing else is written.
fn plain_lines(markdown: &str) -> Vec<String> {
    let (mut lines, mut described) = (Vec::new(), Vec::new());
    let (mut line, mut picture) = (String::new(), 0);
    let flush = |line: &mut String, into: &mut Vec<String>| {
        let text = std::mem::take(line);
        let text = text.trim();
        if !text.is_empty() {
            into.push(text.to_owned());
        }
    };
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::Image { .. }) => {
                flush(&mut line, &mut lines);
                picture += 1;
            }
            Event::End(TagEnd::Image) => {
                flush(&mut line, &mut described);
                picture -= 1;
            }
            // Marks inside a line.
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
            | Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                // A code block's text holds several lines.
                for (index, part) in text.split('\n').enumerate() {
                    if index > 0 {
                        flush(&mut line, &mut lines);
                    }
                    line.push_str(part);
                }
            }
            _ if picture > 0 => {}
            _ => flush(&mut line, &mut lines),
        }
    }
    flush(&mut line, &mut lines);
    if lines.is_empty() { described } else { lines }
}

/// A long line starts shortly before the words, so a row can show them.
fn around(line: &str, words: &str) -> String {
    let lower = line.to_lowercase();
    let before = lower
        .find(words)
        .map_or(0, |at| lower[..at].chars().count());
    let skip = before.saturating_sub(100);
    let shown: String = line.chars().skip(skip).take(300).collect();
    if skip == 0 {
        return shown;
    }
    let from = shown.find(' ').map_or(0, |at| at + 1);
    format!("…{}", &shown[from..])
}

/// Zero-allocation ASCII case-insensitive subsequence scan. Because CommonMark code spans
/// normalize line endings to spaces, an ASCII space in `needle_lower` also matches `\n`/`\r`.
fn ascii_subsequence_icase(haystack: &[u8], needle_lower: &[u8]) -> bool {
    let mut needle = needle_lower.iter().copied();
    let Some(mut wanted) = needle.next() else {
        return true;
    };
    for &byte in haystack {
        let matched = if wanted == b' ' {
            matches!(byte, b' ' | b'\n' | b'\r')
        } else {
            byte.to_ascii_lowercase() == wanted
        };
        if matched {
            match needle.next() {
                Some(next) => wanted = next,
                None => return true,
            }
        }
    }
    false
}

/// When a note was last written or arranged here.
const CHANGED: &str = "COALESCE(changed_at, created_at)";

impl Workspace {
    /// Board names and every note's text across boards that are in use. Empty
    /// words find nothing.
    // ponytail: every note's Markdown is read and matched on each search; an FTS
    // table over the plain lines when a Workspace holds enough notes to notice.
    pub fn search_whiteboards(&self, query: &str) -> Result<WhiteboardMatches, Error> {
        let words = query.trim().to_lowercase();
        let mut found = WhiteboardMatches::default();
        if words.is_empty() {
            return Ok(found);
        }
        let boards = self.boards()?;
        if boards.is_empty() {
            return Ok(found);
        }
        let board_by_id: std::collections::HashMap<&str, &crate::Board> = boards
            .iter()
            .map(|board| (board.id.as_str(), board))
            .collect();
        let matching_board_ids: Vec<&str> = boards
            .iter()
            .filter(|board| board.name.to_lowercase().contains(&words))
            .map(|board| board.id.as_str())
            .collect();
        if !matching_board_ids.is_empty() {
            let ids_json = serde_json::to_string(&matching_board_ids)?;
            let mut totals_by_board: std::collections::HashMap<String, (i64, Option<String>)> =
                std::collections::HashMap::with_capacity(matching_board_ids.len());
            let mut totals = self.connection.prepare_cached(&format!(
                "SELECT board_id, COUNT(*), MAX({CHANGED})
                   FROM notes
                  WHERE board_id IN (SELECT value FROM json_each(?1))
                    AND NOT withdrawn AND trashed_at IS NULL
                  GROUP BY board_id"
            ))?;
            let mut rows = totals.query([ids_json])?;
            while let Some(row) = rows.next()? {
                totals_by_board.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
            }
            for board in &boards {
                if !board.name.to_lowercase().contains(&words) {
                    continue;
                }
                let (count, changed) = totals_by_board.remove(&board.id).unwrap_or((0, None));
                found.boards.push(BoardMatch {
                    id: board.id.clone(),
                    name: board.name.clone(),
                    count,
                    changed_at: changed.unwrap_or_else(|| board.created_at.clone()),
                });
            }
        }
        let active_board_ids_json = serde_json::to_string(
            &boards
                .iter()
                .map(|board| board.id.as_str())
                .collect::<Vec<_>>(),
        )?;
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT id, board_id, body, {CHANGED} AS changed
               FROM notes
              WHERE board_id IN (SELECT value FROM json_each(?1))
                AND NOT withdrawn AND trashed_at IS NULL
              ORDER BY changed DESC, created_at DESC, rowid DESC"
        ))?;
        let words_ascii = words.is_ascii();
        let mut rows = statement.query([active_board_ids_json])?;
        while let Some(row) = rows.next()? {
            let board_id = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            let Some(board) = board_by_id.get(board_id) else {
                continue;
            };
            let body = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
            // Sound zero-alloc pre-checks before Markdown parsing.
            if words_ascii && body.is_ascii() && !body.contains('&') {
                if !ascii_subsequence_icase(body.as_bytes(), words.as_bytes()) {
                    continue;
                }
                if !body
                    .as_bytes()
                    .iter()
                    .any(|&b| matches!(b, b'*' | b'_' | b'`' | b'[' | b'~' | b'\\' | b'<'))
                    && !body
                        .as_bytes()
                        .windows(words.len())
                        .any(|window| window.eq_ignore_ascii_case(words.as_bytes()))
                {
                    continue;
                }
            } else if !body
                .as_bytes()
                .iter()
                .any(|&b| matches!(b, b'*' | b'_' | b'`' | b'[' | b'~' | b'\\' | b'&' | b'<'))
                && !body.to_lowercase().contains(&words)
            {
                continue;
            }
            let Some(line) = plain_lines(body)
                .into_iter()
                .find(|line| line.to_lowercase().contains(&words))
            else {
                continue;
            };
            found.notes.push(NoteMatch {
                id: row.get(0)?,
                board_id: board_id.to_owned(),
                board: board.name.clone(),
                line: around(&line, &words),
                changed_at: row.get(3)?,
                tags: Vec::new(),
            });
        }
        drop(rows);
        drop(statement);
        if !found.notes.is_empty() {
            let note_ids_json = serde_json::to_string(
                &found
                    .notes
                    .iter()
                    .map(|note| note.id.as_str())
                    .collect::<Vec<_>>(),
            )?;
            let mut tags_by_note: std::collections::HashMap<String, Vec<String>> =
                std::collections::HashMap::with_capacity(found.notes.len());
            let mut tag_stmt = self.connection.prepare_cached(
                "SELECT note_id, tag_name FROM note_tags
                  WHERE note_id IN (SELECT value FROM json_each(?1))
                  ORDER BY note_id, rowid",
            )?;
            let mut tag_rows = tag_stmt.query([note_ids_json])?;
            while let Some(row) = tag_rows.next()? {
                tags_by_note
                    .entry(row.get(0)?)
                    .or_default()
                    .push(row.get(1)?);
            }
            for note in &mut found.notes {
                if let Some(tags) = tags_by_note.remove(&note.id) {
                    note.tags = tags;
                }
            }
        }
        Ok(found)
    }

    /// Move notes of one board to another, or to a new one, all or none. Each
    /// takes the next free place there in reading order, in the order given,
    /// and leaves its group; connectors to notes left behind are removed. Nothing
    /// else about a note changes, and no note already there moves.
    pub fn move_notes(&mut self, ids: &[String], target: MoveTarget) -> Result<NoteMove, Error> {
        static LOAD_SQL: OnceLock<String> = OnceLock::new();
        write_scope::run(&self.connection, |tx| {
            let mut ids = ids.to_vec();
            let mut seen = std::collections::HashSet::new();
            ids.retain(|id| seen.insert(id.clone()));
            if ids.is_empty() {
                return Err(Error::NotesNotOnOneBoard);
            }
            let ids_json = serde_json::to_string(&ids)?;
            let load_sql = LOAD_SQL.get_or_init(|| {
                format!(
                    "SELECT {}, notes.group_id AS stored_group_id
                     FROM (SELECT key AS ord, value AS target_id FROM json_each(?1)) j
                     JOIN notes
                       ON notes.id = j.target_id AND NOT notes.withdrawn AND notes.trashed_at IS NULL
                     ORDER BY j.ord",
                    note_columns()
                )
            });
            let loaded: Vec<(Note, Option<String>)> = {
                let mut statement = tx.prepare_cached(load_sql)?;
                statement
                    .query_map([&ids_json], |row| {
                        Ok((note_from_row(row)?, row.get("stored_group_id")?))
                    })?
                    .collect::<Result<_, _>>()?
            };
            if loaded.len() != ids.len() {
                let present: std::collections::HashSet<&str> =
                    loaded.iter().map(|(note, _)| note.id.as_str()).collect();
                if let Some(missing) = ids.iter().find(|id| !present.contains(id.as_str())) {
                    return Err(Error::NoteNotFound(missing.clone()));
                }
            }
            let Some((first, _)) = loaded.first() else {
                return Err(Error::NotesNotOnOneBoard);
            };
            if !loaded
                .iter()
                .all(|(note, _)| note.board_id == first.board_id)
            {
                return Err(Error::NotesNotOnOneBoard);
            }
            let mut notes = Vec::with_capacity(loaded.len());
            let mut stored_groups = Vec::with_capacity(loaded.len());
            for (note, group) in loaded {
                notes.push(note);
                stored_groups.push(group);
            }
            writable(tx, &notes[0].board_id)?;
            let created = matches!(target, MoveTarget::New { .. });
            let (board_id, board_name) = match target {
                MoveTarget::New { name } => {
                    let board = insert_board(tx, &name)?;
                    (board.id, board.name)
                }
                MoveTarget::Board { id } => {
                    let name = board_name_of(tx, &id)?;
                    if id == notes[0].board_id {
                        return Err(Error::BoardNotFound(id));
                    }
                    (id, name)
                }
            };
            let spots = free_spots(tx, &board_id, &notes)?;
            let mut before = Vec::with_capacity(notes.len());
            let mut after = Vec::with_capacity(notes.len());
            for ((note, group), (x, y)) in notes.iter().zip(stored_groups).zip(spots) {
                before.push(NotePlace {
                    id: note.id.clone(),
                    board_id: note.board_id.clone(),
                    x: note.x,
                    y: note.y,
                    group,
                });
                after.push(NotePlace {
                    id: note.id.clone(),
                    board_id: board_id.clone(),
                    x,
                    y,
                    group: None,
                });
            }
            let cut = crossing(tx, &ids_json)?;
            put_notes(tx, &after)?;
            let cut_pairs: Vec<(&str, &str)> = cut
                .iter()
                .map(|connector| (connector.from.as_str(), connector.to.as_str()))
                .collect();
            set_connectors(tx, &cut_pairs, false)?;
            Ok(NoteMove {
                board_id,
                board_name,
                created,
                before,
                after,
                cut,
            })
        })
    }

    /// Take a move back (`undone`) or do it again: places, groups, connectors
    /// and the board it made, all or none.
    pub fn set_note_move(&mut self, moved: &NoteMove, undone: bool) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            // A board the move made goes with it, and comes back with it.
            if moved.created {
                tx.execute(
                    "UPDATE boards SET withdrawn = ?2 WHERE id = ?1",
                    params![moved.board_id, undone],
                )?;
            }
            let places = if undone { &moved.before } else { &moved.after };
            if !places.is_empty() {
                let place_ids: Vec<&str> = places.iter().map(|place| place.id.as_str()).collect();
                let place_ids_json = serde_json::to_string(&place_ids)?;
                let mut note_boards: std::collections::HashMap<String, String> =
                    std::collections::HashMap::with_capacity(places.len());
                {
                    let mut stmt = tx.prepare_cached(
                        "SELECT id, board_id FROM notes
                         WHERE id IN (SELECT DISTINCT value FROM json_each(?1))
                           AND NOT withdrawn AND trashed_at IS NULL",
                    )?;
                    let mut rows = stmt.query([&place_ids_json])?;
                    while let Some(row) = rows.next()? {
                        note_boards.insert(row.get(0)?, row.get(1)?);
                    }
                }
                let mut board_ids: std::collections::HashSet<&str> =
                    std::collections::HashSet::new();
                for board_id in note_boards.values() {
                    board_ids.insert(board_id.as_str());
                }
                for place in places {
                    board_ids.insert(place.board_id.as_str());
                }
                let mut trashed_boards: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                if !board_ids.is_empty() {
                    let board_ids_vec: Vec<&str> = board_ids.into_iter().collect();
                    let board_ids_json = serde_json::to_string(&board_ids_vec)?;
                    let mut stmt = tx.prepare_cached(
                        "SELECT id FROM boards
                         WHERE id IN (SELECT value FROM json_each(?1)) AND trashed",
                    )?;
                    let mut rows = stmt.query([&board_ids_json])?;
                    while let Some(row) = rows.next()? {
                        trashed_boards.insert(row.get(0)?);
                    }
                }
                for place in places {
                    let Some(current_board) = note_boards.get_mut(&place.id) else {
                        return Err(Error::NoteNotFound(place.id.clone()));
                    };
                    if trashed_boards.contains(current_board.as_str()) {
                        return Err(Error::BoardNotFound(current_board.clone()));
                    }
                    if trashed_boards.contains(place.board_id.as_str()) {
                        return Err(Error::BoardNotFound(place.board_id.clone()));
                    }
                    current_board.clone_from(&place.board_id);
                }
                put_notes(tx, places)?;
            }
            let cut_pairs: Vec<(&str, &str)> = moved
                .cut
                .iter()
                .map(|connector| (connector.from.as_str(), connector.to.as_str()))
                .collect();
            set_connectors(tx, &cut_pairs, undone)?;
            Ok(())
        })
    }
}

fn board_name_of(tx: &Connection, id: &str) -> Result<String, Error> {
    use rusqlite::OptionalExtension;
    tx.query_row(
        "SELECT name FROM boards WHERE id = ?1 AND NOT trashed",
        [id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::BoardNotFound(id.to_owned()))
}

/// The stored connectors with one end among `ids` and the other not.
fn crossing(tx: &Connection, ids_json: &str) -> Result<Vec<Connector>, Error> {
    let mut statement = tx.prepare_cached(
        "WITH moved(id) AS MATERIALIZED (SELECT value FROM json_each(?1))
         SELECT n.id, c.value FROM notes n, json_each(n.connects) c
         WHERE n.connects <> '[]'
           AND (n.id IN (SELECT id FROM moved)) != (c.value IN (SELECT id FROM moved))
         ORDER BY n.id, c.value",
    )?;
    Ok(statement
        .query_map([ids_json], |row| {
            Ok(Connector {
                from: row.get(0)?,
                to: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn put_notes(tx: &Connection, places: &[NotePlace]) -> Result<(), Error> {
    if places.is_empty() {
        return Ok(());
    }
    let mut statement = tx.prepare_cached(
        "UPDATE notes SET board_id = ?2, x = ?3, y = ?4, group_id = ?5,
                changed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE id = ?1",
    )?;
    for place in places {
        statement.execute(params![
            place.id,
            place.board_id,
            place.x,
            place.y,
            place.group
        ])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_words_without_markdown_marks() {
        assert_eq!(
            plain_lines("## Sample **pack**\n- [Kozo Mill](https://x.test) `80 g`\nwarm *paper*"),
            ["Sample pack", "Kozo Mill 80 g", "warm paper"]
        );
        assert_eq!(
            plain_lines("![High tide](ticketd://a/b)\nWhich one?"),
            ["Which one?"]
        );
        assert_eq!(plain_lines("![High tide](ticketd://a/b)"), ["High tide"]);
    }

    #[test]
    fn a_long_line_starts_near_the_words() {
        let line = format!("{}paper costs", "word ".repeat(40));
        let shown = around(&line, "paper");
        assert!(shown.starts_with('…') && shown.ends_with("word paper costs"));
        assert_eq!(
            around("Kraft paper scuffs.", "paper"),
            "Kraft paper scuffs."
        );
    }

    #[test]
    fn ascii_subsequence_preserves_markdown_and_code_span_matches() {
        assert!(ascii_subsequence_icase(b"**Pa**per", b"paper"));
        assert!(!ascii_subsequence_icase(b"**Kozo** mill", b"paper"));
        // Code spans turn embedded newlines into spaces.
        let code_span = "`foo\nbar`";
        assert!(ascii_subsequence_icase(code_span.as_bytes(), b"foo bar"));
        assert!(
            plain_lines(code_span)
                .iter()
                .any(|line| line.to_lowercase().contains("foo bar"))
        );
    }
}
