//! Participation: the optional, device-local association between a discussion, a saved
//! Agent and the local Chat that answers. It owns addressed requests, the one Chat a
//! discussion has here, the context approved with each request and the right to publish
//! an answer back. Chats know nothing about Agents; reading a discussion starts nothing.
//!
//! A discussion can carry replies whose history this desktop does not hold: they arrived
//! through sync, or the Workspace was restored from a backup. See
//! [`Workspace::discussion_history`]. The next send then starts a fresh Chat and supplies
//! the visible thread.
//!
//! Only [`Workspace::request_agent`], called for a person's explicit send, creates
//! work. The host is told about a saved input through
//! [`Workspace::address_chat_input`] and publication is decided from committed Chat
//! facts by [`Workspace::publish_agent_answers`].

use std::collections::{HashMap, HashSet};

use crate::ArtifactPin;
use crate::chats::addressing::{SettledStatus, quoted, settled_statuses, turns_answering};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

pub(crate) mod chat;
pub(crate) use chat::other_app;
pub(crate) mod follow_up;
pub(crate) mod handover;
pub(crate) mod ticket_start;
mod work;
pub use chat::{ChatAgentChoice, ChatAgentElsewhere, ChatAgentInput, ChatAgents, ChatInputSkips};
pub use follow_up::ChatFollowUp;
pub use ticket_start::{FirstMessage, TicketStart};
pub use work::{AgentWork, MessageReference, MessageReferences};

use crate::format::{
    ChangeToken::Unchanged, Storage, Table, add_column_if_missing, named::Migration,
};
use crate::{
    AddressedInput, Addressing, Agent, AnchorState, ChatLink, ChatLinkKind, ChatSettledResult,
    ChatTurnState, ContextSection, ContextSectionKind, Discussion, DiscussionSource,
    DiscussionSourceKind, Error, FileLocator, FileRevisionRef, MemoryRecall, NewChat, NewSelection,
    REGION_SCALE, SessionModel, Workspace,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "participation.create",
            requires: &["discussions.create", "chats.addressed_input"],
            apply: |tx| {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS discussion_chats (
                   discussion_id TEXT NOT NULL, harness TEXT NOT NULL,
                   chat_id TEXT NOT NULL UNIQUE, PRIMARY KEY (discussion_id, harness));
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
                    "device-local Chats for a discussion",
                    Unchanged,
                ),
                Table::omitted(
                    "agent_requests",
                    "device-local requests and the authority to publish their answers",
                    Unchanged,
                ),
            ],
        },
        RESUME,
        Migration {
            id: "participation.given",
            requires: &["participation.create"],
            apply: |tx| add_column_if_missing(tx, "agent_requests", "given_entry_id", "TEXT"),
            tables: &[],
        },
        Migration {
            id: "participation.resumed_turn",
            requires: &["participation.resume"],
            apply: |tx| add_column_if_missing(tx, "agent_requests", "resumed_turn_id", "TEXT"),
            tables: &[],
        },
        CHAT_ROWS,
    ],
};

/// One row for each Chat of a discussion. A Chat can change the Harness it runs, so a
/// discussion may have two on one, and a Harness named beside a row would go stale.
const CHAT_ROWS: Migration = Migration {
    id: "participation.chat_rows",
    requires: &["participation.create"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE discussion_chat_rows (
               discussion_id TEXT NOT NULL, chat_id TEXT NOT NULL PRIMARY KEY);
             INSERT INTO discussion_chat_rows (discussion_id, chat_id)
               SELECT discussion_id, chat_id FROM discussion_chats;
             DROP TABLE discussion_chats;
             ALTER TABLE discussion_chat_rows RENAME TO discussion_chats;
             CREATE INDEX discussion_chats_discussion ON discussion_chats(discussion_id);",
        )?;
        Ok(())
    },
    tables: &[],
};

/// A request the person resumes is answered by a new Chat input, saved under this ID
/// instead of the request's own.
pub(crate) const RESUME: Migration = Migration {
    id: "participation.resume",
    requires: &["participation.create"],
    apply: |tx| add_column_if_missing(tx, "agent_requests", "resume_command", "TEXT"),
    tables: &[],
};

/// Longer answers are cut in the discussion; the Chat keeps all of it.
const PUBLISHED_CHARS: usize = 19_000;
const EXCERPT_CHARS: usize = 2_000;
/// How much of a thread goes along to a fresh Chat; the newest comments are kept.
pub(crate) const THREAD_CHARS: usize = 8_000;
/// Stands for the discussion in section IDs previewed before it exists.
const NEW_DISCUSSION: &str = "new";
pub(crate) const MEMORY_SECTION: &str = "memory:";
/// Stands for saved facts left out because the Harness cannot keep them private.
const WITHHELD_MEMORY: &str = "memory:withheld";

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
    /// Its Turn was cut off; resuming the Chat sends it again.
    pub resumable: bool,
    /// It waits in a paused queue, so it goes nowhere until the person looks at the Chat.
    pub paused: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Whether this desktop holds the history behind a discussion's Agent replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscussionHistory {
    /// No Agent has replied and none was asked here.
    NoAgent,
    /// The discussion's Chat is on this desktop.
    Here,
    /// Agents replied, but no Chat for it is on this desktop.
    NotOnThisComputer,
    /// The Chat came back from a backup, so what its session holds now is unknown.
    Restored,
}

/// One send as the context is chosen for it.
#[derive(Clone, Copy)]
struct Asked<'a> {
    /// The person's words.
    question: &'a str,
    /// The Chat's app; `None` before there is one, for the Agent's own.
    harness: Option<&'a str>,
    /// Sections left out of this message.
    excluded: &'a [String],
    /// Set when the send asks for a change: where it belongs.
    change: Option<&'a str>,
    /// What a Chat that does not hold the history is told of it.
    thread: Option<&'a str>,
}

/// Where a question was asked, and what saved facts are looked up for it.
struct Place {
    /// The source itself and how to read it.
    about: String,
    /// The words of it that were selected.
    quote: Option<String>,
    excerpt: Option<String>,
    /// Words of the source that a fact may match besides the question.
    topic: String,
    project_id: Option<String>,
    link: String,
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
    /// The question up to which the Agent had already been given the thread, as it was
    /// when this one was asked. Kept, so that what was approved does not change with
    /// the fate of another question.
    given_entry_id: Option<String>,
}

const COLUMNS: &str = "id, discussion_id, agent_id, agent_name, chat_id, question, excluded, \
    approved, question_entry_id, answer_entry_id, stopped, generation, \
    given_entry_id";

pub(super) const COLUMNS_R: &str = "r.id, r.discussion_id, r.agent_id, r.agent_name, r.chat_id, \
    r.question, r.excluded, r.approved, r.question_entry_id, r.answer_entry_id, r.stopped, \
    r.generation, r.given_entry_id";

pub(super) struct ViewHints {
    pub(super) message_id: Option<String>,
    pub(super) was_resumed: bool,
    pub(super) resumed_turn_id: Option<String>,
    pub(super) chat_queue_paused: Option<bool>,
}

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
        given_entry_id: row.get(12)?,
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

/// Whether the invited Agent's own session answered in this turn, or in one it goes on
/// with: only it can answer for the Agent.
pub(crate) fn answered_by(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    agent_id: &str,
) -> Result<bool, Error> {
    let turns = serde_json::to_string(&turns_answering(connection, chat_id, turn_id)?)?;
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_context_receipts r
             JOIN chat_submission_attempts a ON a.id = r.attempt_id
             WHERE a.turn_id IN (SELECT value FROM json_each(?1))
               AND (r.participant = ?2 OR r.participant LIKE ?2 || '/%'))",
        )?
        .query_row([turns.as_str(), agent_id], |row| row.get(0))?)
}

/// The saved Chat input of a request: the host records it under the request's ID, or
/// under the ID of the latest resume.
pub(crate) fn input_of(connection: &Connection, request_id: &str) -> Result<Option<String>, Error> {
    let command: Option<String> = connection
        .query_row(
            "SELECT resume_command FROM agent_requests WHERE id = ?1",
            [request_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    saved_input(connection, command.as_deref().unwrap_or(request_id))
}

/// The Chat input the host saved under a command ID, if it has.
pub(crate) fn saved_input(
    connection: &Connection,
    command_id: &str,
) -> Result<Option<String>, Error> {
    Ok(crate::write_scope::request_outcome(connection, command_id)?
        .and_then(|(_, outcome)| serde_json::from_str::<String>(&outcome).ok()))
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

/// Who the Agent is, sent with every Turn addressed to it.
fn defaults_section(agent: &Agent) -> ContextSection {
    profile_section(agent, format!("You are {}.", agent.name))
}

/// An Agent's defaults: `opening`, then its instructions and preferences.
pub(crate) fn profile_section(agent: &Agent, opening: String) -> ContextSection {
    let mut defaults = opening;
    for part in [&agent.instructions, &agent.preferences] {
        if !part.trim().is_empty() {
            defaults.push_str("\n\n");
            defaults.push_str(part.trim());
        }
    }
    ContextSection::new(
        format!("agent:{}:defaults", agent.id),
        ContextSectionKind::AgentDefaults,
        defaults,
    )
}

/// What a linked record is, as a person says it.
pub(crate) fn kind_word(kind: ChatLinkKind) -> &'static str {
    match kind {
        ChatLinkKind::Project => "Project",
        ChatLinkKind::Ticket => "Ticket",
        ChatLinkKind::Document => "Document",
        ChatLinkKind::Plan => "Plan",
    }
}

/// One linked record as an Agent is told of it.
pub(crate) fn record_line(record: &crate::ChatLinkedRecord) -> String {
    let name = record.reference.as_deref().unwrap_or(&record.id);
    format!("{} {name}: {}", kind_word(record.kind), record.title)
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
    /// Exactly what sending `question` to `agent_id` from this discussion would supply
    /// now, in order. Sections named in `excluded` are left out. Reads only.
    pub fn preview_agent_context(
        &self,
        discussion_id: &str,
        agent_id: &str,
        question: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let agent = workspace.agent(agent_id)?;
            let chat = workspace.usable_discussion_chat(discussion_id, &agent)?;
            let given = workspace.given_through(discussion_id, agent_id, chat.as_deref())?;
            let thread = workspace.unseen_thread(
                discussion_id,
                agent_id,
                chat.as_deref(),
                given.as_deref(),
                None,
            )?;
            let asked = Asked {
                question,
                harness: None,
                excluded,
                change: None,
                thread: thread.as_deref(),
            };
            workspace.agent_context(discussion_id, agent_id, asked)
        })
    }

    /// The Chat of the discussion that a question to this Agent goes to: one they may
    /// answer in as it runs now, and not one that came back from a backup, whose
    /// session holds nobody knows what. A Chat outside Trash comes first, then one
    /// they are responsible for, then the one they were asked in last.
    fn usable_discussion_chat(
        &self,
        discussion_id: &str,
        agent: &Agent,
    ) -> Result<Option<String>, Error> {
        let chats: Vec<String> = self
            .connection
            .prepare_cached(
                "SELECT d.chat_id FROM discussion_chats d
                 LEFT JOIN agent_requests r ON r.chat_id = d.chat_id
                 WHERE d.discussion_id = ?1
                 GROUP BY d.chat_id
                 ORDER BY MAX(CASE WHEN r.agent_id = ?2 THEN r.rowid END) DESC,
                          MAX(r.rowid) DESC",
            )?
            .query_map([discussion_id, &agent.id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut best: Option<((bool, bool), String)> = None;
        for chat_id in chats {
            let chat = self.chat(&chat_id)?;
            // A question put into a Chat that is changing hands would wait there.
            if self.chat_work_waits(&chat_id)?
                || !self.asked_since_restore(&chat_id)?
                || !self.agent_answers_in(&chat, &agent.id, agent.runs_with.harness.as_str())?
            {
                continue;
            }
            let responsible = self.chat_owner(&chat_id)?.agent;
            let rank = (
                chat.trashed,
                responsible.is_none_or(|owner| owner.id != agent.id),
            );
            if best.as_ref().is_none_or(|(best, _)| rank < *best) {
                best = Some((rank, chat_id));
            }
        }
        Ok(best.map(|(_, chat_id)| chat_id))
    }

    fn asked_since_restore(&self, chat_id: &str) -> Result<bool, Error> {
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_requests
             WHERE chat_id = ?1 AND generation = ?2)",
            [chat_id, &generation],
            |row| row.get(0),
        )?)
    }

    pub fn discussion_history(&self, discussion_id: &str) -> Result<DiscussionHistory, Error> {
        self.read(|workspace| {
            if let Some(chat_id) = workspace.discussion_chat(discussion_id)? {
                return Ok(if workspace.asked_since_restore(&chat_id)? {
                    DiscussionHistory::Here
                } else {
                    DiscussionHistory::Restored
                });
            }
            if let Some(since_restore) =
                crate::design_messages::sent_here(&workspace.connection, discussion_id)?
            {
                return Ok(if since_restore {
                    DiscussionHistory::Here
                } else {
                    DiscussionHistory::Restored
                });
            }
            let replied: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM discussion_entries
                 WHERE discussion_id = ?1 AND editing_agent IS NOT NULL)",
                [discussion_id],
                |row| row.get(0),
            )?;
            Ok(if replied {
                DiscussionHistory::NotOnThisComputer
            } else {
                DiscussionHistory::NoAgent
            })
        })
    }

    /// The latest question that reached the Agent in `chat_id`, the Chat it answers in:
    /// its session holds the thread up to there. One that still waits, or was stopped or
    /// removed before it left, told the Agent nothing. One the person sent without the
    /// thread says nothing of what was written before it.
    fn given_through(
        &self,
        discussion_id: &str,
        agent_id: &str,
        chat_id: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(chat_id) = chat_id else {
            return Ok(None);
        };
        let thread = format!("discussion:{discussion_id}:thread");
        // A handover closes the sessions of both sides: what they were given is gone.
        let closed: i64 = self.connection.query_row(
            "SELECT COALESCE(MAX(position), 0) FROM chat_handovers
             WHERE chat_id = ?1 AND phase = 'accepted'
               AND (from_agent_id = ?2 OR to_agent_id = ?2)",
            [chat_id, agent_id],
            |row| row.get(0),
        )?;
        Ok(self
            .connection
            .prepare_cached(
                "SELECT r.question_entry_id
                 FROM agent_requests r
                 WHERE r.chat_id = ?1
                   AND r.discussion_id = ?2
                   AND r.agent_id = ?3
                   AND (?5 = 0 OR EXISTS (
                       SELECT 1 FROM request_outcomes ro
                       JOIN chat_messages m ON m.id = json_extract(ro.outcome, '$')
                       WHERE ro.id IN (r.id, r.resume_command) AND json_valid(ro.outcome)
                         AND m.position > ?5
                   ))
                   AND (r.excluded = '[]' OR NOT EXISTS (
                       SELECT 1 FROM json_each(r.excluded) e WHERE e.value = ?4
                   ))
                   AND (
                       EXISTS (
                           SELECT 1 FROM request_outcomes ro
                           JOIN chat_submission_attempts a
                             ON json_valid(ro.outcome)
                            AND json_type(ro.outcome) = 'text'
                            AND a.message_id = json_extract(ro.outcome, '$')
                            AND a.delivery IN ('possible', 'acknowledged', 'uncertain')
                           WHERE ro.id = r.id
                       )
                       OR (
                           r.resume_command IS NOT NULL AND EXISTS (
                               SELECT 1 FROM request_outcomes ro
                               JOIN chat_submission_attempts a
                                 ON json_valid(ro.outcome)
                                AND json_type(ro.outcome) = 'text'
                                AND a.message_id = json_extract(ro.outcome, '$')
                                AND a.delivery IN ('possible', 'acknowledged', 'uncertain')
                               WHERE ro.id = r.resume_command
                           )
                       )
                   )
                 ORDER BY r.rowid DESC
                 LIMIT 1",
            )?
            .query_row(
                params![chat_id, discussion_id, agent_id, thread, closed],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// What was written in the discussion after the entry `given` and before the entry
    /// `before`, without the Agent's own answers in `chat_id`, which its session holds.
    /// `None` when it has missed nothing.
    fn unseen_thread(
        &self,
        discussion_id: &str,
        agent_id: &str,
        chat_id: Option<&str>,
        given: Option<&str>,
        before: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let own_answers: std::collections::HashSet<String> = match chat_id {
            Some(chat_id) => self
                .connection
                .prepare_cached(
                    "SELECT answer_entry_id FROM agent_requests
                     WHERE chat_id = ?1 AND discussion_id = ?2 AND agent_id = ?3
                       AND answer_entry_id IS NOT NULL",
                )?
                .query_map(params![chat_id, discussion_id, agent_id], |row| row.get(0))?
                .collect::<Result<_, _>>()?,
            None => std::collections::HashSet::new(),
        };
        let entry_created_at = |entry_id: &str| -> Result<Option<String>, Error> {
            Ok(self
                .connection
                .prepare_cached(
                    "SELECT created_at FROM discussion_entries
                     WHERE id = ?1 AND discussion_id = ?2",
                )?
                .query_row(params![entry_id, discussion_id], |row| row.get(0))
                .optional()?)
        };
        let before_bound: Option<(String, &str)> = match before {
            Some(id) => entry_created_at(id)?.map(|ts| (ts, id)),
            None => None,
        };
        let given_bound: Option<(String, &str)> = match given {
            Some(id) => entry_created_at(id)?
                .filter(|ts| {
                    before_bound
                        .as_ref()
                        .is_none_or(|(b_ts, b_id)| (ts.as_str(), id) < (b_ts.as_str(), *b_id))
                })
                .map(|ts| (ts, id)),
            None => None,
        };
        let seen_before = given_bound.is_some();
        let mut kept = Vec::new();
        let mut room = THREAD_CHARS;
        let mut collect = |mut rows: rusqlite::Rows<'_>| -> Result<(), Error> {
            while let Some(row) = rows.next()? {
                let id = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                if own_answers.contains(id) {
                    continue;
                }
                let agent = row
                    .get_ref(1)?
                    .as_str_or_null()
                    .map_err(rusqlite::Error::from)?;
                let body = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
                let text: String = body.chars().take(room).collect();
                room -= text.chars().count();
                kept.push(format!(
                    "{}:\n{}",
                    agent.unwrap_or("The person"),
                    quoted(&text)
                ));
                if room == 0 {
                    break;
                }
            }
            Ok(())
        };
        match (&before_bound, &given_bound) {
            (Some((b_ts, b_id)), Some((g_ts, g_id))) => {
                let mut stmt = self.connection.prepare_cached(
                    "SELECT id, editing_agent, body FROM discussion_entries
                     WHERE discussion_id = ?1
                       AND (created_at, id) < (?2, ?3)
                       AND (created_at, id) > (?4, ?5)
                     ORDER BY created_at DESC, id DESC",
                )?;
                collect(stmt.query(params![discussion_id, b_ts, b_id, g_ts, g_id])?)?;
            }
            (Some((b_ts, b_id)), None) => {
                let mut stmt = self.connection.prepare_cached(
                    "SELECT id, editing_agent, body FROM discussion_entries
                     WHERE discussion_id = ?1
                       AND (created_at, id) < (?2, ?3)
                     ORDER BY created_at DESC, id DESC",
                )?;
                collect(stmt.query(params![discussion_id, b_ts, b_id])?)?;
            }
            (None, Some((g_ts, g_id))) => {
                let mut stmt = self.connection.prepare_cached(
                    "SELECT id, editing_agent, body FROM discussion_entries
                     WHERE discussion_id = ?1
                       AND (created_at, id) > (?2, ?3)
                     ORDER BY created_at DESC, id DESC",
                )?;
                collect(stmt.query(params![discussion_id, g_ts, g_id])?)?;
            }
            (None, None) => {
                let mut stmt = self.connection.prepare_cached(
                    "SELECT id, editing_agent, body FROM discussion_entries
                     WHERE discussion_id = ?1
                     ORDER BY created_at DESC, id DESC",
                )?;
                collect(stmt.query([discussion_id])?)?;
            }
        }
        if kept.is_empty() {
            return Ok(None);
        }
        kept.reverse();
        Ok(Some(format!(
            "{}{}:\n\n{}",
            if seen_before {
                "Added to this discussion since you were last asked"
            } else {
                "Earlier comments and replies in this discussion. You have not seen them before"
            },
            if room == 0 {
                ", and older text is left out"
            } else {
                ""
            },
            kept.join("\n\n")
        )))
    }

    fn agent_context(
        &self,
        discussion_id: &str,
        agent_id: &str,
        asked: Asked<'_>,
    ) -> Result<Vec<ContextSection>, Error> {
        let discussion: Discussion = self.discussion(discussion_id, 1, 0)?.discussion;
        let source = &discussion.source.id;
        // A location that moved or went away is refused rather than guessed.
        let place = match (discussion.source.kind, &discussion.anchor_state) {
            (DiscussionSourceKind::Document, AnchorState::Missing | AnchorState::Ambiguous) => {
                return Err(Error::SelectionNotFound);
            }
            (DiscussionSourceKind::Document, _) => self.document_place(
                source,
                discussion
                    .anchor
                    .as_ref()
                    .map(|anchor| anchor.quote.as_str()),
            )?,
            (
                DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate,
                AnchorState::Missing | AnchorState::Ambiguous,
            ) => return Err(Error::SelectionNotFound),
            (DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate, _) => self
                .ticket_place(
                    &discussion.source,
                    discussion
                        .anchor
                        .as_ref()
                        .map(|anchor| anchor.quote.as_str()),
                )?,
            (DiscussionSourceKind::Attachment, AnchorState::Changed | AnchorState::Unavailable) => {
                return Err(Error::FileLocation(
                    "the File changed or cannot be read; move the pin first",
                ));
            }
            (DiscussionSourceKind::Attachment, _) => {
                let file = discussion
                    .file
                    .as_ref()
                    .ok_or(Error::FileLocation("the discussion has no location"))?;
                self.file_place(source, &file.pinned)?
            }
            (DiscussionSourceKind::Plan, _) => self.plan_place(source)?,
            // A pin on an Artifact is on one kept version, so a later version does not
            // make it stale.
            (DiscussionSourceKind::Artifact, AnchorState::Unavailable) => {
                return Err(Error::FileLocation(
                    "the reviewed File is not available on this computer",
                ));
            }
            (DiscussionSourceKind::Artifact, _) => {
                let file = discussion
                    .file
                    .as_ref()
                    .ok_or(Error::FileLocation("the discussion has no location"))?;
                self.artifact_place(source, &file.pinned)?
            }
        };
        self.context_sections(discussion_id, place, agent_id, asked)
    }

    /// [`Workspace::preview_agent_context`] for a comment not yet written: its sections
    /// name the discussion `new`. Reads only.
    pub fn preview_new_discussion_context(
        &self,
        source: &DiscussionSource,
        selection: Option<&NewSelection>,
        agent_id: &str,
        question: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let anchor =
                crate::discussions::preview_anchor(&workspace.connection, source, selection)?;
            let quote = anchor.as_ref().map(|anchor| anchor.quote.as_str());
            let place = match source.kind {
                DiscussionSourceKind::Document => workspace.document_place(&source.id, quote)?,
                DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                    workspace.ticket_place(source, quote)?
                }
                DiscussionSourceKind::Attachment => {
                    return Err(Error::FileLocation("a File has no text selection"));
                }
                DiscussionSourceKind::Plan => workspace.plan_place(&source.id)?,
                DiscussionSourceKind::Artifact => {
                    return Err(Error::FileLocation("an Artifact has no text selection"));
                }
            };
            let asked = Asked {
                question,
                harness: None,
                excluded,
                change: None,
                thread: None,
            };
            workspace.context_sections(NEW_DISCUSSION, place, agent_id, asked)
        })
    }

    /// [`Workspace::preview_new_discussion_context`] for a location in the current
    /// revision of a File. Reads only.
    #[allow(clippy::too_many_arguments)] // The location's parts, then the question's.
    pub fn preview_new_file_discussion_context(
        &self,
        attachment_id: &str,
        revision_id: Option<&str>,
        locator: &FileLocator,
        expected_locator: Option<&str>,
        agent_id: &str,
        question: &str,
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
            let asked = Asked {
                question,
                harness: None,
                excluded,
                change: None,
                thread: None,
            };
            workspace.context_sections(
                NEW_DISCUSSION,
                workspace.file_place(attachment_id, &pinned)?,
                agent_id,
                asked,
            )
        })
    }

    /// [`Workspace::preview_new_discussion_context`] for a place in one version of an
    /// Artifact. Reads only.
    #[allow(clippy::too_many_arguments)] // The place's parts, then the question's.
    pub fn preview_new_artifact_discussion_context(
        &self,
        artifact_id: &str,
        version_id: &str,
        member: &str,
        locator: &FileLocator,
        agent_id: &str,
        question: &str,
        excluded: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        self.read(|workspace| {
            let pinned = crate::discussions::artifacts::pin(
                &workspace.connection,
                artifact_id,
                version_id,
                member,
                locator,
            )?;
            let asked = Asked {
                question,
                harness: None,
                excluded,
                change: None,
                thread: None,
            };
            workspace.context_sections(
                NEW_DISCUSSION,
                workspace.artifact_place(artifact_id, &pinned)?,
                agent_id,
                asked,
            )
        })
    }

    /// What the send adds to a previewed context: the change it asks for and the
    /// Agent's advisers. `discussion_id` is `None` for a comment not yet written. Reads
    /// only.
    pub fn complete_context_preview(
        &self,
        sections: Vec<ContextSection>,
        discussion_id: Option<&str>,
        agent_id: &str,
        change: Option<&crate::ChangeTarget>,
    ) -> Result<Vec<ContextSection>, Error> {
        let mut sections = sections;
        let id = discussion_id.unwrap_or(NEW_DISCUSSION);
        if let Some(target) = change {
            // Where `context_sections` puts it: before the quoted words.
            let at = sections
                .iter()
                .position(|section| section.kind == ContextSectionKind::TaskContext)
                .unwrap_or(sections.len());
            sections.insert(
                at,
                ContextSection::new(
                    format!("discussion:{id}:change"),
                    ContextSectionKind::TaskContext,
                    crate::change_requests::instruction(target),
                ),
            );
        }
        // A Chat not created yet has no ID to name.
        let chat = match discussion_id {
            Some(discussion_id) => {
                self.usable_discussion_chat(discussion_id, &self.agent(agent_id)?)?
            }
            None => None,
        };
        let chat = chat.as_deref().unwrap_or(NEW_DISCUSSION);
        let addressing = Addressing::Addressed(AddressedInput {
            participant: Some(agent_id.to_owned()),
            sections,
            retire_session: false,
            model: SessionModel::Chat,
        });
        match self.extend_lead_addressing(chat, addressing)? {
            Addressing::Addressed(input) => Ok(input.sections),
            Addressing::Ordinary | Addressing::Held { .. } => {
                Err(Error::Chat("the context could not be previewed".to_owned()))
            }
        }
    }

    /// A question on a whole Plan. A requirement is asked about on the spec Document, so
    /// only its reference is given here.
    fn plan_place(&self, plan_id: &str) -> Result<Place, Error> {
        let plan = crate::plans::ensure_active(&self.connection, plan_id)?;
        let mut about = format!("Plan {:?}.", plan.name);
        let purpose = plan.purpose.trim();
        if !purpose.is_empty() {
            let cut: String = purpose.chars().take(EXCERPT_CHARS).collect();
            about.push_str(&format!(" Its purpose:\n{}\n\n", quoted(&cut)));
        } else {
            about.push(' ');
        }
        about.push_str(&format!("Read it with `ticketd plan show {}`.", plan.id));
        if let Some(spec) = &plan.spec_document_id {
            about.push_str(&format!(
                " Read its spec with `ticketd document show {spec}`."
            ));
        }
        Ok(Place {
            topic: format!("{}\n{purpose}", plan.name),
            link: format!("ticketd://plan/{}", plan.id),
            project_id: self.plan_project(&plan)?,
            about,
            quote: None,
            excerpt: None,
        })
    }

    /// A Plan is filed under no Project of its own; its spec's is the one it is about.
    fn plan_project(&self, plan: &crate::plans::Plan) -> Result<Option<String>, Error> {
        match &plan.spec_document_id {
            Some(spec) => self
                .connection
                .prepare_cached("SELECT project_id FROM documents WHERE id = ?1")?
                .query_row([spec], |row| row.get(0))
                .optional()?
                .ok_or_else(|| Error::DocumentNotFound(spec.clone())),
            None => Ok(None),
        }
    }

    fn document_place(&self, document_id: &str, quote: Option<&str>) -> Result<Place, Error> {
        let heading = crate::documents::HEADING;
        let (title, trashed, project_id, body): (String, bool, Option<String>, Option<String>) =
            self.connection
                .prepare_cached(&format!(
                    "SELECT CASE WHEN d.title IS NOT NULL THEN d.title ELSE {heading} END,
                            d.trashed, d.project_id,
                            CASE WHEN ?2 AND d.trashed = 0 THEN d.body END
                     FROM documents d WHERE d.id = ?1"
                ))?
                .query_row(params![document_id, quote.is_some()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()?
                .ok_or_else(|| Error::DocumentNotFound(document_id.to_owned()))?;
        if trashed {
            return Err(Error::DocumentTrashed(document_id.to_owned()));
        }
        let about =
            format!("Document {title:?}. Read it with `ticketd document show {document_id}`.");
        let excerpt = quote
            .zip(body.as_deref())
            .and_then(|(quote, body)| crate::discussions::paragraph_around(body, quote))
            .map(|text| text.chars().take(EXCERPT_CHARS).collect::<String>());
        Ok(Place {
            topic: format!("{title}\n{}", quote.unwrap_or_default()),
            link: format!("ticketd://document/{document_id}"),
            project_id,
            about,
            quote: quote.map(str::to_owned),
            excerpt,
        })
    }

    /// A Ticket's description or one of its updates.
    fn ticket_place(&self, source: &DiscussionSource, quote: Option<&str>) -> Result<Place, Error> {
        let ticket_id = source.ticket_id().unwrap_or(&source.id);
        let update_activity = source.update_ids().map(|(_, activity_id)| activity_id);
        let need_ticket_body = quote.is_some() && update_activity.is_none();
        let (reference, title, trashed, project_id, ticket_body): (
            String,
            String,
            bool,
            Option<String>,
            Option<String>,
        ) = self
            .connection
            .prepare_cached(
                "SELECT reference, title, trashed, project_id,
                        CASE WHEN ?2 AND trashed = 0 THEN body END
                 FROM tickets WHERE id = ?1",
            )?
            .query_row(params![ticket_id, need_ticket_body], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .optional()?
            .ok_or_else(|| Error::NotFound(ticket_id.to_owned()))?;
        if trashed {
            return Err(Error::Trashed(reference));
        }
        let (what, body) = match update_activity {
            None => ("Ticket", ticket_body),
            Some(activity_id) => {
                let brief: Option<String> = self
                    .connection
                    .prepare_cached(
                        "SELECT CASE WHEN ?3 THEN brief END
                         FROM activities WHERE ticket_id = ?1 AND id = ?2",
                    )?
                    .query_row(params![ticket_id, activity_id, quote.is_some()], |row| {
                        row.get(0)
                    })
                    .optional()?
                    .ok_or_else(|| Error::ActivityNotFound(activity_id.to_owned()))?;
                ("An update on Ticket", brief)
            }
        };
        let excerpt = quote
            .zip(body.as_deref())
            .and_then(|(quote, body)| crate::discussions::paragraph_around(body, quote))
            .map(|text| text.chars().take(EXCERPT_CHARS).collect::<String>());
        Ok(Place {
            about: format!(
                "{what} {reference} {title:?}. Read it with `ticketd show {reference}`."
            ),
            topic: format!("{title}\n{}", quote.unwrap_or_default()),
            link: format!("ticketd://ticket/{reference}"),
            project_id,
            quote: quote.map(str::to_owned),
            excerpt,
        })
    }

    fn file_place(&self, attachment_id: &str, pinned: &FileRevisionRef) -> Result<Place, Error> {
        // Words taken from the File stay apart from instructions, and match memories.
        let (quote, excerpt) = file_words(pinned);
        let topic = match &quote {
            Some(quote) => format!("{}\n{quote}", pinned.filename),
            None => pinned.filename.clone(),
        };
        Ok(Place {
            about: file_passage(attachment_id, pinned),
            quote,
            excerpt,
            topic,
            project_id: None,
            link: self.attachment_uri(attachment_id)?,
        })
    }

    fn artifact_place(&self, artifact_id: &str, pinned: &FileRevisionRef) -> Result<Place, Error> {
        let spot = pinned
            .artifact
            .as_ref()
            .ok_or(Error::FileLocation("the discussion names no version"))?;
        let artifact = self.artifact(artifact_id, Some(&spot.version_id))?;
        let member = artifact
            .version
            .members
            .iter()
            .find(|member| member.name == spot.member)
            .ok_or(Error::FileLocation("the version has no such File"))?;
        let (quote, excerpt) = file_words(pinned);
        let mut about = format!(
            "Artifact {:?} version v{} ({artifact_id}, version {}), File {:?}.\n",
            artifact.title, artifact.version.number, spot.version_id, spot.member
        );
        about.push_str(&file_passage(&member.file_id, pinned));
        Ok(Place {
            about,
            topic: match &quote {
                Some(quote) => format!("{}\n{quote}", artifact.title),
                None => artifact.title.clone(),
            },
            quote,
            excerpt,
            project_id: None,
            link: self.artifact_uri(artifact_id, &ArtifactPin::Version(spot.version_id.clone()))?,
        })
    }

    /// The Project whose facts belong in a discussion. A File is in no one Project.
    pub(crate) fn discussion_project(&self, discussion_id: &str) -> Result<Option<String>, Error> {
        let source = crate::discussions::source_of(&self.connection, discussion_id)?;
        match source.kind {
            DiscussionSourceKind::Document => self
                .connection
                .prepare_cached("SELECT project_id FROM documents WHERE id = ?1")?
                .query_row([&source.id], |row| row.get(0))
                .optional()?
                .ok_or_else(|| Error::DocumentNotFound(source.id)),
            DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                let ticket_id = source.ticket_id().unwrap_or(&source.id);
                self.connection
                    .prepare_cached("SELECT project_id FROM tickets WHERE id = ?1")?
                    .query_row([ticket_id], |row| row.get(0))
                    .optional()?
                    .ok_or_else(|| Error::NotFound(ticket_id.to_owned()))
            }
            DiscussionSourceKind::Attachment | DiscussionSourceKind::Artifact => Ok(None),
            DiscussionSourceKind::Plan => {
                self.plan_project(&crate::plans::get(&self.connection, &source.id)?)
            }
        }
    }

    /// [`Workspace::discussion_project`], or none when its source cannot be read.
    fn readable_discussion_project(&self, discussion_id: &str) -> Result<Option<String>, Error> {
        match self.discussion_project(discussion_id) {
            Err(error) if unreadable_source(&error).is_some() => Ok(None),
            project => project,
        }
    }

    /// The context of words typed in a discussion's Chat. Only a send from the
    /// discussion is about its source, so these go on without one that cannot be read.
    fn context_for_words(
        &self,
        discussion_id: &str,
        agent_id: &str,
        asked: Asked<'_>,
    ) -> Result<Vec<ContextSection>, Error> {
        match self.agent_context(discussion_id, agent_id, asked) {
            Err(error) if unreadable_source(&error).is_some() => {
                self.context_without_source(discussion_id, agent_id, asked)
            }
            sections => sections,
        }
    }

    /// What goes with words typed in a discussion's Chat once its source changed or went
    /// away: the Agent's own sections, and that the earlier excerpt may be out of date.
    fn context_without_source(
        &self,
        discussion_id: &str,
        agent_id: &str,
        asked: Asked<'_>,
    ) -> Result<Vec<ContextSection>, Error> {
        let agent = self.agent(agent_id)?;
        let mut sections = vec![defaults_section(&agent)];
        sections.extend(self.memory_sections(
            &agent.id,
            self.readable_discussion_project(discussion_id)?.as_deref(),
            asked.harness.unwrap_or(agent.runs_with.harness.as_str()),
            asked.question,
            None,
            asked.excluded,
        )?);
        sections.retain(|section| !asked.excluded.contains(&section.id));
        sections.push(ContextSection::new(
            format!("discussion:{discussion_id}:source-changed"),
            ContextSectionKind::TaskContext,
            "The source this discussion is about has changed or is gone. An excerpt of it \
             given earlier in this conversation may be out of date."
                .to_owned(),
        ));
        Ok(sections)
    }

    /// The Agent's own sections, then where the question was asked.
    fn context_sections(
        &self,
        discussion_id: &str,
        place: Place,
        agent_id: &str,
        asked: Asked<'_>,
    ) -> Result<Vec<ContextSection>, Error> {
        let agent: Agent = self.agent(agent_id)?;
        let Place {
            about: mut passage,
            quote,
            excerpt,
            topic,
            project_id,
            link,
        } = place;
        // An outcome is the person's to confirm, so the reply only proposes one.
        passage.push_str(
            " If this should become a ticket, propose a title and description in your reply. \
             The person creates it from the discussion; do not create it yourself.",
        );
        if let Some(quote) = &quote {
            passage.push_str("\n\nSelected passage:\n");
            passage.push_str(&quoted(quote));
        }
        let mut sections = vec![defaults_section(&agent)];
        sections.extend(self.memory_sections(
            &agent.id,
            project_id.as_deref(),
            asked.harness.unwrap_or(agent.runs_with.harness.as_str()),
            &format!("{}\n{topic}", asked.question),
            Some(&link),
            asked.excluded,
        )?);
        // Before the quoted words, and never left out: it is what was asked for.
        sections.retain(|section| !asked.excluded.contains(&section.id));
        if let Some(change) = asked.change {
            sections.push(ContextSection::new(
                format!("discussion:{discussion_id}:change"),
                ContextSectionKind::TaskContext,
                change.to_owned(),
            ));
        }
        let kept = sections.len();
        sections.push(ContextSection::new(
            format!("discussion:{discussion_id}:passage"),
            ContextSectionKind::TaskContext,
            passage,
        ));
        if let Some(excerpt) = excerpt {
            sections.push(ContextSection::new(
                format!("discussion:{discussion_id}:surrounding"),
                ContextSectionKind::TaskContext,
                format!("Surrounding paragraph:\n{}", quoted(&excerpt)),
            ));
        }
        if let Some(thread) = asked.thread {
            sections.push(ContextSection::new(
                format!("discussion:{discussion_id}:thread"),
                ContextSectionKind::TaskContext,
                thread.to_owned(),
            ));
        }
        let quoted_sections = sections.split_off(kept);
        sections.extend(
            quoted_sections
                .into_iter()
                .filter(|section| !asked.excluded.contains(&section.id)),
        );
        Ok(sections)
    }

    /// Record a person's explicit send: the question in the discussion, the request and,
    /// the first time, the discussion's Chat, all in one write. Nothing is sent here;
    /// the caller then saves `question` as that Chat's input under `request_id`.
    /// Repeating the same request returns it; changed contents are refused.
    pub fn request_agent(&mut self, request: NewAgentRequest) -> Result<AgentRequest, Error> {
        self.in_immediate_write(|workspace| workspace.request_agent_in(&request))
    }

    /// [`Workspace::request_agent`] inside a write the caller already holds.
    pub(crate) fn request_agent_in(
        &mut self,
        request: &NewAgentRequest,
    ) -> Result<AgentRequest, Error> {
        if request.question.trim().is_empty() {
            return Err(Error::EmptyComment);
        }
        if let Some(known) = one(&self.connection, &request.request_id)? {
            return self.repeated(known, request);
        }
        let entry =
            self.reply_to_discussion(&request.discussion_id, None, &request.question, None)?;
        self.save_request(request, entry.id)
    }

    /// [`Workspace::request_agent`] as the first words of a new discussion, in the same
    /// write. `request.discussion_id` is ignored.
    pub fn request_agent_in_new_discussion(
        &mut self,
        source: &DiscussionSource,
        selection: Option<&NewSelection>,
        mut request: NewAgentRequest,
    ) -> Result<AgentRequest, Error> {
        self.in_immediate_write(|workspace| {
            if let Some(known) = one(&workspace.connection, &request.request_id)? {
                request.discussion_id = known.discussion_id.clone();
                request.excluded = in_discussion(&request.excluded, &known.discussion_id);
                return workspace.repeated(known, &request);
            }
            let discussion =
                workspace.start_discussion(source, selection, &request.question, None)?;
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

    /// [`Workspace::request_agent_in_new_discussion`] on a place in one version of an
    /// Artifact.
    pub fn request_agent_in_new_artifact_discussion(
        &mut self,
        artifact_id: &str,
        version_id: &str,
        member: &str,
        locator: &FileLocator,
        mut request: NewAgentRequest,
    ) -> Result<AgentRequest, Error> {
        self.in_immediate_write(|workspace| {
            if let Some(known) = one(&workspace.connection, &request.request_id)? {
                request.discussion_id = known.discussion_id.clone();
                request.excluded = in_discussion(&request.excluded, &known.discussion_id);
                return workspace.repeated(known, &request);
            }
            let discussion = workspace.start_artifact_discussion(
                artifact_id,
                version_id,
                member,
                locator,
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
        let change = self.change_instruction(&request.request_id)?;
        let agent = self.agent(&request.agent_id)?;
        let chat = self.usable_discussion_chat(&request.discussion_id, &agent)?;
        let given =
            self.given_through(&request.discussion_id, &request.agent_id, chat.as_deref())?;
        let thread = self.unseen_thread(
            &request.discussion_id,
            &request.agent_id,
            chat.as_deref(),
            given.as_deref(),
            Some(&question_entry_id),
        )?;
        let sections = self.agent_context(
            &request.discussion_id,
            &request.agent_id,
            Asked {
                question: &request.question,
                harness: None,
                excluded: &request.excluded,
                change: change.as_deref(),
                thread: thread.as_deref(),
            },
        )?;
        let chat_id = self.bind_discussion_chat(request, &agent)?;
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        self.connection.execute(
            "INSERT INTO agent_requests (id, discussion_id, agent_id, agent_name, chat_id,
               question, excluded, approved, question_entry_id, generation, given_entry_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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
                given,
            ],
        )?;
        let known = one(&self.connection, &request.request_id)?
            .ok_or_else(|| Error::Chat("the request was not saved".to_owned()))?;
        self.view(known)
    }

    /// The discussion's Chat the Agent is asked in, made on their own Chat app when
    /// they may answer in none.
    fn bind_discussion_chat(
        &mut self,
        request: &NewAgentRequest,
        agent: &Agent,
    ) -> Result<String, Error> {
        if let Some(chat_id) = self.usable_discussion_chat(&request.discussion_id, agent)? {
            if self.chat(&chat_id)?.trashed {
                return Err(Error::ChatTrashed(chat_id));
            }
            return Ok(chat_id);
        }
        let mut chat = request.chat.clone();
        chat.harness = agent.runs_with.harness.as_str().to_owned();
        let source = crate::discussions::source_of(&self.connection, &request.discussion_id)?;
        // Chats have no File link; the discussion itself leads back to the location.
        let link = match source.kind {
            DiscussionSourceKind::Document => Some(ChatLink {
                kind: ChatLinkKind::Document,
                id: source.id,
            }),
            DiscussionSourceKind::Ticket | DiscussionSourceKind::TicketUpdate => {
                source.ticket_id().map(|id| ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: id.to_owned(),
                })
            }
            DiscussionSourceKind::Attachment | DiscussionSourceKind::Artifact => None,
            DiscussionSourceKind::Plan => Some(ChatLink {
                kind: ChatLinkKind::Plan,
                id: source.id,
            }),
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

    /// The discussion's Chat that was asked last on this desktop, if a request ever
    /// made one.
    pub fn discussion_chat(&self, discussion_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT d.chat_id FROM discussion_chats d
                 LEFT JOIN agent_requests r ON r.chat_id = d.chat_id
                 WHERE d.discussion_id = ?1 ORDER BY r.rowid DESC LIMIT 1",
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

    /// The discussion's Chats whose latest ended Turn is published in it: reading the
    /// discussion then reads that outcome. A Turn it never received stays for the Chat.
    pub fn chats_shown_by_discussion(&self, discussion_id: &str) -> Result<Vec<String>, Error> {
        Ok(self
            .connection
            .prepare(
                "SELECT d.chat_id FROM discussion_chats d
                 JOIN agent_requests r
                   ON r.discussion_id = d.discussion_id AND r.chat_id = d.chat_id
                 WHERE d.discussion_id = ?1 AND r.answer_entry_id IS NOT NULL
                   AND r.turn_id = (SELECT id FROM chat_turns
                                    WHERE chat_id = d.chat_id AND state <> 'active'
                                    ORDER BY position DESC LIMIT 1)",
            )?
            .query_map([discussion_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// Every request made from a discussion on this desktop, oldest first.
    pub fn agent_requests(&self, discussion_id: &str) -> Result<Vec<AgentRequest>, Error> {
        self.read(|workspace| {
            let rows = {
                let mut statement = workspace.connection.prepare_cached(&format!(
                    "SELECT {COLUMNS_R}, r.resume_command IS NOT NULL, r.resumed_turn_id,
                            ro.outcome, c.queue_paused
                     FROM agent_requests r
                     LEFT JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                     LEFT JOIN chats c ON c.id = r.chat_id
                     WHERE r.discussion_id = ?1
                     ORDER BY r.rowid"
                ))?;
                statement
                    .query_map([discussion_id], |row| {
                        Ok((
                            stored_row(row)?,
                            row.get::<_, bool>(13)?,
                            row.get::<_, Option<String>>(14)?,
                            row.get::<_, Option<String>>(15)?,
                            row.get::<_, Option<bool>>(16)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if rows.is_empty() {
                return Ok(Vec::new());
            }
            let generation = crate::chats::journal::workspace_generation(&workspace.connection)?;
            let items = rows
                .into_iter()
                .map(
                    |(request, was_resumed, resumed_turn_id, outcome, chat_queue_paused)| {
                        let message_id =
                            outcome.and_then(|json| serde_json::from_str::<String>(&json).ok());
                        (
                            request,
                            ViewHints {
                                message_id,
                                was_resumed,
                                resumed_turn_id,
                                chat_queue_paused,
                            },
                        )
                    },
                )
                .collect();
            workspace.view_many(&generation, items)
        })
    }

    /// Change requests made from a discussion, with each request's raw baseline JSON.
    pub(crate) fn discussion_change_request_rows(
        &self,
        discussion_id: &str,
    ) -> Result<Vec<(AgentRequest, String)>, Error> {
        self.read(|workspace| {
            let rows = {
                let mut statement = workspace.connection.prepare_cached(&format!(
                    "SELECT {COLUMNS_R}, r.resume_command IS NOT NULL, r.resumed_turn_id,
                            ro.outcome, c.queue_paused, dcr.baseline
                     FROM agent_requests r
                     JOIN discussion_change_requests dcr ON dcr.request_id = r.id
                     LEFT JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                     LEFT JOIN chats c ON c.id = r.chat_id
                     WHERE r.discussion_id = ?1
                     ORDER BY r.rowid"
                ))?;
                statement
                    .query_map([discussion_id], |row| {
                        Ok((
                            stored_row(row)?,
                            row.get::<_, bool>(13)?,
                            row.get::<_, Option<String>>(14)?,
                            row.get::<_, Option<String>>(15)?,
                            row.get::<_, Option<bool>>(16)?,
                            row.get::<_, String>(17)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if rows.is_empty() {
                return Ok(Vec::new());
            }
            let generation = crate::chats::journal::workspace_generation(&workspace.connection)?;
            let mut items = Vec::with_capacity(rows.len());
            let mut baselines = Vec::with_capacity(rows.len());
            for (request, was_resumed, resumed_turn_id, outcome, chat_queue_paused, baseline) in
                rows
            {
                let message_id =
                    outcome.and_then(|json| serde_json::from_str::<String>(&json).ok());
                items.push((
                    request,
                    ViewHints {
                        message_id,
                        was_resumed,
                        resumed_turn_id,
                        chat_queue_paused,
                    },
                ));
                baselines.push(baseline);
            }
            let views = workspace.view_many(&generation, items)?;
            Ok(views.into_iter().zip(baselines).collect())
        })
    }

    fn view(&self, request: Stored) -> Result<AgentRequest, Error> {
        let (was_resumed, resumed_turn_id, outcome, chat_queue_paused): (
            bool,
            Option<String>,
            Option<String>,
            Option<bool>,
        ) = self
            .connection
            .prepare_cached(
                "SELECT r.resume_command IS NOT NULL, r.resumed_turn_id, ro.outcome, c.queue_paused
                 FROM agent_requests r
                 LEFT JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                 LEFT JOIN chats c ON c.id = r.chat_id
                 WHERE r.id = ?1",
            )?
            .query_row([&request.id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        let message_id = outcome.and_then(|json| serde_json::from_str::<String>(&json).ok());
        self.view_many(
            &generation,
            vec![(
                request,
                ViewHints {
                    message_id,
                    was_resumed,
                    resumed_turn_id,
                    chat_queue_paused,
                },
            )],
        )?
        .pop()
        .ok_or_else(|| Error::Chat("the request is unknown".to_owned()))
    }

    fn view_many(
        &self,
        generation: &str,
        items: Vec<(Stored, ViewHints)>,
    ) -> Result<Vec<AgentRequest>, Error> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let mut status_slots: Vec<usize> = Vec::new();
        let mut status_pairs: Vec<(&str, &str)> = Vec::new();
        for (idx, (request, hints)) in items.iter().enumerate() {
            let restored = request.generation != generation;
            if request.answer_entry_id.is_none()
                && !request.stopped
                && !restored
                && let Some(message) = hints.message_id.as_deref()
            {
                status_slots.push(idx);
                status_pairs.push((request.chat_id.as_str(), message));
            }
        }
        let mut statuses: Vec<Option<SettledStatus>> = vec![None; items.len()];
        if !status_pairs.is_empty() {
            for (idx, status) in status_slots
                .into_iter()
                .zip(settled_statuses(&self.connection, &status_pairs)?)
            {
                statuses[idx] = Some(status);
            }
        }

        let mut latest_turn_chats: Vec<&str> = Vec::new();
        let mut latest_turn_seen: HashSet<&str> = HashSet::new();
        for (idx, (request, hints)) in items.iter().enumerate() {
            let restored = request.generation != generation;
            let open = request.answer_entry_id.is_none() && !request.stopped && !restored;
            let needs_latest_turn = matches!(
                statuses[idx],
                Some(SettledStatus::Unanswered {
                    state: ChatTurnState::Interrupted | ChatTurnState::Unknown,
                    ..
                })
            ) || (open
                && hints.was_resumed
                && hints.message_id.is_none()
                && hints.resumed_turn_id.is_some());
            if needs_latest_turn && latest_turn_seen.insert(request.chat_id.as_str()) {
                latest_turn_chats.push(request.chat_id.as_str());
            }
        }
        let latest_turns: HashMap<String, Option<String>> = if latest_turn_chats.is_empty() {
            HashMap::new()
        } else {
            let chats_json = serde_json::to_string(&latest_turn_chats)?;
            let mut statement = self.connection.prepare_cached(
                "SELECT j.value,
                        (SELECT t.id FROM chat_turns t
                         WHERE t.chat_id = j.value
                         ORDER BY t.position DESC LIMIT 1)
                 FROM json_each(?1) j",
            )?;
            statement
                .query_map([&chats_json], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })?
                .collect::<Result<_, _>>()?
        };

        let mut requests = Vec::with_capacity(items.len());
        for ((request, hints), status) in items.into_iter().zip(statuses) {
            let restored = request.generation != generation;
            let open = request.answer_entry_id.is_none() && !request.stopped && !restored;
            let mut interrupted_turn_id: Option<String> = None;
            let state = if request.answer_entry_id.is_some() {
                AgentRequestState::Answered
            } else if request.stopped || restored {
                AgentRequestState::Stopped
            } else {
                match (&hints.message_id, status) {
                    // A resume that never left is not on its way: the person decides again.
                    (None, _) if hints.was_resumed => AgentRequestState::Unanswered,
                    (None, _) => AgentRequestState::Waiting,
                    (Some(_), Some(SettledStatus::Waiting { handed_over })) => {
                        if handed_over {
                            AgentRequestState::Working
                        } else {
                            AgentRequestState::Waiting
                        }
                    }
                    (Some(_), Some(SettledStatus::Unconfirmed)) => AgentRequestState::Unconfirmed,
                    // Settled but not yet written to the discussion.
                    (Some(_), Some(SettledStatus::Answered { .. })) => AgentRequestState::Working,
                    (Some(_), Some(SettledStatus::Unanswered { turn_id, state })) => {
                        if matches!(state, ChatTurnState::Interrupted | ChatTurnState::Unknown) {
                            interrupted_turn_id = Some(turn_id);
                        }
                        AgentRequestState::Unanswered
                    }
                    (Some(_), Some(SettledStatus::SetAside | SettledStatus::Missing) | None) => {
                        AgentRequestState::Stopped
                    }
                }
            };
            let interrupted = match interrupted_turn_id {
                Some(turn_id) => {
                    latest_turns
                        .get(&request.chat_id)
                        .and_then(|latest| latest.as_deref())
                        == Some(turn_id.as_str())
                }
                None => false,
            };
            let unsent_resume = if !interrupted
                && open
                && hints.was_resumed
                && hints.message_id.is_none()
                && let Some(resumed_turn_id) = &hints.resumed_turn_id
            {
                latest_turns
                    .get(&request.chat_id)
                    .and_then(|latest| latest.as_deref())
                    == Some(resumed_turn_id.as_str())
            } else {
                false
            };
            let resumable = interrupted || unsent_resume;
            let paused = state == AgentRequestState::Waiting
                && hints.message_id.is_some()
                && hints.chat_queue_paused.unwrap_or(false);
            requests.push(AgentRequest {
                id: request.id,
                discussion_id: request.discussion_id,
                agent_id: request.agent_id,
                agent_name: request.agent_name,
                chat_id: request.chat_id,
                question_entry_id: request.question_entry_id,
                answer_entry_id: request.answer_entry_id,
                resumable,
                paused,
                message_id: hints.message_id,
                state,
            });
        }
        Ok(requests)
    }

    fn input_was_handed_over(&self, message_id: &str) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM chat_submission_attempts
                 WHERE message_id = ?1 AND delivery IN ('possible', 'acknowledged', 'uncertain'))",
            )?
            .query_row([message_id], |row| row.get(0))?)
    }

    /// The saved facts for one question, each its own section so that it can be left
    /// out and so that receipts say which were supplied.
    pub(crate) fn memory_sections(
        &self,
        agent_id: &str,
        project_id: Option<&str>,
        harness: &str,
        query: &str,
        source: Option<&str>,
        excluded_sections: &[String],
    ) -> Result<Vec<ContextSection>, Error> {
        let excluded: Vec<String> = excluded_sections
            .iter()
            .filter_map(|section| section.strip_prefix(MEMORY_SECTION))
            .map(str::to_owned)
            .collect();
        let memories = self.recall_agent_memories(&MemoryRecall {
            agent_id,
            project_id,
            query,
            source,
            excluded: &excluded,
        })?;
        if !memories.is_empty() && !crate::memory_recall_isolated(harness) {
            return Ok(vec![ContextSection::new(
                WITHHELD_MEMORY.to_owned(),
                ContextSectionKind::Memory,
                String::new(),
            )]);
        }
        Ok(memories
            .into_iter()
            .map(|memory| ContextSection {
                id: format!("{MEMORY_SECTION}{}", memory.id),
                version: memory.revision,
                kind: ContextSectionKind::Memory,
                body: memory.text,
            })
            .collect())
    }

    /// Whether the participant's session was given a fact that is now forgotten,
    /// corrected, out of scope or left out of this message.
    pub(crate) fn session_holds_withdrawn_memory(
        &self,
        chat_id: &str,
        participant: &str,
        project_id: Option<&str>,
        excluded: &[String],
    ) -> Result<bool, Error> {
        if self.chat_session_unknown(chat_id, participant)? {
            return Ok(true);
        }
        let session_memories = self.chat_session_memories(chat_id, participant)?;
        let mut to_check = Vec::new();
        for (section_id, version) in &session_memories {
            let Some(memory_id) = section_id.strip_prefix(MEMORY_SECTION) else {
                continue;
            };
            if section_id == WITHHELD_MEMORY {
                continue;
            }
            if excluded.contains(section_id) {
                return Ok(true);
            }
            to_check.push((memory_id, version.as_str()));
        }
        self.any_memory_withdrawn(&to_check, project_id)
    }

    /// For whoever a handover gave the Chat to, or a message was already written for.
    /// An Agent in their own Home is still at home there, not a guest.
    fn handed_addressing(
        &self,
        chat_id: &str,
        message_id: &str,
        to: chat::Recipient,
    ) -> Result<Addressing, Error> {
        if self.home_chat_agent(chat_id)?.as_ref() == Some(&to.agent_id) {
            self.address_home_input(chat_id, message_id)
        } else {
            self.guest_addressing(chat_id, message_id, to, None)
        }
    }

    /// An Agent's Home Chat is addressed to it for its saved facts; its defaults are
    /// sent by the host with every Turn.
    fn address_home_input(&self, chat_id: &str, message_id: &str) -> Result<Addressing, Error> {
        let Some(agent_id) = self.home_chat_agent(chat_id)? else {
            return Ok(Addressing::Ordinary);
        };
        if let Err(Error::AutomationAgentNotFound(_)) = self.agent(&agent_id) {
            return Ok(held("the Agent is no longer available"));
        }
        let project = self
            .resolve_chat_project(chat_id)?
            .map(|project| project.id);
        let mut excluded = self.left_out(chat_id, message_id)?;
        excluded.extend(crate::chats::handover::not_passed_on(
            &self.connection,
            chat_id,
            Some(&agent_id),
        )?);
        let sections = self.home_memory_sections(
            &agent_id,
            project.as_deref(),
            &self.chat(chat_id)?.harness,
            &self.chat_input_text(message_id)?,
            &excluded,
        )?;
        let retire_session =
            self.session_holds_withdrawn_memory(chat_id, &agent_id, project.as_deref(), &excluded)?;
        Ok(Addressing::Addressed(AddressedInput {
            participant: Some(agent_id),
            sections,
            retire_session,
            model: SessionModel::Chat,
        }))
    }

    /// The host's question about a saved input just before sending it. An input with no
    /// recipient, in a Chat that is no discussion's, no Agent's Home and continues no
    /// other with an Agent, is [`Addressing::Ordinary`] and reads no Agent.
    /// Approved source material is checked again: if it changed or went away, the
    /// input is held for the person to review.
    pub fn address_chat_input(&self, chat_id: &str, message_id: &str) -> Result<Addressing, Error> {
        self.read(|workspace| {
            if let Some(addressing) = workspace.handover_addressing(chat_id, message_id)? {
                return Ok(addressing);
            }
            if let Some(addressing) = workspace.chat_guest_addressing(chat_id, message_id)? {
                return Ok(addressing);
            }
            // A discussion's own question goes to the one who was asked, with what was
            // approved for it, whoever is responsible for the Chat by now.
            let discussion = workspace.chat_discussion(chat_id)?;
            if let Some(discussion) = &discussion
                && workspace.request_of_input(chat_id, message_id)?.is_some()
                && let Some(addressing) =
                    workspace.discussion_addressing(chat_id, message_id, discussion, None)?
            {
                return Ok(addressing);
            }
            // A message a handover found waiting, or with its delivery unknown, still
            // goes to the one it was written for.
            if let Some(to) =
                crate::chats::handover::saved_recipient(&workspace.connection, chat_id, message_id)?
            {
                if let Some(agent_id) = to.agent_id {
                    let to = chat::Recipient {
                        agent_id,
                        agent_name: to.agent_name.unwrap_or_default(),
                    };
                    return workspace.handed_addressing(chat_id, message_id, to);
                }
                let harness = workspace.chat(chat_id)?.harness;
                return Ok(if to.harness == harness {
                    Addressing::Ordinary
                } else {
                    held(&format!(
                        "this Chat runs on {harness}, and this message was written for {}",
                        to.harness
                    ))
                });
            }
            // After a handover, words that name nobody go to its Agent. One who was
            // asked in the discussion keeps the discussion's sections.
            if let Some(last) =
                crate::chats::handover::accepted_owner(&workspace.connection, chat_id)?
                && let Some(agent_id) = last.agent_id
            {
                if let Some(discussion) = &discussion
                    && let Some(addressing) = workspace.discussion_addressing(
                        chat_id,
                        message_id,
                        discussion,
                        Some(&agent_id),
                    )?
                {
                    return Ok(addressing);
                }
                let to = chat::Recipient {
                    agent_id,
                    agent_name: last.agent_name.unwrap_or_default(),
                };
                return workspace.handed_addressing(chat_id, message_id, to);
            }
            if let Some(discussion) = &discussion {
                return Ok(workspace
                    .discussion_addressing(chat_id, message_id, discussion, None)?
                    .unwrap_or(Addressing::Ordinary));
            }
            match workspace.chat_started_for(chat_id)? {
                Some(to) => workspace.guest_addressing(chat_id, message_id, to, None),
                None => workspace.address_home_input(chat_id, message_id),
            }
        })
    }

    /// The addressing of an input in a discussion's Chat: a request's own, or typed
    /// words, which go to whoever was asked last and publish nothing. With `only`,
    /// `None` unless the input is a request's or that Agent was asked here.
    fn discussion_addressing(
        &self,
        chat_id: &str,
        message_id: &str,
        discussion_id: &str,
        only: Option<&str>,
    ) -> Result<Option<Addressing>, Error> {
        let workspace = self;
        let outcome = serde_json::to_string(message_id)?;
        let found: Option<(Stored, bool)> = workspace
            .connection
            .prepare_cached(&format!(
                "SELECT {COLUMNS_R}, CASE WHEN ro.outcome = ?2 THEN 1 ELSE 0 END AS is_own
                     FROM agent_requests r
                     LEFT JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                     WHERE r.chat_id = ?1
                       AND (?3 IS NULL OR r.agent_id = ?3 OR ro.outcome = ?2)
                     ORDER BY CASE WHEN ro.outcome = ?2 THEN 1 ELSE 0 END DESC, r.rowid DESC
                     LIMIT 1"
            ))?
            .query_row(params![chat_id, outcome, only], |row| {
                Ok((stored_row(row)?, row.get(13)?))
            })
            .optional()?;
        // Words typed in the Chat go to whoever was asked last. They publish
        // nothing: only a send from the discussion carries that right.
        let Some((request, is_own)) = found else {
            return Ok(None);
        };
        if is_own && request.stopped {
            return Ok(Some(held("you stopped this request")));
        }
        if request.generation != crate::chats::journal::workspace_generation(&workspace.connection)?
        {
            return Ok(Some(held(
                "this Chat was restored from a backup; ask again from the Document",
            )));
        }
        let mut excluded: Vec<String> = serde_json::from_str(&request.excluded)?;
        // A fact is left out of the one message the person removed it from.
        if !is_own {
            excluded = follow_up_exclusions(excluded, workspace.left_out(chat_id, message_id)?);
        }
        excluded.extend(
            crate::chats::handover::not_passed_on(
                &workspace.connection,
                chat_id,
                Some(&request.agent_id),
            )?
            .into_iter()
            .filter(|id| id.starts_with(MEMORY_SECTION)),
        );
        let question = workspace.chat_input_text(message_id)?;
        let chat = workspace.chat(chat_id)?;
        let harness = chat.harness.clone();
        // The Agent may have been set to another app since it was asked here.
        let agent_model = match workspace.agent(&request.agent_id) {
            Ok(agent) => {
                let own = agent.runs_with.harness.as_str();
                if !workspace.agent_answers_in(&chat, &agent.id, own)? {
                    return Ok(Some(held(&chat::other_app(&harness, &agent.name, own))));
                }
                Some(agent.model_on(&harness))
            }
            Err(Error::AutomationAgentNotFound(_)) => None,
            Err(error) => return Err(error),
        };
        let change = if is_own {
            workspace.change_instruction(&request.id)?
        } else {
            None
        };
        let thread = if is_own {
            workspace.unseen_thread(
                &request.discussion_id,
                &request.agent_id,
                Some(chat_id),
                request.given_entry_id.as_deref(),
                Some(&request.question_entry_id),
            )?
        } else {
            None
        };
        let asked = Asked {
            question: &question,
            harness: Some(&harness),
            excluded: &excluded,
            change: change.as_deref(),
            thread: thread.as_deref(),
        };
        let sections = if !is_own {
            workspace.context_for_words(discussion_id, &request.agent_id, asked)
        } else {
            match workspace.agent_context(discussion_id, &request.agent_id, asked) {
                Err(error) => match unreadable_source(&error) {
                    Some(reason) => return Ok(Some(held(reason))),
                    None => Err(error),
                },
                sections => sections,
            }
        };
        let sections = match sections {
            Ok(sections) => sections,
            Err(Error::AutomationAgentNotFound(_)) => {
                return Ok(Some(held("the Agent is no longer available")));
            }
            Err(error) => return Err(error),
        };
        if is_own && approved(&sections)? != request.approved {
            return Ok(Some(held(
                "what you asked about changed since you sent this; review it and send again",
            )));
        }
        let project = workspace.readable_discussion_project(discussion_id)?;
        let retire_session = workspace.session_holds_withdrawn_memory(
            chat_id,
            &request.agent_id,
            project.as_deref(),
            &excluded,
        )?;
        let model = match agent_model {
            Some(model) => model,
            None => workspace.agent(&request.agent_id)?.model_on(&harness),
        };
        Ok(Some(Addressing::Addressed(AddressedInput {
            participant: Some(request.agent_id),
            sections,
            retire_session,
            model: SessionModel::Own(model),
        })))
    }

    /// Whether this input was sent by a request made from a discussion.
    pub fn is_agent_request_input(&self, chat_id: &str, message_id: &str) -> Result<bool, Error> {
        Ok(self.request_of_input(chat_id, message_id)?.is_some())
    }

    /// The request whose current input is `message_id`.
    fn request_of_input(&self, chat_id: &str, message_id: &str) -> Result<Option<Stored>, Error> {
        let outcome = serde_json::to_string(message_id)?;
        Ok(self
            .connection
            .prepare_cached(&format!(
                "SELECT {COLUMNS_R}
                 FROM agent_requests r
                 JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                 WHERE r.chat_id = ?1 AND ro.outcome = ?2
                 ORDER BY r.rowid
                 LIMIT 1"
            ))?
            .query_row(params![chat_id, outcome], stored_row)
            .optional()?)
    }

    /// The source material the person approved for the lead's input, which is all an
    /// adviser is shown of it, with that request's ID. `None` and empty for words that
    /// came from no request.
    pub(crate) fn approved_excerpts(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(Option<String>, Vec<ContextSection>), Error> {
        let Some(discussion_id) = self.chat_discussion(chat_id)? else {
            return Ok((None, Vec::new()));
        };
        let Some(request) = self.request_of_input(chat_id, message_id)? else {
            return Ok((None, Vec::new()));
        };
        let mut sections = self.asked_again(chat_id, &request)?;
        // Read again from the source: what changed since was never approved.
        if approved(&sections)? != request.approved {
            sections.clear();
        }
        // The change is the lead's to make.
        let change = format!("discussion:{discussion_id}:change");
        sections.retain(|section| section.id != change);
        Ok((Some(request.id), sections))
    }

    /// The source material of a request, read from the source again.
    fn asked_again(&self, chat_id: &str, request: &Stored) -> Result<Vec<ContextSection>, Error> {
        let excluded: Vec<String> = serde_json::from_str(&request.excluded)?;
        let thread = self.unseen_thread(
            &request.discussion_id,
            &request.agent_id,
            Some(chat_id),
            request.given_entry_id.as_deref(),
            Some(&request.question_entry_id),
        )?;
        let change = self.change_instruction(&request.id)?;
        let asked = Asked {
            question: &request.question,
            harness: None,
            excluded: &excluded,
            change: change.as_deref(),
            thread: thread.as_deref(),
        };
        let mut sections = self.agent_context(&request.discussion_id, &request.agent_id, asked)?;
        sections.retain(|section| section.kind == ContextSectionKind::TaskContext);
        Ok(sections)
    }

    /// Resumes whose question was never saved to the Chat: sending failed, or ticketd
    /// quit first. Only while the Turn each goes on from is still the Chat's last.
    pub(crate) fn unsent_resumes(&self, chat_id: &str) -> Result<Vec<(String, String)>, Error> {
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT r.resume_command, r.question
             FROM agent_requests r
             WHERE r.chat_id = ?1
               AND r.stopped = 0
               AND r.answer_entry_id IS NULL
               AND r.generation = ?2
               AND r.resume_command IS NOT NULL
               AND r.resumed_turn_id = (
                   SELECT id FROM chat_turns WHERE chat_id = r.chat_id
                   ORDER BY position DESC LIMIT 1
               )
               AND NOT EXISTS (
                   SELECT 1 FROM request_outcomes ro
                   WHERE ro.id = r.resume_command
                     AND json_valid(ro.outcome) AND json_type(ro.outcome) = 'text'
               )
             ORDER BY r.rowid",
        )?;
        Ok(statement
            .query_map(params![chat_id, generation], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<Result<_, _>>()?)
    }

    /// For a request the person resumes: the command ID to save its question under
    /// again, so the same responder's new answer can be published. `None` when the input
    /// came from no open request.
    pub(crate) fn rearm_agent_request(
        &mut self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Option<(String, String)>, Error> {
        let Some(request) = self
            .request_of_input(chat_id, message_id)?
            .filter(|request| !request.stopped && request.answer_entry_id.is_none())
        else {
            return Ok(None);
        };
        let command = uuid::Uuid::new_v4().to_string();
        self.connection.execute(
            "UPDATE agent_requests SET resume_command = ?2, resumed_turn_id =
               (SELECT id FROM chat_turns WHERE chat_id = agent_requests.chat_id
                ORDER BY position DESC LIMIT 1)
             WHERE id = ?1",
            params![request.id, command],
        )?;
        Ok(Some((command, request.question)))
    }

    /// Inputs of open requests of a Chat whose Turn was cut off, by a quit or a lost
    /// connection, with nothing said in the Chat since. Only a manual resume sends them
    /// again.
    pub(crate) fn interrupted_request_inputs(&self, chat_id: &str) -> Result<Vec<String>, Error> {
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        let candidates: Vec<String> = {
            let mut statement = self.connection.prepare_cached(
                "SELECT json_extract(ro.outcome, '$')
                 FROM agent_requests r
                 JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                 WHERE r.chat_id = ?1
                   AND r.stopped = 0
                   AND r.answer_entry_id IS NULL
                   AND r.generation = ?2
                   AND json_valid(ro.outcome)
                   AND json_type(ro.outcome) = 'text'
                 ORDER BY r.rowid",
            )?;
            statement
                .query_map(params![chat_id, generation], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let latest_turn: Option<String> = self
            .connection
            .prepare_cached(
                "SELECT id FROM chat_turns WHERE chat_id = ?1 ORDER BY position DESC LIMIT 1",
            )?
            .query_row([chat_id], |row| row.get(0))
            .optional()?;
        let Some(latest_turn) = latest_turn else {
            return Ok(Vec::new());
        };
        let pairs: Vec<(&str, &str)> = candidates
            .iter()
            .map(|message| (chat_id, message.as_str()))
            .collect();
        let statuses = settled_statuses(&self.connection, &pairs)?;
        let mut inputs = Vec::new();
        for (message, status) in candidates.into_iter().zip(statuses) {
            if let SettledStatus::Unanswered {
                turn_id,
                state: ChatTurnState::Interrupted | ChatTurnState::Unknown,
            } = status
                && turn_id == latest_turn
            {
                inputs.push(message);
            }
        }
        Ok(inputs)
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
            if request.stopped
                && let Some(message) = input_of(&workspace.connection, &request.id)?
            {
                workspace.withdraw_advice(&request.chat_id, Some(&message))?;
            }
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
            workspace.withdraw_advice(chat_id, None)
        })
    }

    /// Write each settled answer to its discussion once. It is decided and recorded in
    /// one write from committed Chat records, so it is safe to call after any change,
    /// restart or missed notification; it never runs a Harness. Returns the requests
    /// it answered.
    pub fn publish_agent_answers(&mut self) -> Result<Vec<AgentRequest>, Error> {
        // Comments sent together from a Design settle in the same pass.
        self.publish_design_answers()?;
        let generation = crate::chats::journal::workspace_generation(&self.connection)?;
        let open: Vec<(String, String, String, String)> = {
            let mut statement = self.connection.prepare_cached(
                "SELECT r.id, r.chat_id, r.agent_id, ro.outcome
                 FROM agent_requests r
                 JOIN request_outcomes ro ON ro.id = COALESCE(r.resume_command, r.id)
                 WHERE r.answer_entry_id IS NULL
                   AND r.stopped = 0
                   AND r.generation = ?1
                   AND json_valid(ro.outcome)
                   AND json_type(ro.outcome) = 'text'
                   AND EXISTS (
                       SELECT 1 FROM chat_submission_attempts a
                       WHERE a.message_id = json_extract(ro.outcome, '$')
                         AND a.delivery IN ('possible', 'acknowledged', 'uncertain')
                   )
                 ORDER BY r.rowid",
            )?;
            statement
                .query_map([&generation], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<Result<_, _>>()?
        };
        let candidates: Vec<(String, String, String, String)> = open
            .into_iter()
            .filter_map(|(id, chat_id, agent_id, outcome)| {
                let message = serde_json::from_str::<String>(&outcome).ok()?;
                Some((id, chat_id, agent_id, message))
            })
            .collect();
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let statuses = self.read(|workspace| {
            let pairs: Vec<(&str, &str)> = candidates
                .iter()
                .map(|(_, chat_id, _, message)| (chat_id.as_str(), message.as_str()))
                .collect();
            settled_statuses(&workspace.connection, &pairs)
        })?;
        let mut published = Vec::new();
        for ((id, chat_id, agent_id, _), status) in candidates.into_iter().zip(statuses) {
            // Most still wait. Only a settled one is worth the write lock.
            let turn_id = match status {
                SettledStatus::Answered { turn_id } => turn_id,
                SettledStatus::Missing => {
                    return Err(Error::Chat("saved input is missing".to_owned()));
                }
                _ => continue,
            };
            if !answered_by(&self.connection, &chat_id, &turn_id, &agent_id)? {
                continue;
            }
            match self.publish_answer(&id) {
                Ok(Some(request)) => published.push(request),
                Ok(None) => {}
                // A source in Trash or an archived Plan is read-only: the request stays open.
                Err(
                    Error::DocumentTrashed(_)
                    | Error::DocumentNotFound(_)
                    | Error::Trashed(_)
                    | Error::NotFound(_)
                    | Error::PlanArchived
                    | Error::PlanNotFound(_),
                ) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(published)
    }

    /// An open request whose own Agent answered it, with the Turn and its words.
    fn publishable(&self, request_id: &str) -> Result<Option<(Stored, String, String)>, Error> {
        let Some(request) = one(&self.connection, request_id)?
            .filter(|request| !request.stopped && request.answer_entry_id.is_none())
        else {
            return Ok(None);
        };
        // A restore leaves requests behind without the authority to publish.
        if request.generation != crate::chats::journal::workspace_generation(&self.connection)? {
            return Ok(None);
        }
        let Some(message) = input_of(&self.connection, &request.id)? else {
            return Ok(None);
        };
        if !self.input_was_handed_over(&message)? {
            return Ok(None);
        }
        let ChatSettledResult::Answered { turn_id, text, .. } =
            self.chat_settled_result(&request.chat_id, &message)?
        else {
            return Ok(None);
        };
        // Only the invited Agent's own session can answer for it.
        let answered_by_it = answered_by(
            &self.connection,
            &request.chat_id,
            &turn_id,
            &request.agent_id,
        )?;
        Ok(answered_by_it.then_some((request, turn_id, text)))
    }

    fn publish_answer(&mut self, request_id: &str) -> Result<Option<AgentRequest>, Error> {
        self.in_immediate_write(|workspace| {
            // Read again inside the write: a Stop that committed first wins.
            let Some((request, turn_id, text)) = workspace.publishable(request_id)? else {
                return Ok(None);
            };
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
            ..
        } => location.push_str(&format!(
            "\nPDF page {page}, region in parts of {REGION_SCALE} from the top left: x {x}, y {y}, width {width}, height {height}."
        )),
        FileLocator::HtmlPassage {
            page,
            selector,
            heading,
            ..
        } => location.push_str(&format!(
            "\nHTML report page {page:?}, element {selector:?}, under the heading {heading:?}."
        )),
        &FileLocator::Time { start_ms, end_ms } => {
            let time = |ms: u32| format!("{} ({ms} ms)", clock(ms));
            location.push_str(&match end_ms {
                Some(end) => format!(
                    "\nThe question is about the recording from {} to {}.",
                    time(start_ms),
                    time(end)
                ),
                None => format!("\nThe question is about the recording at {}.", time(start_ms)),
            });
        }
        FileLocator::Design {
            screen,
            state,
            flow,
            step,
            title,
            selector,
            words,
            x,
            y,
            width,
            height,
            ..
        } => {
            location.push_str(&format!("\nDesign screen {title:?} (ID {screen:?}"));
            if let Some(state) = state {
                location.push_str(&format!(", state {state:?}"));
            }
            if let Some(flow) = flow {
                location.push_str(&format!(", flow {flow:?}"));
                if let Some(step) = step {
                    location.push_str(&format!(" step {step}"));
                }
            }
            location.push(')');
            match selector {
                Some(selector) => location.push_str(&format!(
                    ", element {selector:?} reading {words:?}."
                )),
                None => location.push_str(&format!(
                    ", region in parts of {REGION_SCALE} from the top left: x {x}, y {y}, width {width}, height {height}."
                )),
            }
        }
        FileLocator::Slide { number, id, title } => location.push_str(&format!(
            "\nSlide {number} (slide ID {id}) titled {title:?}."
        )),
        FileLocator::Cells { sheet, range, .. } => {
            location.push_str(&format!("\nSheet {sheet:?}, cells {range}."))
        }
        FileLocator::Unread { words } => location.push_str(&format!(
            "\nA kind of place this ticketd cannot read: {words:?}."
        )),
    }
    location
}

/// A position in a recording as a player shows it, with milliseconds when there are any.
fn clock(ms: u32) -> String {
    let (seconds, ms) = (ms / 1000, ms % 1000);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut clock = if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };
    if ms > 0 {
        clock.push_str(&format!(".{ms:03}"));
    }
    clock
}

/// The words kept with a location: those picked, and the text around them when that
/// is kept apart.
fn file_words(pinned: &FileRevisionRef) -> (Option<String>, Option<String>) {
    let kept = |words: &str| (!words.is_empty()).then(|| words.to_owned());
    match &pinned.locator {
        FileLocator::Whole
        | FileLocator::ImageRegion { .. }
        | FileLocator::Time { .. }
        | FileLocator::Cells { .. } => (None, None),
        FileLocator::Design { words, .. } | FileLocator::Unread { words } => (kept(words), None),
        FileLocator::Slide { title, .. } => (kept(title), None),
        FileLocator::PdfRegion { excerpt, .. } => (kept(excerpt), None),
        FileLocator::HtmlPassage { quote, excerpt, .. } => (kept(quote), kept(excerpt)),
    }
}

/// What words typed in a discussion's Chat leave out: what its last request left out
/// of the source, and the saved facts this one message skips.
fn follow_up_exclusions(mut request: Vec<String>, message: Vec<String>) -> Vec<String> {
    request.retain(|id| !id.starts_with(MEMORY_SECTION));
    request.extend(message);
    request
}

/// Why a discussion's source cannot be quoted now, or `None` for any other failure.
fn unreadable_source(error: &Error) -> Option<&'static str> {
    match error {
        Error::DocumentTrashed(_) | Error::DocumentNotFound(_) => {
            Some("the Document is in Trash or gone")
        }
        Error::PlanArchived => Some("the Plan is archived"),
        Error::PlanNotFound(_) => Some("the Plan is gone"),
        Error::Trashed(_) | Error::NotFound(_) => Some("the Ticket is in Trash or gone"),
        Error::ActivityNotFound(_) => Some("the update it asked about is gone"),
        Error::SelectionNotFound | Error::SelectionAmbiguous => {
            Some("the passage it asked about can no longer be found")
        }
        Error::FileLocation(_) => Some("the File it asked about changed or cannot be read"),
        _ => None,
    }
}

fn held(reason: &str) -> Addressing {
    Addressing::Held {
        reason: reason.to_owned(),
    }
}
