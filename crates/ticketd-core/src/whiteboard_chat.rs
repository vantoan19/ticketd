//! The Whiteboard notes that go with a Chat message. They are kept as they were
//! when the message was saved, so a queued or sent message never changes. Chats
//! are device-local, and so are these.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{ChatAttachmentContent, Error, Workspace, embedded_attachments, write_scope};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "whiteboards.chat-notes",
        requires: &["whiteboards.hide"],
        apply: |tx| {
            // Keyed by the request that saves the input, which has no message yet.
            Ok(tx.execute_batch(
                "CREATE TABLE chat_input_notes (
                     id TEXT PRIMARY KEY NOT NULL,
                     request_id TEXT NOT NULL,
                     chat_id TEXT NOT NULL,
                     position INTEGER NOT NULL,
                     note_id TEXT NOT NULL,
                     board_id TEXT NOT NULL,
                     board_name TEXT NOT NULL,
                     body TEXT NOT NULL,
                     color TEXT
                 );
                 CREATE INDEX chat_input_notes_chat ON chat_input_notes(chat_id, request_id);
                 CREATE TABLE chat_boards (chat_id TEXT PRIMARY KEY NOT NULL, board_id TEXT NOT NULL);",
            )?)
        },
        tables: &[
            Table::omitted(
                "chat_input_notes",
                "device-local notes each Chat input shared",
                Unchanged,
            ),
            Table::omitted(
                "chat_boards",
                "device-local board each Chat was started beside",
                Unchanged,
            ),
        ],
    }],
};

/// A note as one message shared it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedNote {
    pub note_id: String,
    pub board_id: String,
    pub body: String,
    pub color: Option<String>,
    /// The note says something else now.
    pub changed: bool,
    /// The note is no longer on a board.
    pub gone: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSharedNotes {
    pub message_id: String,
    pub notes: Vec<SharedNote>,
}

struct Kept {
    request_id: String,
    message_id: Option<String>,
    board_name: String,
    note: SharedNote,
}

fn kept(c: &Connection, chat_id: &str) -> Result<Vec<Kept>, Error> {
    let mut statement = c.prepare_cached(
        "SELECT s.request_id, r.outcome, s.board_name, s.note_id, s.board_id, s.body, s.color,
                n.body IS NOT s.body, n.id IS NULL OR b.trashed OR n.trashed_at IS NOT NULL
         FROM chat_input_notes s
         LEFT JOIN request_outcomes r ON r.id = s.request_id
         LEFT JOIN notes n ON n.id = s.note_id AND NOT n.withdrawn
         LEFT JOIN boards b ON b.id = n.board_id
         WHERE s.chat_id = ?1 ORDER BY s.rowid",
    )?;
    let rows = statement.query_map([chat_id], |row| {
        let outcome: Option<String> = row.get(1)?;
        let message_id = outcome.and_then(|value| serde_json::from_str::<String>(&value).ok());
        let gone: bool = row.get(8)?;
        Ok(Kept {
            request_id: row.get(0)?,
            message_id,
            board_name: row.get(2)?,
            note: SharedNote {
                note_id: row.get(3)?,
                board_id: row.get(4)?,
                body: row.get(5)?,
                color: row.get(6)?,
                changed: !gone && row.get(7)?,
                gone,
            },
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The board a Chat was started beside, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatBoard {
    pub id: String,
    pub name: String,
    pub trashed: bool,
}

impl Workspace {
    /// Remember the board a new Chat was started beside, so its agent is told
    /// which one "the board" is, also with no notes shared.
    pub fn set_chat_board(&mut self, chat_id: &str, board_id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO chat_boards (chat_id, board_id) VALUES (?1, ?2)",
                params![chat_id, board_id],
            )?;
            Ok(())
        })
    }

    pub fn chat_board(&self, chat_id: &str) -> Result<Option<ChatBoard>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT b.id, b.name, b.trashed FROM chat_boards c
                 JOIN boards b ON b.id = c.board_id WHERE c.chat_id = ?1",
                [chat_id],
                |row| {
                    Ok(ChatBoard {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        trashed: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Keeps these notes, as they are now, for the input `request_id` will save.
    /// Repeating the request keeps what the first one did.
    pub fn prepare_chat_input_notes(
        &mut self,
        request_id: &str,
        chat_id: &str,
        note_ids: &[String],
    ) -> Result<(), Error> {
        self.prepare_edited_input_notes(request_id, chat_id, note_ids, chat_id, &[])
    }

    /// The same for an input that edits `messages` of `source_chat_id`: a note
    /// one of them shared is kept as it was then.
    pub fn prepare_edited_input_notes(
        &mut self,
        request_id: &str,
        chat_id: &str,
        note_ids: &[String],
        source_chat_id: &str,
        messages: &[String],
    ) -> Result<(), Error> {
        let mut shared = Vec::new();
        if !messages.is_empty() {
            for kept in kept(&self.connection, source_chat_id)? {
                if kept
                    .message_id
                    .as_ref()
                    .is_some_and(|id| messages.contains(id))
                {
                    shared.push(kept);
                }
            }
        }
        write_scope::run(&self.connection, |tx| {
            let known: Vec<String> = tx
                .prepare(
                    "SELECT note_id FROM chat_input_notes WHERE request_id = ?1 ORDER BY position",
                )?
                .query_map([request_id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            if !known.is_empty() {
                return if known == note_ids {
                    Ok(())
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            for (position, note_id) in note_ids.iter().enumerate() {
                let id = Uuid::new_v4().to_string();
                let added = match shared.iter().find(|kept| kept.note.note_id == *note_id) {
                    Some(Kept {
                        board_name, note, ..
                    }) => tx.execute(
                        "INSERT INTO chat_input_notes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            id,
                            request_id,
                            chat_id,
                            position,
                            note_id,
                            note.board_id,
                            board_name,
                            note.body,
                            note.color
                        ],
                    )?,
                    None => tx.execute(
                        "INSERT INTO chat_input_notes
                         SELECT ?1, ?2, ?3, ?4, n.id, b.id, b.name, n.body, n.color
                         FROM notes n JOIN boards b ON b.id = n.board_id
                         WHERE n.id = ?5 AND NOT n.withdrawn AND n.trashed_at IS NULL
                           AND NOT b.trashed",
                        params![id, request_id, chat_id, position, note_id],
                    )?,
                };
                if added == 0 {
                    return Err(Error::NoteNotFound(note_id.clone()));
                }
                let body: String = tx.query_row(
                    "SELECT body FROM chat_input_notes WHERE id = ?1",
                    [&id],
                    |row| row.get(0),
                )?;
                // Keeps the snapshot's pictures in use.
                embedded_attachments::index(tx, &id, &body)?;
            }
            Ok(())
        })
    }

    /// The notes each message of a Chat shared, in the order they were given.
    pub fn chat_shared_notes(&self, chat_id: &str) -> Result<Vec<ChatSharedNotes>, Error> {
        self.read(|workspace| {
            let mut messages: Vec<ChatSharedNotes> = Vec::new();
            let mut last: Option<(String, bool)> = None;
            for Kept {
                request_id,
                message_id,
                note,
                ..
            } in kept(&workspace.connection, chat_id)?
            {
                if last
                    .as_ref()
                    .is_none_or(|(request, _)| *request != request_id)
                {
                    last = Some((request_id, message_id.is_some()));
                    if let Some(message_id) = message_id {
                        messages.push(ChatSharedNotes {
                            message_id,
                            notes: Vec::new(),
                        });
                    }
                }
                if last.as_ref().is_some_and(|(_, saved)| *saved)
                    && let Some(message) = messages.last_mut()
                {
                    message.notes.push(note);
                }
            }
            Ok(messages)
        })
    }

    /// The Chats on this device that added, rewrote or were given a note, the one
    /// that wrote its current text first.
    pub fn note_chats(&self, note_id: &str) -> Result<Vec<String>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT chat_id FROM (
                 SELECT chat_id, -current AS shared FROM note_chat_origins WHERE note_id = ?1
                 UNION ALL
                 SELECT chat_id, rowid FROM chat_input_notes WHERE note_id = ?1
             ) GROUP BY chat_id ORDER BY min(shared)",
        )?;
        let chats = statement.query_map([note_id], |row| row.get(0))?;
        Ok(chats.collect::<Result<_, _>>()?)
    }

    /// What the harness is told about a message's notes, with their pictures;
    /// `None` when it shared none.
    pub fn chat_input_note_context(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Option<(String, Vec<ChatAttachmentContent>)>, Error> {
        let request_ids: Vec<String> = {
            let mut statement = self.connection.prepare_cached(
                "SELECT s.request_id, r.outcome
                 FROM (SELECT DISTINCT request_id FROM chat_input_notes WHERE chat_id = ?1) s
                 JOIN request_outcomes r ON r.id = s.request_id",
            )?;
            let mut rows = statement.query([chat_id])?;
            let mut matched = Vec::new();
            while let Some(row) = rows.next()? {
                let outcome: String = row.get(1)?;
                if serde_json::from_str::<String>(&outcome).ok().as_deref() == Some(message_id) {
                    matched.push(row.get(0)?);
                }
            }
            matched
        };
        if request_ids.is_empty() {
            return Ok(None);
        }
        let shared: Vec<(String, String, String, String)> = match request_ids.as_slice() {
            [request_id] => {
                let mut statement = self.connection.prepare_cached(
                    "SELECT board_name, note_id, board_id, body
                     FROM chat_input_notes
                     WHERE chat_id = ?1 AND request_id = ?2
                     ORDER BY rowid",
                )?;
                statement
                    .query_map(params![chat_id, request_id], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<Result<_, _>>()?
            }
            _ => {
                let ids_json = serde_json::to_string(&request_ids)?;
                let mut statement = self.connection.prepare_cached(
                    "SELECT board_name, note_id, board_id, body
                     FROM chat_input_notes
                     WHERE chat_id = ?1 AND request_id IN (SELECT value FROM json_each(?2))
                     ORDER BY rowid",
                )?;
                statement
                    .query_map(params![chat_id, ids_json], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<Result<_, _>>()?
            }
        };
        if shared.is_empty() {
            return Ok(None);
        }
        let mut text = String::from(
            "The person shared these Whiteboard notes with this message, as they were then.",
        );
        let mut pictures = Vec::new();
        let mut left_out = false;
        let mut notes = String::new();
        let mut upload_limit: Option<u64> = None;
        for (board_name, note_id, board_id, body) in shared {
            notes.push_str(&format!(
                "\n\nNote {note_id} on the board \"{board_name}\" (board {board_id}):\n{body}"
            ));
            for uri in embedded_attachments::destinations_in_order(&body) {
                let target = uri.rsplit('/').next().unwrap_or_default();
                let (id, _) = embedded_attachments::attachment_reference(target);
                let limit = match upload_limit {
                    Some(limit) => limit,
                    None => match self.attachment_upload_limit() {
                        Ok(limit) => {
                            upload_limit = Some(limit);
                            limit
                        }
                        Err(_) => {
                            left_out = true;
                            continue;
                        }
                    },
                };
                // A file kept only in Drive, or gone, stays a link in the text.
                match self.note_picture(id, limit) {
                    Some(picture) => pictures.push(picture),
                    None => left_out = true,
                }
            }
        }
        if !pictures.is_empty() {
            text.push_str(if left_out {
                " The pictures that could be read are attached."
            } else {
                " Their pictures are attached."
            });
        }
        text.push_str(&notes);
        Ok(Some((text, pictures)))
    }

    fn note_picture(&self, id: &str, limit: u64) -> Option<ChatAttachmentContent> {
        let attachment = self.attachment_content(id).ok()?;
        crate::attachments::require_native_openable(&attachment).ok()?;
        let (_, mut file) =
            crate::attachment_previews::open_snapshot(&self.connection, &attachment).ok()?;
        if attachment.size_bytes.is_some_and(|size| size > limit) {
            return None;
        }
        let mut bytes = Vec::with_capacity(
            attachment
                .size_bytes
                .and_then(|size| usize::try_from(size.min(limit)).ok())
                .unwrap_or(0),
        );
        std::io::Read::read_to_end(&mut file, &mut bytes).ok()?;
        let picture =
            ChatAttachmentContent::from_bytes(&attachment.original_filename, "", bytes, limit)
                .ok()?;
        picture.is_image().then_some(picture)
    }
}
