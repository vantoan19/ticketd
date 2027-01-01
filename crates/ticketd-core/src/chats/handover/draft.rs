//! The files of a handover's message, and how the outgoing side ended, to read beside
//! it.

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::chats::{ChatAttachment, ChatAttachmentContent, attachments};
use crate::{Error, Workspace};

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

/// The files with their bytes, for the message the claim saves. They stay the
/// handover's until that message is accepted: it may come back unsent.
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

impl Workspace {
    /// A file of the Chat's open handover, for the person's own window. An Agent's
    /// reads go through `chat_attachment_content`, which never sees these.
    pub(crate) fn open_handover_file(
        &self,
        chat_id: &str,
        file_id: &str,
    ) -> Result<Option<ChatAttachmentContent>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT f.name, f.media_type, f.bytes FROM chat_handover_files f
                 JOIN chat_handovers h ON h.id = f.handover_id
                 WHERE h.chat_id = ?1 AND f.id = ?2 AND h.settled_at IS NULL",
                [chat_id, file_id],
                attachments::read_content,
            )
            .optional()?)
    }

    /// The files of a handover's message, until it is accepted.
    pub fn chat_handover_files(&self, handover_id: &str) -> Result<Vec<ChatAttachment>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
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
