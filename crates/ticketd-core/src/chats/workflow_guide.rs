//! A Chat keeps the Workflow guide available at its first submission, including
//! the decision that there was no guide. Its copy survives edits and removal of
//! the Document it came from.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{DocumentRole, Error, Workspace, instructions::SETTINGS_ID};

#[derive(Serialize, Deserialize)]
pub struct ChatWorkflowGuide {
    document_id: String,
    pub title: String,
    pub markdown: String,
    markdown_hash: String,
}

/// The recorded guide's identity and its state now, safe for Chat views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatWorkflowGuideStatus {
    pub document_id: String,
    pub title: String,
    pub changed: bool,
    pub available: bool,
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE chats ADD COLUMN workflow_guide TEXT;
         UPDATE chats SET workflow_guide = 'null';",
    )?;
    Ok(())
}

fn hash(markdown: &str) -> String {
    format!("{:x}", Sha256::digest(markdown.as_bytes()))
}

fn stored(connection: &Connection, chat_id: &str) -> Result<Option<String>, Error> {
    connection
        .query_row(
            "SELECT workflow_guide FROM chats WHERE id = ?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::ChatNotFound(chat_id.to_owned()))
}

/// Call in the transaction recording the first possible submission. SQL NULL
/// is a Chat still waiting for its first submission; JSON null is frozen absence.
pub(super) fn freeze(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let pending: bool = connection.query_row(
        "SELECT workflow_guide IS NULL FROM chats WHERE id = ?1",
        [chat_id],
        |row| row.get(0),
    )?;
    if !pending {
        return Ok(());
    }
    let guide = connection
        .query_row(
            "SELECT d.id, coalesce(nullif(trim(d.title), ''), 'Untitled guide'), d.body
             FROM workspace_instructions w JOIN documents d ON d.id = w.active_guide_id
             WHERE w.id = ?1 AND d.role = 'workflow_guide' AND d.trashed = 0",
            [SETTINGS_ID],
            |row| {
                let markdown: String = row.get(2)?;
                Ok(ChatWorkflowGuide {
                    document_id: row.get(0)?,
                    title: row.get(1)?,
                    markdown_hash: hash(&markdown),
                    markdown,
                })
            },
        )
        .optional()?;
    connection.execute(
        "UPDATE chats SET workflow_guide = ?2 WHERE id = ?1",
        params![chat_id, serde_json::to_string(&guide)?],
    )?;
    Ok(())
}

impl Workspace {
    /// The guide Markdown for the harness, if this Chat has a frozen copy.
    pub fn chat_workflow_guide(&self, chat_id: &str) -> Result<Option<ChatWorkflowGuide>, Error> {
        match stored(&self.connection, chat_id)? {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(None),
        }
    }

    pub fn chat_workflow_guide_status(
        &self,
        chat_id: &str,
    ) -> Result<Option<ChatWorkflowGuideStatus>, Error> {
        self.read(|workspace| {
            let Some(guide) = workspace.chat_workflow_guide(chat_id)? else {
                return Ok(None);
            };
            let current = workspace
                .connection
                .query_row(
                    "SELECT body, role, trashed FROM documents WHERE id = ?1",
                    [&guide.document_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<DocumentRole>>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    },
                )
                .optional()?;
            Ok(Some(ChatWorkflowGuideStatus {
                document_id: guide.document_id,
                title: guide.title,
                changed: current
                    .as_ref()
                    .is_some_and(|(body, _, _)| hash(body) != guide.markdown_hash),
                available: current.is_some_and(|(_, role, trashed)| {
                    role == Some(DocumentRole::WorkflowGuide) && !trashed
                }),
            }))
        })
    }
}
