//! What a Chat message carries for a Design. A request from a Design is an ordinary Chat
//! message; this record beside it says which Design, version and comments it carries
//! (ADR 0082). Nothing here says where the request stands: that follows from the message,
//! its submission attempts and its turn.
//!
//! The record is prepared under the request that saves the message, and the save of the
//! message fills in the message's ID in the same transaction. Chats are device-local,
//! and so is this.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

mod work;

pub use work::{DesignWork, DesignWorkJob};

use crate::chats::addressing::{ParticipantKey, SettledStatus, settled_statuses, turns_answering};
use crate::chats::journal::workspace_generation;
use crate::discussions::revisions;
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::harnesses::{HARNESS_DESCRIPTORS, find_descriptor};
use crate::participation::answered_by;
use crate::{
    AgentRequestState, ArtifactOriginChat, ArtifactType, ChatSettledResult, ChatTurnState,
    DiscussionEntry, DiscussionThread, Error, FileLocator, FileRevisionRef, Workspace,
    artifact_links, write_scope,
};

/// The entry of a turn that answered a comment with its last words is cut here.
const PUBLISHED_CHARS: usize = 19_000;
/// How many earlier entries of a comment go to the Agent; the newest are kept.
const EARLIER_ENTRIES: u32 = 20;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.design_messages",
        requires: &["artifacts.versions", "discussions.create"],
        apply: |tx| {
            Ok(tx.execute_batch(
                "CREATE TABLE design_messages (
                     request_id TEXT NOT NULL,
                     artifact_id TEXT NOT NULL,
                     chat_id TEXT NOT NULL,
                     -- Filled in by the save of the message.
                     message_id TEXT,
                     version_id TEXT,
                     purpose TEXT NOT NULL,
                     -- The saved Agent it was sent to; NULL for the Chat's own harness.
                     sent_to TEXT,
                     generation TEXT NOT NULL,
                     has_result INTEGER NOT NULL DEFAULT 0,
                     result_version_id TEXT,
                     waiting_attempt_id TEXT,
                     PRIMARY KEY (request_id, artifact_id)
                 );
                 CREATE INDEX design_messages_design ON design_messages(artifact_id, chat_id);
                 CREATE INDEX design_messages_chat ON design_messages(chat_id, message_id);
                 CREATE INDEX design_messages_message ON design_messages(message_id);
                 CREATE TABLE design_message_comments (
                     request_id TEXT NOT NULL,
                     chat_id TEXT NOT NULL,
                     position INTEGER NOT NULL,
                     discussion_id TEXT NOT NULL,
                     words TEXT NOT NULL,
                     reply_entry_id TEXT,
                     -- The reply is the turn's last words, not one to this comment.
                     general INTEGER NOT NULL DEFAULT 0,
                     PRIMARY KEY (request_id, discussion_id)
                 );
                 CREATE INDEX design_message_comments_discussion
                   ON design_message_comments(discussion_id);
                 CREATE INDEX design_message_comments_unanswered
                   ON design_message_comments(request_id) WHERE reply_entry_id IS NULL;",
            )?)
        },
        tables: &[
            Table::omitted(
                "design_messages",
                "device-local record of what each Chat message carries for a Design",
                Unchanged,
            ),
            Table::omitted(
                "design_message_comments",
                "device-local comments each Chat message carries for a Design",
                Unchanged,
            ),
        ],
    }],
};

/// Why a message carries a Design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignPurpose {
    /// A Send with comments.
    Change,
    /// Words typed on the canvas.
    Ask,
    /// An answer to a design question.
    Answer,
    /// New Design.
    New,
    /// An ordinary message with a link to the Design.
    Mention,
}

impl DesignPurpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::Change => "change",
            Self::Ask => "ask",
            Self::Answer => "answer",
            Self::New => "new",
            Self::Mention => "mention",
        }
    }
}

fn one_each() -> Error {
    Error::Artifact("each comment must be a different one of this Design".into())
}

/// Comments of one Design that the person sends together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignChanges {
    pub artifact_id: String,
    /// The version the person looked at.
    pub version_id: String,
    pub discussion_ids: Vec<String>,
    /// The saved Agent to ask; none for the Chat's own harness.
    pub agent_id: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One comment of a request, and the reply it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignRequestComment {
    pub discussion_id: String,
    pub reply_entry_id: Option<String>,
    /// The reply is the turn's general answer: this comment got none of its own.
    pub general: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a request led to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignRequestResult {
    /// None where nothing changed.
    pub version_id: Option<String>,
    pub number: Option<u32>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One Send from a Design as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignRequest {
    pub request_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub version_id: String,
    pub state: AgentRequestState,
    /// It waits in a paused queue.
    pub paused: bool,
    pub result: Option<DesignRequestResult>,
    /// The number of the unfinished version that waits for the person to decide.
    pub waiting_version: Option<u32>,
    pub comments: Vec<DesignRequestComment>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The Sends of one Design, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignRequests {
    pub requests: Vec<DesignRequest>,
    /// The Chat that made the current version, while it is on this computer.
    pub maker: Option<ArtifactOriginChat>,
}

/// A message that links to a Design, and the version it meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignMention {
    pub chat_id: String,
    pub message_id: String,
    pub version_id: String,
}

/// One record of a Send, as the rule for saving reads it.
pub(crate) struct Sent {
    pub(crate) request_id: String,
    pub(crate) chat_id: String,
    message_id: String,
    pub(crate) artifact_id: String,
    /// The version the person looked at.
    pub(crate) version_id: String,
    pub(crate) sent_to: Option<String>,
    generation: String,
    has_result: bool,
    result_version_id: Option<String>,
    waiting_attempt_id: Option<String>,
}

const SENT: &str = "SELECT request_id, chat_id, message_id, artifact_id, version_id, sent_to,
    generation, has_result, result_version_id, waiting_attempt_id FROM design_messages
    WHERE purpose = 'change' AND message_id IS NOT NULL";

fn read_sent(
    conn: &Connection,
    filter: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Sent>, Error> {
    sent_rows(conn, &format!("{SENT} AND {filter} ORDER BY rowid"), params)
}

/// `sql` selects the columns that [`SENT`] does.
fn sent_rows(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Sent>, Error> {
    let mut statement = conn.prepare_cached(sql)?;
    let rows = statement.query_map(params, |row| {
        Ok(Sent {
            request_id: row.get(0)?,
            chat_id: row.get(1)?,
            message_id: row.get(2)?,
            artifact_id: row.get(3)?,
            version_id: row.get(4)?,
            sent_to: row.get(5)?,
            generation: row.get(6)?,
            has_result: row.get(7)?,
            result_version_id: row.get(8)?,
            waiting_attempt_id: row.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether the latest request that carries this comment was sent since the Workspace
/// was last restored; `None` where no request on this computer carries it.
pub(crate) fn sent_here(conn: &Connection, discussion_id: &str) -> Result<Option<bool>, Error> {
    let generation: Option<String> = conn
        .prepare_cached(
            "SELECT m.generation FROM design_message_comments c
             JOIN design_messages m ON m.request_id = c.request_id
             WHERE c.discussion_id = ?1 AND m.message_id IS NOT NULL
             ORDER BY m.rowid DESC LIMIT 1",
        )?
        .query_row([discussion_id], |row| row.get(0))
        .optional()?;
    generation
        .map(|generation| Ok(generation == workspace_generation(conn)?))
        .transpose()
}

/// The Sends for `artifact_id` that this turn answers: by its first message or one that
/// joined it, and by those of the turns it goes on with.
pub(crate) fn sends_of_turn(
    conn: &Connection,
    chat_id: &str,
    turn_id: &str,
    artifact_id: &str,
) -> Result<Vec<Sent>, Error> {
    let turns = serde_json::to_string(&turns_answering(conn, chat_id, turn_id)?)?;
    read_sent(
        conn,
        "artifact_id = ?1 AND chat_id = ?2 AND EXISTS (
             SELECT 1 FROM chat_submission_attempts a
             WHERE a.message_id = design_messages.message_id
               AND a.turn_id IN (SELECT value FROM json_each(?3))
               AND a.delivery NOT IN ('not_delivered', 'rejected'))",
        &[&artifact_id, &chat_id, &turns],
    )
}

impl Sent {
    /// It came back from a backup, so it gives no right any more.
    pub(crate) fn withdrawn(&self, conn: &Connection) -> Result<bool, Error> {
        Ok(self.generation != workspace_generation(conn)?)
    }

    /// The result: the version, or none where nothing was added.
    pub(crate) fn result(&self) -> Option<Option<&str>> {
        self.has_result.then_some(self.result_version_id.as_deref())
    }

    pub(crate) fn awaits_person(&self, conn: &Connection) -> Result<bool, Error> {
        match &self.waiting_attempt_id {
            Some(attempt) if !self.has_result => Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM artifact_attempts WHERE id = ?1)",
                [attempt],
                |row| row.get(0),
            )?),
            _ => Ok(false),
        }
    }

    /// The comments, with the words as they were sent.
    pub(crate) fn comments(
        &self,
        conn: &Connection,
    ) -> Result<Vec<(DesignRequestComment, String)>, Error> {
        let mut statement = conn.prepare_cached(
            "SELECT discussion_id, reply_entry_id, general, words FROM design_message_comments
             WHERE request_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map([&self.request_id], |row| {
            Ok((
                DesignRequestComment {
                    discussion_id: row.get(0)?,
                    reply_entry_id: row.get(1)?,
                    general: row.get(2)?,
                },
                row.get(3)?,
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(crate) fn waits_on_attempt(&self, conn: &Connection, attempt: &str) -> Result<(), Error> {
        conn.execute(
            "UPDATE design_messages SET waiting_attempt_id = ?3
             WHERE request_id = ?1 AND artifact_id = ?2",
            params![self.request_id, self.artifact_id, attempt],
        )?;
        for (comment, _) in self.comments(conn)? {
            crate::discussions::touch_known(conn, &comment.discussion_id)?;
        }
        Ok(())
    }

    /// Record the one result at the record and at every comment still there.
    pub(crate) fn settle(
        &self,
        conn: &Connection,
        version_id: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(), Error> {
        conn.execute(
            "UPDATE design_messages SET has_result = 1, result_version_id = ?3
             WHERE request_id = ?1 AND artifact_id = ?2",
            params![self.request_id, self.artifact_id, version_id],
        )?;
        for (comment, _) in self.comments(conn)? {
            if crate::discussions::exists(conn, &comment.discussion_id)? {
                revisions::record(
                    conn,
                    &format!("{}:{}", self.request_id, comment.discussion_id),
                    &comment.discussion_id,
                    &self.artifact_id,
                    version_id,
                    agent,
                )?;
            }
        }
        Ok(())
    }
}

/// The person's choice about an unfinished version a Send waits on is its result.
pub(crate) fn decided_attempt(
    conn: &Connection,
    attempt_id: &str,
    version_id: Option<&str>,
) -> Result<(), Error> {
    for sent in read_sent(
        conn,
        "waiting_attempt_id = ?1 AND has_result = 0",
        &[&attempt_id],
    )? {
        sent.settle(conn, version_id, None)?;
    }
    Ok(())
}

pub(crate) fn waits_on(conn: &Connection, attempt_id: &str) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM design_messages
         WHERE waiting_attempt_id = ?1 AND has_result = 0)",
        [attempt_id],
        |row| row.get(0),
    )?)
}

/// Where each Send stands; none where its message is gone.
fn states(conn: &Connection, sent: &[Sent]) -> Result<Vec<Option<AgentRequestState>>, Error> {
    let generation = workspace_generation(conn)?;
    let pairs: Vec<(&str, &str)> = sent
        .iter()
        .map(|sent| (sent.chat_id.as_str(), sent.message_id.as_str()))
        .collect();
    Ok(settled_statuses(conn, &pairs)?
        .into_iter()
        .zip(sent)
        .map(|(status, sent)| {
            let state = match status {
                SettledStatus::Missing => return None,
                SettledStatus::SetAside => AgentRequestState::Stopped,
                SettledStatus::Answered { .. } => AgentRequestState::Answered,
                SettledStatus::Unanswered { state, .. } => match state {
                    ChatTurnState::Interrupted => AgentRequestState::Stopped,
                    _ => AgentRequestState::Unanswered,
                },
                // What came back from a backup goes nowhere.
                _ if sent.generation != generation => AgentRequestState::Unanswered,
                SettledStatus::Waiting { handed_over: false } => AgentRequestState::Waiting,
                SettledStatus::Waiting { handed_over: true } => AgentRequestState::Working,
                SettledStatus::Unconfirmed => AgentRequestState::Unconfirmed,
            };
            Some(state)
        })
        .collect())
}

/// The Send of `request_id` while it has not settled either way, so that its comments
/// cannot be changed.
pub(crate) fn on_its_way(
    conn: &Connection,
    request_id: &str,
) -> Result<Option<crate::DesignSending>, Error> {
    let sent = read_sent(conn, "request_id = ?1", &[&request_id])?;
    for (sent, state) in sent.iter().zip(states(conn, &sent)?) {
        let unconfirmed = match state {
            Some(AgentRequestState::Waiting | AgentRequestState::Working) => false,
            Some(AgentRequestState::Unconfirmed) => true,
            _ => continue,
        };
        return Ok(Some(crate::DesignSending {
            chat_id: sent.chat_id.clone(),
            unconfirmed,
        }));
    }
    Ok(None)
}

/// Whether a comment of this request is in a Send that nothing has settled yet.
fn refuse_if_on_its_way(
    conn: &Connection,
    request_id: &str,
    comments: &[String],
) -> Result<(), Error> {
    let others = read_sent(
        conn,
        "request_id <> ?1 AND has_result = 0 AND request_id IN (
             SELECT request_id FROM design_message_comments
             WHERE discussion_id IN (SELECT value FROM json_each(?2)))",
        &[&request_id, &serde_json::to_string(comments)?],
    )?;
    for (sent, state) in others.iter().zip(states(conn, &others)?) {
        let open = matches!(
            state,
            Some(
                AgentRequestState::Waiting
                    | AgentRequestState::Working
                    | AgentRequestState::Unconfirmed
            )
        );
        if open || (state.is_some() && sent.awaits_person(conn)?) {
            return Err(Error::Artifact(
                "a comment here is already on its way to an Agent; wait for that request to end \
                 before you send it again"
                    .into(),
            ));
        }
    }
    Ok(())
}

/// The Designs that the text of a message links to, with the version a link names.
fn linked<'a>(text: &'a str, prefix: &str) -> Vec<(&'a str, Option<&'a str>)> {
    text.match_indices(prefix)
        .map(|(at, _)| {
            let rest = &text[at + prefix.len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '~'))
                .unwrap_or(rest.len());
            artifact_links::split(&rest[..end])
        })
        .collect()
}

/// Called by the save of a Chat message, in its transaction.
pub(crate) struct SavedInput<'a> {
    pub(crate) chat_id: &'a str,
    /// The request that saved it; the message ID where the save had none.
    pub(crate) request_id: &'a str,
    pub(crate) message_id: &'a str,
    pub(crate) text: &'a str,
    /// The queued messages this one replaces.
    pub(crate) replaces: &'a [String],
    /// The person wrote it, not an Automation or ticketd.
    pub(crate) by_person: bool,
}

pub(crate) fn input_saved(conn: &Connection, input: &SavedInput<'_>) -> Result<(), Error> {
    // An edit of a queued Send is still that Send.
    for original in input.replaces {
        conn.execute(
            "DELETE FROM design_messages WHERE message_id = ?1 AND purpose = 'mention'",
            [original],
        )?;
        let carried: Vec<(String, String)> = conn
            .prepare_cached(
                "SELECT request_id, artifact_id FROM design_messages WHERE message_id = ?1",
            )?
            .query_map([original], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (old, artifact_id) in carried {
            crate::design_waiting::moved_request(conn, &old, input.request_id)?;
            conn.execute(
                "UPDATE OR IGNORE design_message_comments SET request_id = ?2,
                     position = position + (SELECT count(*) FROM design_message_comments
                                            WHERE request_id = ?2)
                 WHERE request_id = ?1",
                params![old, input.request_id],
            )?;
            conn.execute(
                "DELETE FROM design_message_comments WHERE request_id = ?1 AND ?1 <> ?2",
                params![old, input.request_id],
            )?;
            conn.execute(
                "UPDATE OR IGNORE design_messages SET request_id = ?3, message_id = ?4
                 WHERE request_id = ?1 AND artifact_id = ?2",
                params![old, artifact_id, input.request_id, input.message_id],
            )?;
            conn.execute(
                "DELETE FROM design_messages WHERE request_id = ?1 AND ?1 <> ?2",
                params![old, input.request_id],
            )?;
        }
    }
    let prepared = conn.execute(
        "UPDATE design_messages SET message_id = ?3
         WHERE request_id = ?1 AND chat_id = ?2 AND message_id IS NULL",
        params![input.request_id, input.chat_id, input.message_id],
    )?;
    if prepared > 0 {
        let comments: Vec<String> = conn
            .prepare_cached(
                "SELECT discussion_id FROM design_message_comments WHERE request_id = ?1",
            )?
            .query_map([input.request_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        refuse_if_on_its_way(conn, input.request_id, &comments)?;
    }
    if !input.by_person {
        return Ok(());
    }
    let prefix = artifact_links::uri_prefix(conn)?;
    for (artifact_id, version_id) in linked(input.text, &prefix) {
        conn.execute(
            "INSERT OR IGNORE INTO design_messages
                 (request_id, artifact_id, chat_id, message_id, version_id, purpose, generation)
             SELECT ?1, a.id, ?2, ?3, COALESCE(?5, a.current_version_id), ?6, ?7
             FROM artifacts a
             WHERE a.id = ?4 AND a.type = 'design' AND (?5 IS NULL OR EXISTS(
                 SELECT 1 FROM artifact_versions v WHERE v.id = ?5 AND v.artifact_id = a.id))",
            params![
                input.request_id,
                input.chat_id,
                input.message_id,
                artifact_id,
                version_id,
                DesignPurpose::Mention.as_str(),
                workspace_generation(conn)?,
            ],
        )?;
    }
    Ok(())
}

/// The Designs that a kept record counts as work on, for undoing a grouping.
pub(crate) fn kept_requests(conn: &Connection, artifact_id: &str) -> Result<Vec<String>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT request_id FROM design_messages
             WHERE artifact_id = ?1 AND message_id IS NOT NULL",
        )?
        .query_map([artifact_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn by(entry: &DiscussionEntry) -> &str {
    entry.editing_agent.as_deref().unwrap_or("The person")
}

/// Where on the Design a comment sits, in words.
fn place(pinned: &FileRevisionRef) -> Option<String> {
    Some(match &pinned.locator {
        FileLocator::Design {
            screen,
            state,
            title,
            words,
            x,
            y,
            width,
            height,
            ..
        } => {
            let mut place = format!("screen {title:?} (ID {screen:?})");
            if let Some(state) = state {
                place.push_str(&format!(", state {state:?}"));
            }
            if !words.is_empty() {
                place.push_str(&format!(", part {words:?}"));
            }
            format!("{place}, at {x},{y}, size {width} × {height}")
        }
        FileLocator::HtmlPassage { page, quote, .. } => {
            format!("page {page:?}, part {quote:?}")
        }
        _ => format!("{:?}", pinned.artifact.as_ref()?.member),
    })
}

impl Workspace {
    /// Keep the comments that the message saved under `request_id` will carry. Repeating
    /// the request keeps what the first one did.
    pub fn prepare_design_changes(
        &mut self,
        request_id: &str,
        chat_id: &str,
        changes: &DesignChanges,
    ) -> Result<(), Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let comments = self.design_changes_comments(changes)?;
        let recipient = match &changes.agent_id {
            Some(agent) => Some(agent.clone()),
            None => {
                let (agent, address) = self.design_recipient(request_id, chat_id)?;
                if let Some(agent) = agent.as_deref().filter(|_| address) {
                    self.prepare_chat_input(request_id, chat_id, Some(agent), &[])?;
                }
                agent
            }
        };
        write_scope::run(&self.connection, |tx| {
            let known: Vec<(String, String, Option<String>, String)> = tx
                .prepare_cached(
                    "SELECT artifact_id, version_id, sent_to, chat_id FROM design_messages
                     WHERE request_id = ?1 AND purpose = 'change'",
                )?
                .query_map([request_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<Result<_, _>>()?;
            if let Some((artifact_id, version_id, sent_to, chat)) = known.first() {
                let kept: Vec<String> = tx
                    .prepare_cached(
                        "SELECT discussion_id FROM design_message_comments
                         WHERE request_id = ?1 ORDER BY position",
                    )?
                    .query_map([request_id], |row| row.get(0))?
                    .collect::<Result<_, _>>()?;
                let same = *artifact_id == changes.artifact_id
                    && *version_id == changes.version_id
                    && (changes.agent_id.is_none() || *sent_to == changes.agent_id)
                    && chat == chat_id
                    && kept == changes.discussion_ids;
                return if same {
                    Ok(())
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            refuse_if_on_its_way(tx, request_id, &changes.discussion_ids)?;
            tx.execute(
                "INSERT INTO design_messages
                     (request_id, artifact_id, chat_id, version_id, purpose, sent_to, generation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    request_id,
                    changes.artifact_id,
                    chat_id,
                    changes.version_id,
                    DesignPurpose::Change.as_str(),
                    recipient,
                    workspace_generation(tx)?,
                ],
            )?;
            for (position, (discussion_id, words)) in comments.iter().enumerate() {
                tx.execute(
                    "INSERT INTO design_message_comments
                         (request_id, chat_id, position, discussion_id, words)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![request_id, chat_id, position, discussion_id, words],
                )?;
                crate::design_waiting::sent_with(tx, request_id, discussion_id)?;
            }
            Ok(())
        })
    }

    /// Who a Send into an existing Chat goes to, and whether its message has to be
    /// addressed to that Agent. A Chat of a discussion passes typed words to whoever
    /// was asked last. Any other Chat keeps to the Agent of its latest Send, then to
    /// the one it was started for.
    fn design_recipient(
        &self,
        request_id: &str,
        chat_id: &str,
    ) -> Result<(Option<String>, bool), Error> {
        if self.chat_discussion(chat_id)?.is_some() {
            let asked = self
                .connection
                .prepare_cached(
                    "SELECT agent_id FROM agent_requests WHERE chat_id = ?1
                     ORDER BY rowid DESC LIMIT 1",
                )?
                .query_row([chat_id], |row| row.get(0))
                .optional()?;
            return Ok((asked, false));
        }
        let sent: Option<String> = self
            .connection
            .prepare_cached(
                "SELECT sent_to FROM design_messages
                 WHERE chat_id = ?1 AND request_id != ?2 AND purpose = 'change'
                   AND message_id IS NOT NULL
                 ORDER BY rowid DESC LIMIT 1",
            )?
            .query_row([chat_id, request_id], |row| row.get(0))
            .optional()?
            .flatten();
        if let Some(agent) = sent.filter(|agent| self.agent(agent).is_ok()) {
            return Ok((Some(agent), true));
        }
        let started_for = self.chat_started_for(chat_id)?.map(|to| to.agent_id);
        Ok((started_for, false))
    }

    /// Each comment's discussion and words, checked against the Design.
    fn design_changes_comments(
        &self,
        changes: &DesignChanges,
    ) -> Result<Vec<(String, String)>, Error> {
        let artifact = self.artifact(&changes.artifact_id, Some(&changes.version_id))?;
        if artifact.artifact_type != ArtifactType::Design {
            return Err(Error::Artifact(
                "only a Design takes comments this way".into(),
            ));
        }
        if changes.discussion_ids.is_empty() {
            return Err(Error::Artifact("choose at least one comment".into()));
        }
        let mut comments: Vec<(String, String)> = Vec::new();
        for id in &changes.discussion_ids {
            if comments.iter().any(|(known, _)| known == id) {
                return Err(one_each());
            }
            let waiting =
                crate::design_waiting::to_send(&self.connection, &changes.artifact_id, id)?;
            // A new comment that waits has no Discussion yet.
            if let Some((words, false)) = &waiting {
                comments.push((id.clone(), words.clone()));
                continue;
            }
            let thread = self.discussion(id, 1, 0)?;
            let source = &thread.discussion.source;
            if *source != crate::DiscussionSource::artifact(&changes.artifact_id) {
                return Err(one_each());
            }
            if thread.discussion.resolved_at.is_some() {
                return Err(Error::Artifact(
                    "reopen a closed comment before you send it".into(),
                ));
            }
            let words = match waiting {
                Some((reply, _)) => reply,
                None => thread
                    .entries
                    .first()
                    .map(|entry| entry.body.clone())
                    .ok_or(Error::EmptyComment)?,
            };
            comments.push((id.clone(), words));
        }
        Ok(comments)
    }

    /// The words of the Chat message that carries these comments: what a person reads in
    /// the Chat. A repeated request keeps the words it was prepared with, which may have
    /// become shared entries since.
    pub fn design_changes_message(
        &self,
        request_id: &str,
        changes: &DesignChanges,
    ) -> Result<String, Error> {
        let mut comments: Vec<(String, String)> = self
            .connection
            .prepare_cached(
                "SELECT discussion_id, words FROM design_message_comments
                 WHERE request_id = ?1 ORDER BY position",
            )?
            .query_map([request_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        if comments.is_empty() {
            comments = self.design_changes_comments(changes)?;
        }
        let artifact = self.artifact(&changes.artifact_id, Some(&changes.version_id))?;
        let count = match comments.len() {
            1 => "this change".to_owned(),
            count => format!("these {count} changes"),
        };
        let mut text = format!(
            "Make {count} to {} v{}:",
            artifact.title, artifact.version.number
        );
        for (position, (_, words)) in comments.iter().enumerate() {
            text.push_str(&format!("\n{}. {words}", position + 1));
        }
        Ok(text)
    }

    /// The Sends of a Design and where each stands, in a fixed number of reads.
    pub fn design_requests(&self, artifact_id: &str) -> Result<DesignRequests, Error> {
        self.read(|workspace| {
            let conn = &workspace.connection;
            let artifact = workspace.artifact(artifact_id, None)?;
            let sent = read_sent(conn, "artifact_id = ?1", &[&artifact_id])?;
            let numbers = |table: &str| -> Result<HashMap<String, u32>, Error> {
                Ok(conn
                    .prepare_cached(&format!(
                        "SELECT id, number FROM {table} WHERE artifact_id = ?1"
                    ))?
                    .query_map([artifact_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<Result<_, _>>()?)
            };
            let versions = numbers("artifact_versions")?;
            let attempts = numbers("artifact_attempts")?;
            let paused: HashSet<String> = conn
                .prepare_cached(
                    "SELECT id FROM chats WHERE queue_paused AND id IN
                     (SELECT chat_id FROM design_messages WHERE artifact_id = ?1)",
                )?
                .query_map([artifact_id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            let mut comments: HashMap<String, Vec<DesignRequestComment>> = HashMap::new();
            let mut statement = conn.prepare_cached(
                "SELECT request_id, discussion_id, reply_entry_id, general
                 FROM design_message_comments WHERE request_id IN
                 (SELECT request_id FROM design_messages WHERE artifact_id = ?1)
                 ORDER BY position",
            )?;
            let mut rows = statement.query([artifact_id])?;
            while let Some(row) = rows.next()? {
                comments
                    .entry(row.get(0)?)
                    .or_default()
                    .push(DesignRequestComment {
                        discussion_id: row.get(1)?,
                        reply_entry_id: row.get(2)?,
                        general: row.get(3)?,
                    });
            }
            let mut requests = Vec::with_capacity(sent.len());
            for (sent, state) in sent.iter().zip(states(conn, &sent)?) {
                let Some(state) = state else { continue };
                requests.push(DesignRequest {
                    request_id: sent.request_id.clone(),
                    chat_id: sent.chat_id.clone(),
                    message_id: sent.message_id.clone(),
                    version_id: sent.version_id.clone(),
                    paused: state == AgentRequestState::Waiting && paused.contains(&sent.chat_id),
                    state,
                    result: sent.result().map(|version| DesignRequestResult {
                        version_id: version.map(str::to_owned),
                        number: version.and_then(|id| versions.get(id).copied()),
                    }),
                    waiting_version: sent
                        .waiting_attempt_id
                        .as_ref()
                        .filter(|_| !sent.has_result)
                        .and_then(|id| attempts.get(id).copied()),
                    comments: comments.remove(&sent.request_id).unwrap_or_default(),
                });
            }
            Ok(DesignRequests {
                requests,
                maker: workspace.artifact_origin_chat(&artifact.current_version_id)?,
            })
        })
    }

    /// The messages that link to a Design and are still there, oldest first.
    pub fn design_mentions(&self, artifact_id: &str) -> Result<Vec<DesignMention>, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT d.chat_id, d.message_id, d.version_id FROM design_messages d
                 JOIN chat_messages m ON m.id = d.message_id
                 WHERE d.artifact_id = ?1 AND d.purpose = ?2 ORDER BY d.rowid",
            )?
            .query_map(
                params![artifact_id, DesignPurpose::Mention.as_str()],
                |row| {
                    Ok(DesignMention {
                        chat_id: row.get(0)?,
                        message_id: row.get(1)?,
                        version_id: row.get(2)?,
                    })
                },
            )?
            .collect::<Result<_, _>>()?)
    }

    /// Where a comment of a request sits, and its Discussion once it has one. A new
    /// comment that waits has only its place.
    fn carried_comment(
        &self,
        request_id: &str,
        discussion_id: &str,
    ) -> Result<(Option<FileRevisionRef>, Option<DiscussionThread>), Error> {
        let waiting =
            crate::design_waiting::carried_place(&self.connection, request_id, discussion_id)?;
        let thread = if crate::discussions::exists(&self.connection, discussion_id)? {
            Some(self.discussion(discussion_id, EARLIER_ENTRIES, 0)?)
        } else {
            None
        };
        let pinned = waiting.or_else(|| {
            let file = thread.as_ref()?.discussion.file.as_ref()?;
            Some(file.pinned.clone())
        });
        Ok((pinned, thread))
    }

    /// What the harness is told with a message that was sent from a Design.
    pub fn design_message_context(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Option<String>, Error> {
        let sent = read_sent(
            &self.connection,
            "chat_id = ?1 AND message_id = ?2",
            &[&chat_id, &message_id],
        )?;
        let mut told = Vec::new();
        for sent in sent {
            let id = &sent.artifact_id;
            let version = self.artifact(id, Some(&sent.version_id))?;
            let mut text = format!(
                "The person sent this from the Design {:?} (Artifact {id}), looking at version \
                 {} ({}).\nThey ask for these changes:",
                version.title, version.version.number, sent.version_id
            );
            for (comment, words) in sent.comments(&self.connection)? {
                let discussion = &comment.discussion_id;
                let (pinned, thread) = self.carried_comment(&sent.request_id, discussion)?;
                let Some(pinned) = pinned else { continue };
                text.push_str(&format!("\n\nComment {discussion}"));
                if let Some(place) = place(&pinned) {
                    text.push_str(&format!(" on {place}"));
                }
                text.push_str(&format!(":\n{words}"));
                let entries = thread.map(|thread| thread.entries).unwrap_or_default();
                // The words themselves are an entry once the message arrived.
                for entry in entries.iter().filter(|entry| entry.body != words) {
                    text.push_str(&format!("\nEarlier, {}: {}", by(entry), entry.body));
                }
            }
            text.push_str(&format!(
                "\n\nAnswer like this: run `ticketd design open {id}` and make the changes in the \
                 folder it names, run `ticketd design save {id}` once, then run `ticketd design \
                 reply {id} --comment COMMENT_ID --text \"…\"` once for each comment."
            ));
            told.push(text);
        }
        Ok((!told.is_empty()).then(|| told.join("\n\n")))
    }

    /// Give every comment that got no reply of its own the last words of the turn that
    /// answered its Send. Safe to call after any change or restart.
    pub fn publish_design_answers(&mut self) -> Result<(), Error> {
        // A comment whose message arrived is shared in that write. This repairs one
        // that a crash left waiting.
        // Read first: this runs on every change, and mostly there is nothing to write.
        if !crate::design_waiting::confirmed(&self.connection, None)?.is_empty() {
            self.in_immediate_write(|workspace| {
                crate::design_waiting::publish_confirmed(&workspace.connection, None)
            })?;
        }
        let sent = read_sent(
            &self.connection,
            "request_id IN (SELECT request_id FROM design_message_comments
                            WHERE reply_entry_id IS NULL)",
            &[],
        )?;
        let generation = workspace_generation(&self.connection)?;
        let sent: Vec<Sent> = sent
            .into_iter()
            .filter(|sent| sent.generation == generation)
            .collect();
        if sent.is_empty() {
            return Ok(());
        }
        let states = self.read(|workspace| states(&workspace.connection, &sent))?;
        for (sent, state) in sent.iter().zip(states) {
            if state != Some(AgentRequestState::Answered) {
                continue;
            }
            self.in_immediate_write(|workspace| workspace.publish_design_answer(sent))?;
        }
        Ok(())
    }

    fn publish_design_answer(&mut self, sent: &Sent) -> Result<(), Error> {
        let ChatSettledResult::Answered { turn_id, text, .. } =
            self.chat_settled_result(&sent.chat_id, &sent.message_id)?
        else {
            return Ok(());
        };
        let name = match &sent.sent_to {
            Some(agent) => {
                if !answered_by(&self.connection, &sent.chat_id, &turn_id, agent)? {
                    return Ok(());
                }
                self.agent(ParticipantKey::parse(agent).agent_id)?.name
            }
            None => {
                let harness = self.chat(&sent.chat_id)?.harness;
                find_descriptor(HARNESS_DESCRIPTORS, &harness)
                    .map_or(harness.clone(), |found| found.name.to_owned())
            }
        };
        let mut body: String = text.chars().take(PUBLISHED_CHARS).collect();
        if text.chars().count() > PUBLISHED_CHARS {
            body.push_str("\n\n(Cut here. Open the Chat for the full answer.)");
        }
        for (comment, _) in sent.comments(&self.connection)? {
            let id = &comment.discussion_id;
            if comment.reply_entry_id.is_none() && crate::discussions::exists(&self.connection, id)?
            {
                self.design_comment_reply(sent, id, &body, &name, true)?;
            }
        }
        Ok(())
    }

    /// Write an Agent's entry into a comment of a Send and note it in the record.
    pub(crate) fn design_comment_reply(
        &mut self,
        sent: &Sent,
        discussion_id: &str,
        body: &str,
        agent: &str,
        general: bool,
    ) -> Result<String, Error> {
        let entry = self.reply_to_discussion(discussion_id, None, body, Some(agent))?;
        self.connection.execute(
            "UPDATE design_message_comments SET reply_entry_id = ?3, general = ?4
             WHERE request_id = ?1 AND discussion_id = ?2",
            params![sent.request_id, discussion_id, entry.id, general],
        )?;
        Ok(entry.id)
    }
}
