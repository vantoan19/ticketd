//! What the person writes for the next Agent while the handover is pending, and how
//! the outgoing side ended, to read beside it. Only Continue sends the draft.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ChatHandover, read_one};
use crate::chats::{ChatAttachment, ChatAttachmentContent, attachments, invalid, log, trim};
use crate::{Error, Workspace};

/// The draft as it is saved now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverDraft {
    pub text: String,
    pub files: Vec<ChatAttachment>,
    /// See [`ChatHandover::draft_revision`].
    pub revision: i64,
}

/// How the outgoing side's newest Turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutgoingEnd {
    Finished,
    Stopped,
    Failed,
    /// It failed at a usage limit.
    Limit,
    /// No result was recorded.
    Lost,
}

/// Raises the revision of a pending handover and tells the Chat's views.
fn touch(connection: &Connection, handover_id: &str) -> Result<ChatHandover, Error> {
    let changed = connection.execute(
        "UPDATE chat_handovers SET draft_revision = draft_revision + 1
         WHERE id = ?1 AND settled_at IS NULL AND phase IN ('waiting', 'review')",
        [handover_id],
    )?;
    if changed == 0 {
        return Err(invalid("This handoff can no longer be edited."));
    }
    let handover = read_one(connection, "id = ?1", [handover_id])?
        .ok_or_else(|| invalid("that handoff was not found"))?;
    log(connection, &handover.chat_id, "chat", &handover.chat_id)?;
    trim(connection, &handover.chat_id)?;
    Ok(handover)
}

fn listed(connection: &Connection, handover_id: &str) -> Result<Vec<ChatAttachment>, Error> {
    let mut query = connection.prepare_cached(
        "SELECT id, name, media_type FROM chat_handover_files
         WHERE handover_id = ?1 ORDER BY position",
    )?;
    Ok(query
        .query_map([handover_id], |row| {
            Ok(ChatAttachment {
                id: row.get(0)?,
                name: row.get(1)?,
                media_type: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// The draft's files with their bytes, for the message Continue saves. They stay the
/// draft's until that message is accepted: it may come back unsent.
pub(super) fn contents(
    connection: &Connection,
    handover_id: &str,
) -> Result<Vec<ChatAttachmentContent>, Error> {
    let mut query = connection.prepare_cached(
        "SELECT name, media_type, bytes FROM chat_handover_files
         WHERE handover_id = ?1 ORDER BY position",
    )?;
    Ok(query
        .query_map([handover_id], attachments::read_content)?
        .collect::<Result<_, _>>()?)
}

/// The accepted message has its own copy.
pub(super) fn discard_files(connection: &Connection, handover_id: &str) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM chat_handover_files WHERE handover_id = ?1",
        [handover_id],
    )?;
    Ok(())
}

/// A new handover starts with what was written for one that was cancelled, unless that
/// may have been sent, or a later one was accepted or set aside.
pub(super) fn carry(connection: &Connection, chat_id: &str, to: &str) -> Result<(), Error> {
    let previous: Option<String> = connection
        .query_row(
            // A cancelled handover keeps its message only if it may have been sent.
            "SELECT CASE WHEN h.phase = 'cancelled' AND m.id IS NULL THEN h.id END
             FROM chat_handovers h LEFT JOIN chat_messages m ON m.id = h.message_id
             WHERE h.chat_id = ?1 AND h.id <> ?2 ORDER BY h.rowid DESC LIMIT 1",
            params![chat_id, to],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if let Some(previous) = previous {
        connection.execute(
            "UPDATE chat_handovers SET
                 draft = (SELECT draft FROM chat_handovers WHERE id = ?1)
             WHERE id = ?2",
            params![previous, to],
        )?;
        connection.execute(
            "UPDATE chat_handover_files SET handover_id = ?2 WHERE handover_id = ?1",
            params![previous, to],
        )?;
    }
    // Nothing else of an earlier handover is ever read again.
    connection.execute(
        "DELETE FROM chat_handover_files WHERE chat_id = ?1 AND handover_id <> ?2",
        params![chat_id, to],
    )?;
    Ok(())
}

impl Workspace {
    /// Keeps the instruction being written for the destination. The last save wins.
    pub fn save_chat_handover_draft(
        &mut self,
        handover_id: &str,
        draft: &str,
    ) -> Result<ChatHandover, Error> {
        self.chat_write(|connection| {
            let same: bool = connection
                .query_row(
                    "SELECT draft = ?2 FROM chat_handovers
                     WHERE id = ?1 AND settled_at IS NULL AND phase IN ('waiting', 'review')",
                    params![handover_id, draft],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(false);
            if same {
                return read_one(connection, "id = ?1", [handover_id])?
                    .ok_or_else(|| invalid("that handoff was not found"));
            }
            connection.execute(
                "UPDATE chat_handovers SET draft = ?2
                 WHERE id = ?1 AND settled_at IS NULL AND phase IN ('waiting', 'review')",
                params![handover_id, draft],
            )?;
            touch(connection, handover_id)
        })
    }

    /// Adds files to the draft, within the size one attachment may have.
    pub fn add_chat_handover_draft_files(
        &mut self,
        handover_id: &str,
        files: &[ChatAttachmentContent],
    ) -> Result<HandoverDraft, Error> {
        self.chat_write(|connection| {
            let limit = crate::attachments::upload_limit(connection)?;
            let chat_id = touch(connection, handover_id)?.chat_id;
            for file in files {
                file.ensure_fits(limit)?;
                connection.execute(
                    "INSERT INTO chat_handover_files
                         (id, handover_id, chat_id, position, name, media_type, bytes)
                     SELECT ?1, ?2, ?3, COALESCE(MAX(position), -1) + 1, ?4, ?5, ?6
                     FROM chat_handover_files WHERE handover_id = ?2",
                    params![
                        Uuid::new_v4().to_string(),
                        handover_id,
                        chat_id,
                        file.name(),
                        file.media_type(),
                        file.bytes()
                    ],
                )?;
            }
            Ok(())
        })?;
        self.chat_handover_draft(handover_id)
    }

    pub fn remove_chat_handover_draft_file(
        &mut self,
        handover_id: &str,
        file_id: &str,
    ) -> Result<HandoverDraft, Error> {
        self.chat_write(|connection| {
            let removed = connection.execute(
                "DELETE FROM chat_handover_files WHERE handover_id = ?1 AND id = ?2",
                params![handover_id, file_id],
            )?;
            if removed > 0 {
                touch(connection, handover_id)?;
            }
            Ok(())
        })?;
        self.chat_handover_draft(handover_id)
    }

    pub fn chat_handover_draft(&self, handover_id: &str) -> Result<HandoverDraft, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let handover = read_one(connection, "id = ?1", [handover_id])?
                .ok_or_else(|| invalid("that handoff was not found"))?;
            Ok(HandoverDraft {
                text: handover.draft,
                files: listed(connection, handover_id)?,
                revision: handover.draft_revision,
            })
        })
    }

    /// `None` while a Turn runs, and in a Chat that never had one.
    pub fn chat_outgoing_end(&self, chat_id: &str) -> Result<Option<OutgoingEnd>, Error> {
        let newest: Option<(String, Option<String>)> = self
            .connection
            .prepare_cached(
                "SELECT state, problem FROM chat_turns
                 WHERE chat_id = ?1 ORDER BY position DESC LIMIT 1",
            )?
            .query_row([chat_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(newest.and_then(|(state, problem)| match state.as_str() {
            "completed" => Some(OutgoingEnd::Finished),
            "interrupted" => Some(OutgoingEnd::Stopped),
            "failed" if problem.as_deref() == Some("quota_exhausted") => Some(OutgoingEnd::Limit),
            "failed" => Some(OutgoingEnd::Failed),
            "unknown" => Some(OutgoingEnd::Lost),
            _ => None,
        }))
    }
}
