//! Participation: the optional, device-local association between a discussion, a saved
//! Agent and the local Chat that answers. It owns addressed requests, the one Chat a
//! discussion has here, the context approved with each request and the right to publish
//! an answer back. Chats know nothing about Agents; reading a discussion starts nothing.
//!
//! Only [`Workspace::request_agent`], called for a person's explicit send, creates
//! work. The host is told about a saved input through
//! [`Workspace::address_chat_input`] and publication is decided from committed Chat
//! facts by [`Workspace::publish_agent_answers`].

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{
    AddressedInput, Addressing, Agent, AnchorState, ChatLink, ChatLinkKind, ChatSettledResult,
    ContextSection, ContextSectionKind, Discussion, DiscussionSource, DiscussionSourceKind, Error,
    FileLocator, FileRevisionRef, NewChat, NewSelection, REGION_SCALE, Workspace,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "participation.create",
        requires: &["discussions.create", "chats.addressed_input"],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS discussion_chats (
                   discussion_id TEXT NOT NULL PRIMARY KEY, chat_id TEXT NOT NULL UNIQUE);
                 CREATE TABLE IF NOT EXISTS agent_requests (
                   id TEXT NOT NULL PRIMARY KEY, discussion_id TEXT NOT NULL,
                   agent_id TEXT NOT NULL, agent_name TEXT NOT NULL, chat_id TEXT NOT NULL,
                   question TEXT NOT NULL, excluded TEXT NOT NULL, approved TEXT NOT NULL,
                   question_entry_id TEXT NOT NULL, answer_entry_id TEXT, turn_id TEXT,
                   stopped INTEGER NOT NULL DEFAULT 0, generation TEXT NOT NULL,
                   created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
                 CREATE INDEX IF NOT EXISTS agent_requests_discussion
                   ON agent_requests(discussion_id);
                 CREATE INDEX IF NOT EXISTS agent_requests_chat ON agent_requests(chat_id);",
            )?;
            Ok(())
        },
        tables: &[
            Table::omitted(
                "discussion_chats",
                "device-local Chat for a discussion",
                Unchanged,
            ),
            Table::omitted(
                "agent_requests",
                "device-local requests and the authority to publish their answers",
                Unchanged,
            ),
        ],
    }],
};

/// Longer answers are cut in the discussion; the Chat keeps all of it.
const PUBLISHED_CHARS: usize = 19_000;
const EXCERPT_CHARS: usize = 2_000;
/// Stands for the discussion in section IDs previewed before it exists.
const NEW_DISCUSSION: &str = "new";

/// An explicit send to a saved Agent from a discussion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgentRequest {
    /// Stable for one press of Send; also the command ID of the Chat input.
    pub request_id: String,
    pub discussion_id: String,
    pub agent_id: String,
    /// The person's words, kept exactly.
    pub question: String,
    /// Section IDs the person left out of this one message.
    pub excluded: Vec<String>,
    /// The Chat to create when this discussion has none on this desktop.
    pub chat: NewChat,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What is known about one request, derived from Chat facts when it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRequestState {
    /// Saved; nothing has been handed to the Harness.
    Waiting,
    /// Handed over, or its Turn is running.
    Working,
    /// It may or may not have arrived. Never sent again by itself.
    Unconfirmed,
    Answered,
    /// The Turn ended without an answer that could be published; see the Chat.
    Unanswered,
    Stopped,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRequest {
    pub id: String,
    pub discussion_id: String,
    pub agent_id: String,
    /// The Agent's name when the request was made.
    pub agent_name: String,
    pub chat_id: String,
    pub question_entry_id: String,
    pub answer_entry_id: Option<String>,
    pub message_id: Option<String>,
    pub state: AgentRequestState,
}

struct Stored {
    id: String,
    discussion_id: String,
    agent_id: String,
    agent_name: String,
    chat_id: String,
    question: String,
    excluded: String,
    approved: String,
    question_entry_id: String,
    answer_entry_id: Option<String>,
    stopped: bool,
    generation: String,
}

const COLUMNS: &str = "id, discussion_id, agent_id, agent_name, chat_id, question, excluded, \
    approved, question_entry_id, answer_entry_id, stopped, generation";

fn stored_row(row: &Row<'_>) -> rusqlite::Result<Stored> {
    Ok(Stored {
        id: row.get(0)?,
        discussion_id: row.get(1)?,
        agent_id: row.get(2)?,
        agent_name: row.get(3)?,
        chat_id: row.get(4)?,
        question: row.get(5)?,
        excluded: row.get(6)?,
        approved: row.get(7)?,
        question_entry_id: row.get(8)?,
        answer_entry_id: row.get(9)?,
        stopped: row.get(10)?,
        generation: row.get(11)?,
    })
}

fn stored(connection: &Connection, filter: &str, value: &str) -> Result<Vec<Stored>, Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM agent_requests WHERE {filter} ORDER BY rowid"
    ))?;
    Ok(statement
        .query_map([value], stored_row)?
        .collect::<Result<_, _>>()?)
}

fn one(connection: &Connection, id: &str) -> Result<Option<Stored>, Error> {
    Ok(stored(connection, "id = ?1", id)?.pop())
}

/// The saved Chat input of a request: the host records it under the request's ID.
fn input_of(connection: &Connection, request_id: &str) -> Result<Option<String>, Error> {
    Ok(crate::write_scope::request_outcome(connection, request_id)?
        .and_then(|(_, outcome)| serde_json::from_str::<String>(&outcome).ok()))
}

fn version(body: &str) -> String {
    Sha256::digest(body.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn section(id: String, kind: ContextSectionKind, body: String) -> ContextSection {
    ContextSection {
        id,
        version: version(&body),
        kind,
        body,
    }
}

/// Section IDs chosen before the discussion existed, under its own ID.
fn in_discussion(sections: &[String], discussion_id: &str) -> Vec<String> {
    let new = format!("discussion:{NEW_DISCUSSION}:");
    let real = format!("discussion:{discussion_id}:");
    sections
        .iter()
        .map(|id| id.replacen(&new, &real, 1))
        .collect()
}

fn quoted(text: &str) -> String {
    text.lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The versions of the source material a person approved. Defaults and memories are
/// left out: an edit to them applies to the next Turn without asking again.
fn approved(sections: &[ContextSection]) -> Result<String, Error> {
    let task: Vec<(&str, &str)> = sections
        .iter()
        .filter(|section| section.kind == ContextSectionKind::TaskContext)
        .map(|section| (section.id.as_str(), section.version.as_str()))
        .collect();
    Ok(serde_json::to_string(&task)?)
}

impl Workspace {
    /// Exactly what a send to `agent_id` from this discussion would supply now, in order.
    /// Sections named in `excluded` are left out. Reads only.
    pub fn preview_agent_context(
        &self,
        discussion_id: &str,
        agent_id: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| workspace.agent_context(discussion_id, agent_id, excluded))
    }

    fn agent_context(
        &self,
        discussion_id: &str,
        agent_id: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let discussion: Discussion = self.discussion(discussion_id, 1, 0)?.discussion;
        // A location that moved or went away is refused rather than guessed.
        match discussion.source.kind {
            DiscussionSourceKind::Document => {
                if matches!(
                    discussion.anchor_state,
                    AnchorState::Missing | AnchorState::Ambiguous
                ) {
                    return Err(Error::SelectionNotFound);
                }
                let quote = discussion
                    .anchor
                    .as_ref()
                    .map(|anchor| anchor.quote.as_str());
                self.document_context(
                    discussion_id,
                    &discussion.source.id,
                    quote,
                    agent_id,
                    excluded,
                )
            }
            DiscussionSourceKind::Attachment => {
                if matches!(
                    discussion.anchor_state,
                    AnchorState::Changed | AnchorState::Unavailable
                ) {
                    return Err(Error::FileLocation(
                        "the File changed or cannot be read; move the pin first",
                    ));
                }
                let pinned = discussion
                    .file
                    .map(|anchor| anchor.pinned)
                    .ok_or(Error::FileLocation("the discussion has no location"))?;
                self.context_sections(
                    discussion_id,
                    file_passage(&discussion.source.id, &pinned),
                    file_surroundings(&pinned),
                    agent_id,
                    excluded,
                )
            }
        }
    }

    /// [`Workspace::preview_agent_context`] for a comment not yet written: its sections
    /// name the discussion `new`. Reads only.
    pub fn preview_new_discussion_context(
        &self,
        document_id: &str,
        selection: Option<&NewSelection>,
        agent_id: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let source = DiscussionSource::document(document_id);
            let anchor = selection
                .map(|selection| {
                    crate::discussions::anchor_for(&workspace.connection, &source, selection)
                })
                .transpose()?;
            workspace.document_context(
                NEW_DISCUSSION,
                document_id,
                anchor.as_ref().map(|anchor| anchor.quote.as_str()),
                agent_id,
                excluded,
            )
        })
    }

    /// [`Workspace::preview_new_discussion_context`] for a location in the current
    /// revision of a File. Reads only.
    pub fn preview_new_file_discussion_context(
        &self,
        attachment_id: &str,
        revision_id: Option<&str>,
        locator: &FileLocator,
        expected_locator: Option<&str>,
        agent_id: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let pinned = crate::discussions::pin_file(
                &workspace.connection,
                attachment_id,
                revision_id,
                locator,
                expected_locator,
            )?;
            workspace.context_sections(
                NEW_DISCUSSION,
                file_passage(attachment_id, &pinned),
                file_surroundings(&pinned),
                agent_id,
                excluded,
            )
        })
    }

    fn document_context(
        &self,
        discussion_id: &str,
        document_id: &str,
        quote: Option<&str>,
        agent_id: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let document = self.show_document(document_id)?;
        if document.trashed {
            return Err(Error::DocumentTrashed(document.id));
        }
        let title = document.title.as_deref().unwrap_or(&document.heading);
        let mut passage = format!(
            "Document {title:?}. Read it with `ticketd document show {}`.",
            document.id
        );
        let mut excerpt = None;
        if let Some(quote) = quote {
            passage.push_str("\n\nSelected passage:\n");
            passage.push_str(&quoted(quote));
            excerpt = crate::discussions::paragraph_around(&document.body, quote)
                .map(|text| text.chars().take(EXCERPT_CHARS).collect::<String>());
        }
        self.context_sections(discussion_id, passage, excerpt, agent_id, excluded)
    }

    /// The Agent's own sections, then where the question was asked.
    fn context_sections(
        &self,
        discussion_id: &str,
        passage: String,
        excerpt: Option<String>,
        agent_id: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let agent: Agent = self.agent(agent_id)?;
        let mut defaults = format!("You are {}.", agent.name);
        for part in [&agent.instructions, &agent.preferences] {
            if !part.trim().is_empty() {
                defaults.push_str("\n\n");
                defaults.push_str(part.trim());
            }
        }
        let mut sections = vec![
            section(
                format!("agent:{}:defaults", agent.id),
                ContextSectionKind::AgentDefaults,
                defaults,
            ),
            // Saved facts are chosen by T-AX544; the typed section stays empty until then.
            section(
                format!("agent:{}:memories", agent.id),
                ContextSectionKind::Memory,
                String::new(),
            ),
        ];
        sections.push(section(
            format!("discussion:{discussion_id}:passage"),
            ContextSectionKind::TaskContext,
            passage,
        ));
        if let Some(excerpt) = excerpt {
            sections.push(section(
                format!("discussion:{discussion_id}:surrounding"),
                ContextSectionKind::TaskContext,
                format!("Surrounding paragraph:\n{}", quoted(&excerpt)),
            ));
        }
        sections.retain(|section| !excluded.contains(&section.id));
        Ok(sections)
    }

    /// Record a person's explicit send: the question in the discussion, the request and,
    /// the first time, the discussion's Chat, all in one write. Nothing is sent here;
    /// the caller then saves `question` as that Chat's input under `request_id`.
    /// Repeating the same request returns it; changed contents are refused.
    pub fn request_agent(&mut self, request: NewAgentRequest) -> Result<AgentRequest, Error> {
        if request.question.trim().is_empty() {
            return Err(Error::EmptyComment);
        }
        self.in_immediate_write(|workspace| {
            if let Some(known) = one(&workspace.connection, &request.request_id)? {
                return workspace.repeated(known, &request);
            }
            let entry = workspace.reply_to_discussion(
                &request.discussion_id,
                None,
                &request.question,
                None,
            )?;
            workspace.save_request(&request, entry.id)
        })
    }

    /// [`Workspace::request_agent`] as the first words of a new discussion, in the same
    /// write. `request.discussion_id` is ignored.
    pub fn request_agent_in_new_discussion(
        &mut self,
        document_id: &str,
        selection: Option<&NewSelection>,
        mut request: NewAgentRequest,
    ) -> Result<AgentRequest, Error> {
        self.in_immediate_write(|workspace| {
            if let Some(known) = one(&workspace.connection, &request.request_id)? {
                request.discussion_id = known.discussion_id.clone();
                request.excluded = in_discussion(&request.excluded, &known.discussion_id);
                return workspace.repeated(known, &request);
            }
            let discussion = workspace.start_discussion(
                &DiscussionSource::document(document_id),
                selection,
                &request.question,
                None,
            )?;
            let entry = discussion
                .first_entry
                .ok_or_else(|| Error::Chat("the comment was not saved".to_owned()))?;
            request.excluded = in_discussion(&request.excluded, &discussion.id);
            request.discussion_id = discussion.id;
            workspace.save_request(&request, entry.id)
        })
    }

    /// [`Workspace::request_agent_in_new_discussion`] on a location in the current
    /// revision of a File. An earlier `revision_id` is refused, and nothing is saved.
    pub fn request_agent_in_new_file_discussion(
        &mut self,
        attachment_id: &str,
        revision_id: Option<&str>,
        locator: &FileLocator,
        expected_locator: Option<&str>,
        mut request: NewAgentRequest,
    ) -> Result<AgentRequest, Error> {
        self.in_immediate_write(|workspace| {
            if let Some(known) = one(&workspace.connection, &request.request_id)? {
                request.discussion_id = known.discussion_id.clone();
                request.excluded = in_discussion(&request.excluded, &known.discussion_id);
                return workspace.repeated(known, &request);
            }
            let discussion = workspace.start_file_discussion(
                attachment_id,
                revision_id,
                locator,
                expected_locator,
                &request.question,
                None,
            )?;
            let entry = discussion
                .first_entry
                .ok_or_else(|| Error::Chat("the comment was not saved".to_owned()))?;
            request.excluded = in_discussion(&request.excluded, &discussion.id);
            request.discussion_id = discussion.id;
            workspace.save_request(&request, entry.id)
        })
    }

    fn repeated(&self, known: Stored, request: &NewAgentRequest) -> Result<AgentRequest, Error> {
        if known.discussion_id != request.discussion_id
            || known.agent_id != request.agent_id
            || known.question != request.question
            || known.excluded != serde_json::to_string(&request.excluded)?
        {
            return Err(Error::RequestConflict(request.request_id.clone()));
        }
        self.view(known)
    }

    fn save_request(
        &mut self,
        request: &NewAgentRequest,
        question_entry_id: String,
    ) -> Result<AgentRequest, Error> {
        let sections =
            self.agent_context(&request.discussion_id, &request.agent_id, &request.excluded)?;
        let agent = self.agent(&request.agent_id)?;
        let chat_id = self.bind_discussion_chat(request, &agent)?;
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        self.connection.execute(
            "INSERT INTO agent_requests (id, discussion_id, agent_id, agent_name, chat_id,
               question, excluded, approved, question_entry_id, generation)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                request.request_id,
                request.discussion_id,
                request.agent_id,
                agent.name,
                chat_id,
                request.question,
                serde_json::to_string(&request.excluded)?,
                approved(&sections)?,
                question_entry_id,
                generation,
            ],
        )?;
        let known = one(&self.connection, &request.request_id)?
            .ok_or_else(|| Error::Chat("the request was not saved".to_owned()))?;
        self.view(known)
    }

    fn bind_discussion_chat(
        &mut self,
        request: &NewAgentRequest,
        agent: &Agent,
    ) -> Result<String, Error> {
        let harness = agent.runs_with.harness.as_str();
        if let Some(chat_id) = self.discussion_chat(&request.discussion_id)? {
            let chat = self.chat(&chat_id)?;
            if chat.trashed {
                return Err(Error::ChatTrashed(chat_id));
            }
            // A second Agent shares the Chat only while it runs on the same app; it
            // is never answered by a different one than it is set to.
            if chat.harness != harness {
                return Err(Error::Chat(format!(
                    "this discussion's Chat runs on {}, and {} runs with {harness}",
                    chat.harness, agent.name
                )));
            }
            return Ok(chat_id);
        }
        let mut chat = request.chat.clone();
        chat.harness = harness.to_owned();
        let discussion = self.discussion(&request.discussion_id, 1, 0)?.discussion;
        // Chats have no File link; the discussion itself leads back to the location.
        let link = match discussion.source.kind {
            DiscussionSourceKind::Document => Some(ChatLink {
                kind: ChatLinkKind::Document,
                id: discussion.source.id,
            }),
            DiscussionSourceKind::Attachment => None,
        };
        if let Some(link) = link
            && !chat.links.contains(&link)
        {
            chat.links.push(link);
        }
        let chat = crate::chats::create_chat_in(&self.connection, None, chat)?;
        self.connection.execute(
            "INSERT INTO discussion_chats (discussion_id, chat_id) VALUES (?1, ?2)",
            params![request.discussion_id, chat.id],
        )?;
        Ok(chat.id)
    }

    /// The Chat this desktop uses for a discussion, if a request ever made one.
    pub fn discussion_chat(&self, discussion_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT chat_id FROM discussion_chats WHERE discussion_id = ?1",
                [discussion_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The discussion a Chat answers, so the Chat view can lead back to the passage.
    pub fn chat_discussion(&self, chat_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT discussion_id FROM discussion_chats WHERE chat_id = ?1",
                [chat_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every request made from a discussion on this desktop, oldest first.
    pub fn agent_requests(&self, discussion_id: &str) -> Result<Vec<AgentRequest>, Error> {
        self.read(|workspace| {
            stored(&workspace.connection, "discussion_id = ?1", discussion_id)?
                .into_iter()
                .map(|request| workspace.view(request))
                .collect()
        })
    }

    fn view(&self, request: Stored) -> Result<AgentRequest, Error> {
        let message_id = input_of(&self.connection, &request.id)?;
        let state = if request.answer_entry_id.is_some() {
            AgentRequestState::Answered
        } else if request.stopped {
            AgentRequestState::Stopped
        } else {
            match &message_id {
                None => AgentRequestState::Waiting,
                Some(message) => match self.chat_settled_result(&request.chat_id, message) {
                    Ok(ChatSettledResult::Waiting) => {
                        if self.input_was_handed_over(message)? {
                            AgentRequestState::Working
                        } else {
                            AgentRequestState::Waiting
                        }
                    }
                    Ok(ChatSettledResult::Unconfirmed) => AgentRequestState::Unconfirmed,
                    // Settled but not yet written to the discussion.
                    Ok(ChatSettledResult::Answered { .. }) => AgentRequestState::Working,
                    Ok(ChatSettledResult::Unanswered { .. }) => AgentRequestState::Unanswered,
                    Ok(ChatSettledResult::SetAside) | Err(Error::Chat(_)) => {
                        AgentRequestState::Stopped
                    }
                    Err(error) => return Err(error),
                },
            }
        };
        Ok(AgentRequest {
            id: request.id,
            discussion_id: request.discussion_id,
            agent_id: request.agent_id,
            agent_name: request.agent_name,
            chat_id: request.chat_id,
            question_entry_id: request.question_entry_id,
            answer_entry_id: request.answer_entry_id,
            message_id,
            state,
        })
    }

    fn input_was_handed_over(&self, message_id: &str) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_submission_attempts
             WHERE message_id = ?1 AND delivery IN ('possible', 'acknowledged', 'uncertain'))",
            [message_id],
            |row| row.get(0),
        )?)
    }

    /// The host's question about a saved input just before sending it. Chats without a
    /// discussion answer [`Addressing::Ordinary`] after one lookup, reading no Agent.
    /// Approved source material is checked again: if it changed or went away, the
    /// input is held for the person to review.
    pub fn address_chat_input(&self, chat_id: &str, message_id: &str) -> Result<Addressing, Error> {
        self.read(|workspace| {
            let Some(discussion_id) = workspace.chat_discussion(chat_id)? else {
                return Ok(Addressing::Ordinary);
            };
            let requests = stored(&workspace.connection, "chat_id = ?1", chat_id)?;
            let mut own = None;
            for request in &requests {
                if input_of(&workspace.connection, &request.id)?.as_deref() == Some(message_id) {
                    own = Some(request);
                }
            }
            // Words typed in the Chat go to whoever was asked last. They publish
            // nothing: only a send from the discussion carries that right.
            let Some(request) = own.or_else(|| requests.last()) else {
                return Ok(Addressing::Ordinary);
            };
            if own.is_some() && request.stopped {
                return Ok(held("you stopped this request"));
            }
            let excluded: Vec<String> = serde_json::from_str(&request.excluded)?;
            let sections =
                match workspace.agent_context(&discussion_id, &request.agent_id, &excluded) {
                    Ok(sections) => sections,
                    Err(Error::AutomationAgentNotFound(_)) => {
                        return Ok(held("the Agent is no longer available"));
                    }
                    Err(Error::DocumentTrashed(_) | Error::DocumentNotFound(_)) => {
                        return Ok(held("the Document is in Trash or gone"));
                    }
                    Err(Error::SelectionNotFound | Error::SelectionAmbiguous) => {
                        return Ok(held("the passage it asked about can no longer be found"));
                    }
                    Err(Error::FileLocation(_)) => {
                        return Ok(held("the File it asked about changed or cannot be read"));
                    }
                    Err(error) => return Err(error),
                };
            if own.is_some() && approved(&sections)? != request.approved {
                return Ok(held(
                    "the passage changed since you sent this; review it and send again",
                ));
            }
            Ok(Addressing::Addressed(AddressedInput {
                participant: request.agent_id.clone(),
                sections,
            }))
        })
    }

    /// Withdraw the right to publish before anything is cancelled. A published answer
    /// stays. Returns the request so the caller can stop or withdraw its input.
    pub fn stop_agent_request(&mut self, request_id: &str) -> Result<AgentRequest, Error> {
        self.in_immediate_write(|workspace| {
            workspace.connection.execute(
                "UPDATE agent_requests SET stopped = 1
                 WHERE id = ?1 AND answer_entry_id IS NULL",
                [request_id],
            )?;
            let request = one(&workspace.connection, request_id)?
                .ok_or_else(|| Error::Chat("the request is unknown".to_owned()))?;
            workspace.view(request)
        })
    }

    /// Stop every open request of a Chat, as the person's Stop in the Chat does.
    pub fn stop_chat_agent_requests(&mut self, chat_id: &str) -> Result<(), Error> {
        // Most Chats have none; their Stop must not wait for the write lock.
        let open: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_requests
             WHERE chat_id = ?1 AND answer_entry_id IS NULL AND stopped = 0)",
            [chat_id],
            |row| row.get(0),
        )?;
        if !open {
            return Ok(());
        }
        self.in_immediate_write(|workspace| {
            workspace.connection.execute(
                "UPDATE agent_requests SET stopped = 1
                 WHERE chat_id = ?1 AND answer_entry_id IS NULL",
                [chat_id],
            )?;
            Ok(())
        })
    }

    /// Write each settled answer to its discussion once. It is decided and recorded in
    /// one write from committed Chat records, so it is safe to call after any change,
    /// restart or missed notification; it never runs a Harness. Returns the requests
    /// it answered.
    pub fn publish_agent_answers(&mut self) -> Result<Vec<AgentRequest>, Error> {
        let open: Vec<String> = {
            let mut statement = self.connection.prepare(
                "SELECT id FROM agent_requests
                 WHERE answer_entry_id IS NULL AND stopped = 0 ORDER BY rowid",
            )?;
            statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        let mut published = Vec::new();
        for id in open {
            match self.publish_answer(&id) {
                Ok(Some(request)) => published.push(request),
                Ok(None) => {}
                // The Document is read-only in Trash: the request stays open.
                Err(Error::DocumentTrashed(_) | Error::DocumentNotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(published)
    }

    fn publish_answer(&mut self, request_id: &str) -> Result<Option<AgentRequest>, Error> {
        self.in_immediate_write(|workspace| {
            // Read again inside the write: a Stop that committed first wins.
            let Some(request) = one(&workspace.connection, request_id)?
                .filter(|request| !request.stopped && request.answer_entry_id.is_none())
            else {
                return Ok(None);
            };
            // A restore leaves requests behind without the authority to publish.
            if request.generation
                != crate::chats::journal::workspace_generation(&workspace.connection)?
            {
                return Ok(None);
            }
            let Some(message) = input_of(&workspace.connection, &request.id)? else {
                return Ok(None);
            };
            if !workspace.input_was_handed_over(&message)? {
                return Ok(None);
            }
            let ChatSettledResult::Answered { turn_id, text, .. } =
                workspace.chat_settled_result(&request.chat_id, &message)?
            else {
                return Ok(None);
            };
            // Only the invited Agent's own session can answer for it.
            let answered_by_it: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_context_receipts r
                 JOIN chat_submission_attempts a ON a.id = r.attempt_id
                 WHERE a.turn_id = ?1 AND r.participant = ?2)",
                [&turn_id, &request.agent_id],
                |row| row.get(0),
            )?;
            if !answered_by_it {
                return Ok(None);
            }
            let existing: Option<String> = workspace
                .connection
                .query_row(
                    "SELECT answer_entry_id FROM agent_requests
                     WHERE turn_id = ?1 AND discussion_id = ?2 AND answer_entry_id IS NOT NULL",
                    [&turn_id, &request.discussion_id],
                    |row| row.get(0),
                )
                .optional()?;
            let entry_id = match existing {
                Some(entry) => entry,
                None => {
                    let mut body: String = text.chars().take(PUBLISHED_CHARS).collect();
                    if text.chars().count() > PUBLISHED_CHARS {
                        body.push_str("\n\n(Cut here. Open the Chat for the full answer.)");
                    }
                    workspace
                        .reply_to_discussion(
                            &request.discussion_id,
                            Some(&request.question_entry_id),
                            &body,
                            Some(&request.agent_name),
                        )?
                        .id
                }
            };
            workspace.connection.execute(
                "UPDATE agent_requests SET answer_entry_id = ?2, turn_id = ?3 WHERE id = ?1",
                params![request.id, entry_id, turn_id],
            )?;
            let request = one(&workspace.connection, request_id)?
                .ok_or_else(|| Error::Chat("the request is unknown".to_owned()))?;
            workspace.view(request).map(Some)
        })
    }
}

fn file_passage(attachment_id: &str, pinned: &FileRevisionRef) -> String {
    let mut location = format!(
        "File {:?} (Attachment {attachment_id}). Look it up with `ticketd attachment inspect {attachment_id}`.",
        pinned.filename
    );
    if let Some(revision) = &pinned.revision_id {
        location.push_str(&format!("\nReviewed revision: {revision}."));
    }
    match &pinned.locator {
        FileLocator::Whole => location.push_str("\nThe question is about the whole File."),
        FileLocator::ImageRegion {
            x,
            y,
            width,
            height,
        } => location.push_str(&format!(
            "\nImage region, in parts of {REGION_SCALE} from the top left: x {x}, y {y}, width {width}, height {height}."
        )),
        FileLocator::PdfRegion {
            page,
            x,
            y,
            width,
            height,
            excerpt,
        } => {
            location.push_str(&format!(
                "\nPDF page {page}, region in parts of {REGION_SCALE} from the top left: x {x}, y {y}, width {width}, height {height}."
            ));
            if !excerpt.is_empty() {
                location.push_str("\n\nText there:\n");
                location.push_str(&quoted(excerpt));
            }
        }
        FileLocator::HtmlPassage {
            page,
            selector,
            quote,
            heading,
            ..
        } => {
            location.push_str(&format!(
                "\nHTML report page {page:?}, element {selector:?}, under the heading {heading:?}."
            ));
            if !quote.is_empty() {
                location.push_str("\n\nSelected passage:\n");
                location.push_str(&quoted(quote));
            }
        }
    }
    location
}

/// The text around a location, for the locations that keep it apart from their words.
fn file_surroundings(pinned: &FileRevisionRef) -> Option<String> {
    match &pinned.locator {
        FileLocator::HtmlPassage { excerpt, .. } if !excerpt.is_empty() => Some(excerpt.clone()),
        FileLocator::Whole
        | FileLocator::ImageRegion { .. }
        | FileLocator::PdfRegion { .. }
        | FileLocator::HtmlPassage { .. } => None,
    }
}

fn held(reason: &str) -> Addressing {
    Addressing::Held {
        reason: reason.to_owned(),
    }
}
