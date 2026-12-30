//! What saved Agents were asked on this computer, and what went with each message.
//! Reads only: listing work never starts, resumes or marks anything.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use rusqlite::types::Type;
use serde::Serialize;
use uuid::Uuid;

use super::{AgentRequest, MEMORY_SECTION, ViewHints, stored_row};
use crate::chats::addressing::ParticipantKey;
use crate::{
    ContextSectionKind, DiscussionSource, DiscussionSourceKind, Error, MemoryScope, Workspace,
};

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

fn memory_revision(text: &str, project_id: Option<String>, all_projects: bool) -> String {
    let scope = match (project_id, all_projects) {
        (Some(project_id), false) => Some(MemoryScope::Project { project_id }),
        (None, true) => Some(MemoryScope::AllProjects),
        _ => None,
    };
    let content = serde_json::json!([text, scope]).to_string();
    Uuid::new_v5(&Uuid::NAMESPACE_OID, content.as_bytes()).to_string()
}

impl Workspace {
    /// The latest questions to saved Agents from discussions on this computer, newest first.
    pub fn agent_work(&self, limit: u32) -> Result<Vec<AgentWork>, Error> {
        static SQL: OnceLock<String> = OnceLock::new();
        let sql = SQL.get_or_init(|| {
            format!(
                "SELECT {cols},
                        r.created_at,
                        r.resume_command IS NOT NULL,
                        r.resumed_turn_id,
                        ro.outcome,
                        c.queue_paused,
                        disc.source_kind,
                        disc.source_id,
                        disc.quote,
                        CASE disc.source_kind
                            WHEN 'document' THEN CASE WHEN d.id IS NOT NULL THEN COALESCE(d.title, {heading}) END
                            WHEN 'ticket' THEN t.title
                            WHEN 'ticket_update' THEN t.title
                            WHEN 'attachment' THEN att.display_name
                            WHEN 'plan' THEN p.name
                            WHEN 'artifact' THEN art.title
                        END,
                        t.reference
                 FROM (
                     SELECT rowid AS ord, id, discussion_id, agent_id, agent_name, chat_id,
                            question, excluded, approved, question_entry_id, answer_entry_id,
                            stopped, generation, given_entry_id, created_at, resume_command,
                            resumed_turn_id
                     FROM agent_requests
                     ORDER BY rowid DESC
                     LIMIT ?1
                 ) r
                 LEFT JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                 LEFT JOIN chats c ON c.id = r.chat_id
                 LEFT JOIN discussions disc ON disc.id = r.discussion_id
                 LEFT JOIN documents d ON disc.source_kind = 'document' AND d.id = disc.source_id
                 LEFT JOIN tickets t ON t.id = CASE disc.source_kind
                     WHEN 'ticket' THEN disc.source_id
                     WHEN 'ticket_update' THEN CASE WHEN instr(disc.source_id, '/') > 0
                                                    THEN substr(disc.source_id, 1, instr(disc.source_id, '/') - 1) END
                 END
                 LEFT JOIN attachments att ON disc.source_kind = 'attachment' AND att.id = disc.source_id
                 LEFT JOIN plans p ON disc.source_kind = 'plan' AND p.id = disc.source_id
                 LEFT JOIN artifacts art ON disc.source_kind = 'artifact' AND art.id = disc.source_id
                 ORDER BY r.ord DESC",
                cols = super::COLUMNS_R,
                heading = crate::documents::HEADING,
            )
        });
        struct WorkRow {
            request: super::Stored,
            asked_at: String,
            was_resumed: bool,
            resumed_turn_id: Option<String>,
            outcome: Option<String>,
            chat_queue_paused: Option<bool>,
            source: Option<DiscussionSource>,
            passage: Option<String>,
            title: Option<String>,
            ticket_reference: Option<String>,
        }
        self.read(|workspace| {
            let generation = crate::chats::journal::workspace_generation(&workspace.connection)?;
            let rows = {
                let mut statement = workspace.connection.prepare_cached(sql)?;
                statement
                    .query_map([limit], |row| {
                        let source = match row.get::<_, Option<String>>(18)? {
                            Some(kind_str) => {
                                let kind = match kind_str.as_str() {
                                    "document" => DiscussionSourceKind::Document,
                                    "ticket" => DiscussionSourceKind::Ticket,
                                    "ticket_update" => DiscussionSourceKind::TicketUpdate,
                                    "attachment" => DiscussionSourceKind::Attachment,
                                    "plan" => DiscussionSourceKind::Plan,
                                    "artifact" => DiscussionSourceKind::Artifact,
                                    _ => {
                                        return Err(rusqlite::Error::InvalidColumnType(
                                            18,
                                            kind_str,
                                            Type::Text,
                                        ));
                                    }
                                };
                                Some(DiscussionSource {
                                    kind,
                                    id: row.get(19)?,
                                })
                            }
                            None => None,
                        };
                        Ok(WorkRow {
                            request: stored_row(row)?,
                            asked_at: row.get(13)?,
                            was_resumed: row.get(14)?,
                            resumed_turn_id: row.get(15)?,
                            outcome: row.get(16)?,
                            chat_queue_paused: row.get(17)?,
                            source,
                            passage: row.get(20)?,
                            title: row.get(21)?,
                            ticket_reference: row.get(22)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mut items = Vec::with_capacity(rows.len());
            let mut meta = Vec::with_capacity(rows.len());
            for row in rows {
                let Some(source) = row.source else {
                    continue;
                };
                let message_id = row
                    .outcome
                    .and_then(|json| serde_json::from_str::<String>(&json).ok());
                let question = row.request.question.clone();
                items.push((
                    row.request,
                    ViewHints {
                        message_id,
                        was_resumed: row.was_resumed,
                        resumed_turn_id: row.resumed_turn_id,
                        chat_queue_paused: row.chat_queue_paused,
                    },
                ));
                meta.push((
                    question,
                    row.asked_at,
                    row.title,
                    row.ticket_reference,
                    source,
                    row.passage,
                ));
            }
            let requests = workspace.view_many(&generation, items)?;
            let work = requests
                .into_iter()
                .zip(meta)
                .map(
                    |(request, (question, asked_at, title, ticket_reference, source, passage))| {
                        AgentWork {
                            question,
                            asked_at,
                            title,
                            ticket_reference,
                            source,
                            passage,
                            request,
                        }
                    },
                )
                .collect();
            Ok(work)
        })
    }

    /// What each addressed message of a Chat supplied, from the receipts of the attempts
    /// that sent it. A message that never left has none.
    pub fn chat_message_references(&self, chat_id: &str) -> Result<Vec<MessageReferences>, Error> {
        self.read(|workspace| {
            let mut order: BTreeMap<String, usize> = BTreeMap::new();
            let mut messages: Vec<MessageReferences> = Vec::new();
            let mut memory_slots: Vec<(usize, usize, String, String)> = Vec::new();
            let mut memory_ids: BTreeSet<String> = BTreeSet::new();
            {
                let mut statement = workspace.connection.prepare_cached(
                    "SELECT a.message_id, r.participant, r.section_id, r.version, r.kind
                     FROM chat_context_receipts r
                     JOIN chat_submission_attempts a ON a.id = r.attempt_id
                     WHERE r.chat_id = ?1 AND a.delivery <> 'not_delivered' ORDER BY r.rowid",
                )?;
                let mut rows = statement.query([chat_id])?;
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
                    let item_index = messages[at].items.len();
                    if let Some(id) = section_id.strip_prefix(MEMORY_SECTION) {
                        memory_ids.insert(id.to_owned());
                        memory_slots.push((at, item_index, id.to_owned(), version));
                    }
                    messages[at].items.push(MessageReference {
                        section_id,
                        kind,
                        memory: None,
                    });
                }
            }
            if !memory_ids.is_empty() {
                let ids_json = serde_json::to_string(&memory_ids)?;
                let mut loaded: HashMap<String, (String, String)> =
                    HashMap::with_capacity(memory_ids.len());
                {
                    let mut stmt = workspace.connection.prepare_cached(
                        "SELECT id, project_id, all_projects, text
                         FROM agent_memories
                         WHERE forgotten = 0 AND id IN (SELECT value FROM json_each(?1))",
                    )?;
                    let mut rows = stmt.query([&ids_json])?;
                    while let Some(row) = rows.next()? {
                        let id: String = row.get(0)?;
                        let project_id: Option<String> = row.get(1)?;
                        let all_projects: bool = row.get(2)?;
                        let text: String = row.get(3)?;
                        let rev = memory_revision(&text, project_id, all_projects);
                        loaded.insert(id, (rev, text));
                    }
                }
                let missing: Vec<&str> = memory_ids
                    .iter()
                    .map(String::as_str)
                    .filter(|id| !loaded.contains_key(*id))
                    .collect();
                if !missing.is_empty() {
                    let missing_json = serde_json::to_string(&missing)?;
                    let mut stmt = workspace.connection.prepare_cached(
                        "SELECT id, project_id, all_projects, text
                         FROM agent_memory_suggestions
                         WHERE id IN (SELECT value FROM json_each(?1))",
                    )?;
                    let mut rows = stmt.query([&missing_json])?;
                    while let Some(row) = rows.next()? {
                        let id: String = row.get(0)?;
                        let project_id: Option<String> = row.get(1)?;
                        let all_projects: bool = row.get(2)?;
                        let text: String = row.get(3)?;
                        let rev = memory_revision(&text, project_id, all_projects);
                        loaded.insert(id, (rev, text));
                    }
                }
                for (msg_idx, item_idx, mem_id, version) in memory_slots {
                    if let Some((rev, text)) = loaded.get(&mem_id)
                        && rev == &version
                    {
                        messages[msg_idx].items[item_idx].memory = Some(text.clone());
                    }
                }
            }
            Ok(messages)
        })
    }
}
