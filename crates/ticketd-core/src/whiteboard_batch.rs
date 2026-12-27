//! Whiteboard changes made in one write, all or none: what the command line
//! sends. Each operation is one of the board's own changes; this module only
//! runs them together and marks what an agent wrote.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::whiteboard_trash::writable;
use crate::whiteboards::{Writer, apply, attribute, read_note};
use crate::{Error, MoveTarget, NewNote, Note, NoteChange, Place, Workspace};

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
        let harness = match crate::history::clean_agent(agent) {
            Some(name) => Some(name.to_owned()),
            None => crate::chats::origin_chat(&self.connection)?.map(|chat| chat.0),
        };
        let chat_id = crate::chats::writer_chat(&self.connection)?;
        let writer = harness.map(|harness| Writer { harness, chat_id });
        self.in_write_scope(|workspace| {
            let mut names = Names::default();
            operations
                .into_iter()
                .enumerate()
                .map(|(index, operation)| {
                    workspace
                        .apply_board_operation(operation, writer.as_ref(), &mut names)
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
        writer: Option<&Writer>,
        names: &mut Names,
    ) -> Result<BoardOperationResult, Error> {
        Ok(match operation {
            BoardOperation::CreateBoard { name, title } => {
                let board = self.create_board(&title)?;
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
                let place = match (x, y) {
                    (Some(x), Some(y)) => Place::At { x, y },
                    (None, None) => Place::Free {
                        after: None,
                        view_width: None,
                    },
                    _ => {
                        return Err(Error::InvalidBatch(
                            "give both x and y, or neither to take free space".into(),
                        ));
                    }
                };
                let note = self.add_note(
                    &names.get(&board)?,
                    NewNote {
                        body,
                        place,
                        tags,
                        from: None,
                        copy_of: None,
                    },
                )?;
                if width.is_some() || color.is_some() {
                    self.change_notes(vec![NoteChange {
                        id: note.id.clone(),
                        width,
                        color,
                        ..Default::default()
                    }])?;
                }
                if let Some(writer) = writer {
                    let chat = writer.chat_id.as_deref();
                    attribute(&self.connection, &note.id, &writer.harness, chat)?;
                }
                names.keep(name, &note.id)?;
                vec![note].into()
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
                let changed = apply(&self.connection, &change, writer).map_err(|error| {
                    match error {
                        Error::NoteChanged => Error::BatchNamed {
                            message: format!(
                                "this note changed since the text the edit was based on. Read it \
                                 again with `ticketd board note {id}`, redo the edit on its \
                                 current body, and send that body as `was` (--was-file)"
                            ),
                            source: Box::new(Error::NoteChanged),
                        },
                        other => other,
                    }
                })?;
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
                self.written(&ids)?
            }
            BoardOperation::Group { name, notes, title } => {
                let ids = names.all(&notes)?;
                let group = self.group_notes(&ids)?;
                if let Some(title) = title {
                    let board = read_note(&self.connection, &ids[0])?.board_id;
                    self.rename_group(&board, &group.id, &title)?;
                }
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
                self.written(&ids)?
            }
            BoardOperation::Trash { notes } => self.trash(&names.all(&notes)?, true)?,
            BoardOperation::Restore { notes } => self.trash(&names.all(&notes)?, false)?,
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
