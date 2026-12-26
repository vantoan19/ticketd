//! What saved Agents were asked on this computer, and what went with each message.
//! Reads only: listing work never starts, resumes or marks anything.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::{AgentRequest, MEMORY_SECTION, stored_row};
use crate::chats::addressing::ParticipantKey;
use crate::{ContextSectionKind, DiscussionSource, DiscussionSourceKind, Error, Workspace};

/// A person's question to a saved Agent, with the place it was asked from.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentWork {
    pub request: AgentRequest,
    pub question: String,
    pub asked_at: String,
    pub source: DiscussionSource,
    /// The record's name now; `None` once the record is gone.
    pub title: Option<String>,
    /// Set when the source is on a Ticket, which opens by reference.
    pub ticket_reference: Option<String>,
    /// The words asked about; `None` for a whole record or a place in a File.
    pub passage: Option<String>,
}

/// What one message supplied to the Agent it was for.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageReferences {
    pub message_id: String,
    pub agent_id: String,
    pub items: Vec<MessageReference>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageReference {
    pub section_id: String,
    pub kind: ContextSectionKind,
    /// A saved memory's words while it still reads as it did when it was sent.
    pub memory: Option<String>,
}

impl Workspace {
    /// The latest questions to saved Agents from discussions on this computer, newest first.
    pub fn agent_work(&self, limit: u32) -> Result<Vec<AgentWork>, Error> {
        self.read(|workspace| {
            let mut statement = workspace.connection.prepare(&format!(
                "SELECT {}, created_at FROM agent_requests ORDER BY rowid DESC LIMIT ?1",
                super::COLUMNS
            ))?;
            let requests = statement
                .query_map([limit], |row| {
                    Ok((stored_row(row)?, row.get("created_at")?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut work = Vec::with_capacity(requests.len());
            for (request, asked_at) in requests {
                let Some((source, passage)) =
                    crate::discussions::asked_place(&workspace.connection, &request.discussion_id)?
                else {
                    continue;
                };
                work.push(AgentWork {
                    question: request.question.clone(),
                    asked_at,
                    title: workspace.source_title(&source)?,
                    ticket_reference: workspace.discussion_ticket_reference(&source)?,
                    source,
                    passage,
                    request: workspace.view(request)?,
                });
            }
            Ok(work)
        })
    }

    /// What each addressed message of a Chat supplied, from the receipts of the attempts
    /// that sent it. A message that never left has none.
    pub fn chat_message_references(&self, chat_id: &str) -> Result<Vec<MessageReferences>, Error> {
        self.read(|workspace| {
            let mut statement = workspace.connection.prepare(
                "SELECT a.message_id, r.participant, r.section_id, r.version, r.kind
                 FROM chat_context_receipts r
                 JOIN chat_submission_attempts a ON a.id = r.attempt_id
                 WHERE r.chat_id = ?1 AND a.delivery <> 'not_delivered' ORDER BY r.rowid",
            )?;
            let mut rows = statement.query(params![chat_id])?;
            let mut order: BTreeMap<String, usize> = BTreeMap::new();
            let mut messages: Vec<MessageReferences> = Vec::new();
            while let Some(row) = rows.next()? {
                let (message_id, participant): (String, String) = (row.get(0)?, row.get(1)?);
                let (section_id, version): (String, String) = (row.get(2)?, row.get(3)?);
                let kind = ContextSectionKind::parse(&row.get::<_, String>(4)?)?;
                let at = *order.entry(message_id.clone()).or_insert_with(|| {
                    messages.push(MessageReferences {
                        message_id,
                        agent_id: ParticipantKey::parse(&participant).agent_id.to_owned(),
                        items: Vec::new(),
                    });
                    messages.len() - 1
                });
                // A message sent again supplies the same sections once more.
                if messages[at]
                    .items
                    .iter()
                    .any(|item| item.section_id == section_id)
                {
                    continue;
                }
                let memory = match section_id.strip_prefix(MEMORY_SECTION) {
                    Some(id) => match workspace.agent_memory(id) {
                        Ok(memory) if memory.revision == version => Some(memory.text),
                        Ok(_) | Err(Error::AgentMemoryNotFound(_)) => None,
                        Err(error) => return Err(error),
                    },
                    None => None,
                };
                messages[at].items.push(MessageReference {
                    section_id,
                    kind,
                    memory,
                });
            }
            Ok(messages)
        })
    }

    fn source_title(&self, source: &DiscussionSource) -> Result<Option<String>, Error> {
        let (query, id) = match source.kind {
            DiscussionSourceKind::Document => return self.document_name(&source.id),
            DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => (
                "SELECT title FROM tickets WHERE id = ?1",
                source.ticket_id().unwrap_or(&source.id),
            ),
            DiscussionSourceKind::Attachment => (
                "SELECT display_name FROM attachments WHERE id = ?1",
                source.id.as_str(),
            ),
            DiscussionSourceKind::Plan => {
                ("SELECT name FROM plans WHERE id = ?1", source.id.as_str())
            }
            DiscussionSourceKind::Artifact => (
                "SELECT title FROM artifacts WHERE id = ?1",
                source.id.as_str(),
            ),
        };
        Ok(self
            .connection
            .query_row(query, [id], |row| row.get(0))
            .optional()?)
    }

    fn document_name(&self, id: &str) -> Result<Option<String>, Error> {
        match self.show_document(id) {
            Ok(document) => Ok(Some(document.title.unwrap_or(document.heading))),
            Err(Error::DocumentNotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
