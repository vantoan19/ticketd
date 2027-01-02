//! What a Chat message carries for a Design. A request from a Design is an ordinary Chat
//! message; this record beside it says which Design, version and comments it carries
//! (ADR 0082). Nothing here says where the request stands: that follows from the message,
//! its submission attempts and its turn.
//!
//! The record is prepared under the request that saves the message, and the save of the
//! message fills in the message's ID in the same transaction. Chats are device-local,
//! and so is this.

use std::collections::{HashMap, HashSet};

use crate::DesignQuestion;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

mod conversation;
mod work;

pub(crate) use conversation::STORAGE as CONVERSATION_STORAGE;
pub use conversation::{
    DesignTalkAnswer, DesignTalkBody, DesignTalkChange, DesignTalkChapter, DesignTalkComment,
    DesignTalkEntry, DesignTalkFilter, DesignTalkMessage, DesignTalkPage, DesignTalkPin,
    DesignTalkQuery, DesignTalkReply, DesignTalkScreen,
};
pub use work::{DesignWork, DesignWorkJob};

use crate::chats::addressing::{ParticipantKey, SettledStatus, settled_statuses, turns_answering};
use crate::chats::journal::workspace_generation;
use crate::design_waiting::DesignSpot;
use crate::discussions::revisions;
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::harnesses::{HARNESS_DESCRIPTORS, find_descriptor};
use crate::participation::answered_by;
use crate::{
    AgentRequestState, ArtifactAttemptState, ArtifactDesignStatus, ArtifactOriginChat,
    ArtifactType, ChatAttachmentContent, ChatSettledResult, ChatTurnState, DesignScreen,
    DiscussionEntry, DiscussionThread, Error, FileLocator, FileRevisionRef, Workspace,
    artifact_links, write_scope,
};

/// The entry of a turn that answered a comment with its last words is cut here.
const PUBLISHED_CHARS: usize = 19_000;
/// How many earlier entries of a comment go to the Agent; the newest are kept.
const EARLIER_ENTRIES: u32 = 20;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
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
        },
        Migration {
            id: "artifacts.design_ask",
            requires: &["artifacts.design_messages"],
            // What the person looked at when they asked, as JSON; none for a Send of comments.
            apply: |tx| {
                Ok(tx.execute_batch("ALTER TABLE design_messages ADD COLUMN looking TEXT;")?)
            },
            tables: &[],
        },
        Migration {
            id: "artifacts.design_again",
            requires: &["artifacts.design_messages"],
            // The request that this one sends again.
            apply: |tx| {
                Ok(tx.execute_batch("ALTER TABLE design_messages ADD COLUMN replaces TEXT;")?)
            },
            tables: &[],
        },
    ],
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

/// What the person had in front of them when they typed on the canvas.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignLooking {
    /// What is selected; none for the whole Design.
    #[serde(default)]
    pub spot: Option<DesignSpot>,
    /// The name of the page on screen, where the Design has pages.
    #[serde(default)]
    pub page: Option<String>,
    /// The names of the screens in sight.
    #[serde(default)]
    pub screens: Vec<String>,
    /// All screens are in sight.
    #[serde(default)]
    pub all: bool,
}

/// A record's `looking`: what was selected and what was in sight.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Looked {
    pinned: FileRevisionRef,
    #[serde(flatten)]
    looking: DesignLooking,
}

impl Looked {
    /// The words of the context line: what was in sight, and what was selected.
    fn line(&self) -> String {
        let looking = &self.looking;
        let mut line = looking
            .page
            .as_ref()
            .map_or_else(String::new, |page| format!("{page} · "));
        if looking.all || looking.screens.is_empty() {
            line.push_str("Whole Design");
        } else {
            line.push_str(&looking.screens.join(", "));
        }
        if let FileLocator::Design { title, words, .. } = &self.pinned.locator {
            let part = if words.is_empty() { title } else { words };
            line.push_str(&format!(" · {part} selected"));
        }
        line
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a sent message says it carried from a Design: its context line in the Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignSentLine {
    pub message_id: String,
    pub artifact_id: String,
    pub version_id: String,
    pub title: String,
    pub number: u32,
    pub line: String,
}

/// Comments of one Design that the person sends together, or words they typed on the
/// canvas with nothing waiting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignChanges {
    pub artifact_id: String,
    /// The version the person looked at.
    pub version_id: String,
    pub discussion_ids: Vec<String>,
    /// The saved Agent to ask; none for the Chat's own harness.
    pub agent_id: Option<String>,
    /// Typed in the field. With no comments it is an Ask.
    #[serde(default)]
    pub words: Option<String>,
    #[serde(default)]
    pub looking: Option<DesignLooking>,
    /// The Discussion of the design question that `words` answer.
    #[serde(default)]
    pub answers: Option<String>,
    /// Send this request again as it was stored: its words, files, answer, what was in
    /// sight and its comments. Only `agent_id` and `version_id` say anything new.
    #[serde(default)]
    pub again: Option<String>,
}

impl DesignChanges {
    fn typed(&self) -> Option<&str> {
        self.words
            .as_deref()
            .map(str::trim)
            .filter(|words| !words.is_empty())
    }

    fn is_ask(&self) -> bool {
        self.answers.is_none() && self.discussion_ids.is_empty() && self.typed().is_some()
    }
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
    /// Something of it can be sent again.
    pub again: bool,
    /// Typed on the canvas, without comments.
    pub ask: bool,
    /// The saved Agent's or the harness's name.
    pub answered_by: String,
    /// The harness that answers, for its mark.
    pub harness: String,
    pub agent_id: Option<String>,
    /// What was said to typed words that led to no version.
    pub answer: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A comment of a request that ended without a result: it goes with the next Send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignHeldComment {
    pub discussion_id: String,
    pub words: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The Sends of one Design, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignRequests {
    pub requests: Vec<DesignRequest>,
    /// An Agent has a request under way or is writing a version: a Send leaves the
    /// person's edits by hand in their draft.
    pub at_work: bool,
    /// The Chat that made the current version, while it is on this computer.
    pub maker: Option<ArtifactOriginChat>,
    /// Oldest first.
    pub held: Vec<DesignHeldComment>,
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
    /// Words typed on the canvas, an answer to a design question, and New Design: the
    /// result is an ordinary version, nothing is linked.
    pub(crate) ask: bool,
    pub(crate) answer: bool,
    /// New Design: its Design is made by its first save.
    pub(crate) new: bool,
    has_result: bool,
    result_version_id: Option<String>,
    waiting_attempt_id: Option<String>,
}

/// The columns [`sent_rows`] reads, in its order.
macro_rules! sent_columns {
    () => {
        "SELECT request_id, chat_id, message_id, artifact_id,
    COALESCE(version_id, ''), sent_to, generation, has_result, result_version_id,
    waiting_attempt_id, purpose IN ('ask', 'answer', 'new'), purpose = 'answer',
    purpose = 'new'
    FROM design_messages
"
    };
}
use sent_columns;

const SENT: &str = concat!(
    sent_columns!(),
    "    WHERE purpose IN ('change', 'ask', 'answer', 'new') AND message_id IS NOT NULL"
);

fn read_sent(
    conn: &Connection,
    filter: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Sent>, Error> {
    sent_rows(conn, &format!("{SENT} AND {filter} ORDER BY rowid"), params)
}

/// `sql` starts with [`sent_columns`].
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
            ask: row.get(10)?,
            answer: row.get(11)?,
            new: row.get(12)?,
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
    /// The version a turn answering this message works on. That is the one the person
    /// looked at, or the newest one where every version since is this Chat's own answer
    /// to their requests (ADR 0064): a request queued behind another goes on from what
    /// the other saved. Anything saved by somebody else, or by the person's own hands,
    /// leaves the choice to the person. An Ask also goes on from what its turn has saved
    /// itself.
    pub(crate) fn base(&self, conn: &Connection, turn_id: Option<&str>) -> Result<String, Error> {
        let Some(turn) = turn_id else {
            return Ok(self.version_id.clone());
        };
        let turns = turns_answering(conn, &self.chat_id, turn)?;
        let saved = if self.ask {
            saved_in_turns(conn, &self.artifact_id, &self.chat_id, &turns)?
        } else {
            None
        };
        Ok(match saved {
            Some(saved) => saved,
            None => self.followed(conn, &turns)?,
        })
    }

    /// The last of the Chat's own answers that follow the version looked at, as they
    /// stood when the turn began (now, before there is one); the version looked at where
    /// another one is among them.
    /// What others save while the turn runs does not move it: the save meets that.
    fn followed(&self, conn: &Connection, turns: &[String]) -> Result<String, Error> {
        let began: Option<String> = conn
            .prepare_cached(
                "SELECT min(started_at) FROM chat_turns
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )?
            .query_row([serde_json::to_string(turns)?], |row| row.get(0))?;
        let later: Vec<(String, Option<String>, bool)> = conn
            .prepare_cached(
                "SELECT v.id, c.turn_id,
                        ?3 IS NULL OR json_extract(v.origin, '$.created_at') <= ?3
                 FROM artifact_versions v
                 LEFT JOIN chat_artifact_versions c ON c.version_id = v.id AND c.chat_id = ?4
                 WHERE v.artifact_id = ?1 AND v.number >
                     (SELECT number FROM artifact_versions WHERE id = ?2)
                 ORDER BY v.number",
            )?
            .query_map(
                params![self.artifact_id, self.version_id, began, self.chat_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?
            .collect::<Result<_, _>>()?;
        let mut newest = self.version_id.clone();
        for (version, turn, was_there) in later {
            let own = match turn {
                Some(turn) => answers_a_request(conn, &self.chat_id, &turn, &self.artifact_id)?,
                None => false,
            };
            if own {
                newest = version;
            } else if was_there {
                return Ok(self.version_id.clone());
            }
        }
        Ok(newest)
    }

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
        // What an Ask leads to is an ordinary version of the Chat.
        if self.ask {
            return Ok(());
        }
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

/// Whether this turn of the Chat answers a request of the person about the Design.
fn answers_a_request(
    conn: &Connection,
    chat_id: &str,
    turn_id: &str,
    artifact_id: &str,
) -> Result<bool, Error> {
    Ok(
        !sends_of_turn(conn, chat_id, turn_id, artifact_id)?.is_empty()
            || !revisions::requests_of_turn(conn, chat_id, turn_id, artifact_id)?.is_empty(),
    )
}

/// The newest version of the Design that one of these turns of the Chat saved.
fn saved_in_turns(
    conn: &Connection,
    artifact_id: &str,
    chat_id: &str,
    turns: &[String],
) -> Result<Option<String>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT c.version_id FROM chat_artifact_versions c
             JOIN artifact_versions v ON v.id = c.version_id AND v.artifact_id = ?1
             WHERE c.chat_id = ?2 AND c.turn_id IN (SELECT value FROM json_each(?3))
             ORDER BY v.number DESC LIMIT 1",
        )?
        .query_row(
            params![artifact_id, chat_id, serde_json::to_string(turns)?],
            |row| row.get(0),
        )
        .optional()?)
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

fn chat_statuses(conn: &Connection, sent: &[Sent]) -> Result<Vec<SettledStatus>, Error> {
    let pairs: Vec<(&str, &str)> = sent
        .iter()
        .map(|sent| (sent.chat_id.as_str(), sent.message_id.as_str()))
        .collect();
    settled_statuses(conn, &pairs)
}

/// A completed plain Ask can lead to a question instead of final words. Match its own
/// turn and recipient. An older open question says nothing about this request.
fn asked_back(
    conn: &Connection,
    sent: &[Sent],
    statuses: &[SettledStatus],
) -> Result<HashSet<usize>, Error> {
    #[derive(Serialize)]
    struct Candidate<'a> {
        index: usize,
        turn: &'a str,
        chat: &'a str,
        artifact: &'a str,
        recipient: Option<&'a str>,
        generation: &'a str,
    }

    let candidates: Vec<_> = sent
        .iter()
        .zip(statuses)
        .enumerate()
        .filter_map(|(at, (sent, status))| {
            let SettledStatus::Unanswered {
                state: ChatTurnState::Completed,
                turn_id,
            } = status
            else {
                return None;
            };
            (sent.ask && !sent.answer && !sent.new).then(|| Candidate {
                index: at,
                turn: turn_id,
                chat: &sent.chat_id,
                artifact: &sent.artifact_id,
                recipient: sent
                    .sent_to
                    .as_deref()
                    .map(|to| ParticipantKey::parse(to).agent_id),
                generation: &sent.generation,
            })
        })
        .collect();
    if candidates.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(conn
        .prepare_cached(
            "SELECT json_extract(c.value, '$.index') FROM json_each(?1) c
             WHERE EXISTS (SELECT 1 FROM design_questions q
                           WHERE q.turn_id = json_extract(c.value, '$.turn')
                             AND q.chat_id = json_extract(c.value, '$.chat')
                             AND q.artifact_id = json_extract(c.value, '$.artifact')
                             AND q.sent_to IS json_extract(c.value, '$.recipient')
                             AND q.generation = json_extract(c.value, '$.generation'))",
        )?
        .query_map([serde_json::to_string(&candidates)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Where each Send stands; none where its message is gone.
fn states(conn: &Connection, sent: &[Sent]) -> Result<Vec<Option<AgentRequestState>>, Error> {
    let generation = workspace_generation(conn)?;
    let statuses = chat_statuses(conn, sent)?;
    let questions = asked_back(conn, sent, &statuses)?;
    Ok(statuses
        .into_iter()
        .zip(sent)
        .enumerate()
        .map(|(at, (status, sent))| {
            let state = match status {
                SettledStatus::Missing => return None,
                SettledStatus::SetAside => AgentRequestState::Stopped,
                SettledStatus::Answered { .. } => AgentRequestState::Answered,
                SettledStatus::Unanswered { .. } if questions.contains(&at) => {
                    AgentRequestState::Answered
                }
                SettledStatus::Unanswered { state, .. } => match state {
                    ChatTurnState::Interrupted => AgentRequestState::Stopped,
                    ChatTurnState::Active
                    | ChatTurnState::Completed
                    | ChatTurnState::Failed
                    | ChatTurnState::Unknown => AgentRequestState::Unanswered,
                },
                // What came back from a backup goes nowhere.
                SettledStatus::Waiting { .. } | SettledStatus::Unconfirmed
                    if sent.generation != generation =>
                {
                    AgentRequestState::Unanswered
                }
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
            Some(
                AgentRequestState::Answered
                | AgentRequestState::Unanswered
                | AgentRequestState::Stopped,
            )
            | None => continue,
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
    replaced: Option<&str>,
) -> Result<(), Error> {
    let others = read_sent(
        conn,
        "request_id <> ?1 AND request_id IS NOT ?3 AND has_result = 0 AND request_id IN (
             SELECT request_id FROM design_message_comments
             WHERE discussion_id IN (SELECT value FROM json_each(?2)))",
        &[&request_id, &serde_json::to_string(comments)?, &replaced],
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

/// What the Agent is told with the words that start a New Design.
const NEW_CONTEXT: &str = "The person started New Design: they want a Design that does not exist \
yet. Read `ticketd skills get design` first, and the Project's instructions and style files, then \
make it look like the Project. If something would change what you make, ask at most three \
questions, once, with your question cards (in words if you have none), and go on if they are \
skipped. Then run `ticketd design open --new \"Short name\"` and write the list of screens. Run \
`ticketd design look ID` as soon as each screen is written: the person sees it from then on. Make \
the first version with `ticketd design save ID`.";

/// The records of New Design that have no Artifact yet.
const PENDING_NEW: &str =
    "purpose = 'new' AND chat_id = ?1 AND artifact_id NOT IN (SELECT id FROM artifacts)";

/// New Design was started in this Chat. The next words of the person carry it; a Chat
/// has one at a time.
pub(crate) fn start_new(conn: &Connection, chat_id: &str) -> Result<(), Error> {
    let there: bool = conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM design_messages WHERE {PENDING_NEW})"),
        [chat_id],
        |row| row.get(0),
    )?;
    if !there {
        conn.execute(
            "INSERT INTO design_messages
                 (request_id, artifact_id, chat_id, purpose, generation)
             VALUES (?1, '', ?2, 'new', ?3)",
            params![
                uuid::Uuid::new_v4().to_string(),
                chat_id,
                workspace_generation(conn)?
            ],
        )?;
    }
    Ok(())
}

/// The New Design of a Chat that has been said and has no Artifact yet.
pub(crate) fn pending_new(
    conn: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<Option<Sent>, Error> {
    let Some(sent) = read_sent(conn, PENDING_NEW, &[&chat_id])?.pop() else {
        return Ok(None);
    };
    // A fresh session may take up an existing New Design only when it received the
    // message that asked for it, not merely because it runs in the same Chat.
    let handover = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM chat_handovers h JOIN chat_messages m ON m.id = h.message_id
            JOIN chat_turns t ON t.id = ?2 AND t.chat_id = h.chat_id
            WHERE h.chat_id = ?1 AND h.phase = 'accepted' AND m.position <= t.position)",
        params![chat_id, turn_id],
        |row| row.get::<_, bool>(0),
    )?;
    if !handover {
        return Ok(Some(sent));
    }
    let turns = serde_json::to_string(&turns_answering(conn, chat_id, turn_id)?)?;
    let received = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM chat_submission_attempts
            WHERE message_id = ?1 AND turn_id IN (SELECT value FROM json_each(?2))
              AND delivery NOT IN ('not_delivered', 'rejected'))",
        params![sent.message_id, turns],
        |row| row.get::<_, bool>(0),
    )?;
    Ok(received.then_some(sent))
}

/// Whether the words that ask for the latest New Design of a Chat were sent.
pub(crate) fn new_was_said(conn: &Connection, chat_id: &str) -> Result<bool, Error> {
    let said = conn
        .query_row(
            "SELECT message_id IS NOT NULL FROM design_messages
             WHERE purpose = 'new' AND chat_id = ?1 ORDER BY rowid DESC LIMIT 1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(said.unwrap_or(false))
}

/// The unfinished version, or else the Artifact, of the latest New Design of a Chat;
/// empty before there is either.
pub(crate) fn latest_new(conn: &Connection, chat_id: &str) -> Result<Option<String>, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT artifact_id FROM design_messages WHERE purpose = 'new' AND chat_id = ?1
             ORDER BY rowid DESC LIMIT 1",
        )?
        .query_row([chat_id], |row| row.get(0))
        .optional()?)
}

/// Whether the Chat's first message is the one that asked for its New Design.
pub(crate) fn began_with_new(conn: &Connection, chat_id: &str) -> Result<bool, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM design_messages
             WHERE purpose = 'new' AND chat_id = ?1 AND message_id =
                (SELECT id FROM chat_messages WHERE chat_id = ?1 ORDER BY position LIMIT 1))",
        )?
        .query_row([chat_id], |row| row.get(0))?)
}

/// Point the New Design of a Chat at the unfinished version it is drawn in.
pub(crate) fn draw_new(conn: &Connection, chat_id: &str, attempt_id: &str) -> Result<(), Error> {
    conn.execute(
        &format!("UPDATE design_messages SET artifact_id = ?2 WHERE {PENDING_NEW}"),
        params![chat_id, attempt_id],
    )?;
    Ok(())
}

/// The first save made the Design: the record is about it from now on.
pub(crate) fn made_new(
    conn: &Connection,
    attempt_id: &str,
    artifact_id: &str,
    version_id: &str,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE design_messages SET artifact_id = ?2, version_id = ?3
         WHERE artifact_id = ?1 AND purpose = 'new'",
        params![attempt_id, artifact_id, version_id],
    )?;
    Ok(())
}

pub(crate) fn forget_new(conn: &Connection, chat_id: &str) -> Result<(), Error> {
    conn.execute(
        &format!("DELETE FROM design_messages WHERE {PENDING_NEW}"),
        [chat_id],
    )?;
    Ok(())
}

/// Whether an unfinished version is what a New Design is drawn in.
pub(crate) fn is_new_attempt(conn: &Connection, attempt_id: &str) -> Result<bool, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM design_messages
             WHERE artifact_id = ?1 AND purpose = 'new')",
        )?
        .query_row([attempt_id], |row| row.get(0))?)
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
    for original in input.replaces {
        refuse_edit(conn, original)?;
        conn.execute(
            "DELETE FROM design_messages WHERE message_id = ?1 AND purpose = 'mention'",
            [original],
        )?;
    }
    // New Design was started here: the next words of the person carry it.
    if input.by_person {
        conn.execute(
            "UPDATE design_messages SET message_id = ?2
             WHERE chat_id = ?1 AND purpose = 'new' AND message_id IS NULL",
            params![input.chat_id, input.message_id],
        )?;
    }
    let prepared = conn.execute(
        "UPDATE design_messages SET message_id = ?3
         WHERE request_id = ?1 AND chat_id = ?2 AND message_id IS NULL",
        params![input.request_id, input.chat_id, input.message_id],
    )?;
    if prepared > 0 {
        take_over(conn, input.request_id)?;
        let comments: Vec<String> = conn
            .prepare_cached(
                "SELECT discussion_id FROM design_message_comments WHERE request_id = ?1",
            )?
            .query_map([input.request_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        refuse_if_on_its_way(conn, input.request_id, &comments, None)?;
        share_ask(conn, input.request_id)?;
        share_answer(conn, input.request_id)?;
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

/// A queued message that a Design sent is not edited in its Chat: the record beside it
/// would still say what it said.
pub(crate) fn sent_from_design(conn: &Connection, message_id: &str) -> Result<bool, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM design_messages
             WHERE message_id = ?1 AND purpose <> 'mention')",
        )?
        .query_row([message_id], |row| row.get(0))?)
}

pub(crate) fn refuse_edit(conn: &Connection, message_id: &str) -> Result<(), Error> {
    if sent_from_design(conn, message_id)? {
        return Err(Error::Artifact(
            "This was sent from a Design. Take it back and change it on the Design.".into(),
        ));
    }
    Ok(())
}

/// The Chat and message of a request that still waits in its queue.
fn held_message(conn: &Connection, request_id: &str) -> Result<Option<(String, String)>, Error> {
    let found: Option<(String, String)> = conn
        .prepare_cached(
            "SELECT chat_id, message_id FROM design_messages
             WHERE request_id = ?1 AND message_id IS NOT NULL",
        )?
        .query_row([request_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    Ok(match found {
        Some((chat, message)) if crate::chats::input_is_waiting(conn, &chat, &message)? => {
            Some((chat, message))
        }
        _ => None,
    })
}

/// Where the saved request sends an earlier one again, its comments are this one's now,
/// and what of the earlier one still waits in a held queue goes: in the same write, so
/// that it is neither lost nor delivered twice.
fn take_over(conn: &Connection, request_id: &str) -> Result<(), Error> {
    let from: Option<String> = conn
        .prepare_cached("SELECT replaces FROM design_messages WHERE request_id = ?1")?
        .query_row([request_id], |row| row.get(0))?;
    let Some(from) = from else { return Ok(()) };
    let comments: Vec<String> = conn
        .prepare_cached("SELECT discussion_id FROM design_message_comments WHERE request_id = ?1")?
        .query_map([request_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for discussion_id in comments {
        crate::design_waiting::sent_again(conn, &from, request_id, &discussion_id)?;
    }
    if let Some((chat_id, message_id)) = held_message(conn, &from)? {
        crate::chats::withdraw_waiting_input(conn, &chat_id, &message_id)?;
    }
    Ok(())
}

/// An Ask's comment is made with its message, in the same write: both or neither.
fn share_ask(conn: &Connection, request_id: &str) -> Result<(), Error> {
    let ask: Option<(String, String, String, String)> = conn
        .prepare_cached(
            "SELECT m.artifact_id, m.looking, c.discussion_id, c.words FROM design_messages m
             JOIN design_message_comments c ON c.request_id = m.request_id
             WHERE m.request_id = ?1 AND m.purpose = 'ask'",
        )?
        .query_row([request_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    let Some((artifact_id, looking, discussion_id, words)) = ask else {
        return Ok(());
    };
    if !crate::discussions::exists(conn, &discussion_id)? {
        let Looked { mut pinned, .. } = serde_json::from_str(&looking)?;
        pinned.locator = FileLocator::Whole;
        crate::discussions::artifacts::publish_comment(
            conn,
            &discussion_id,
            &artifact_id,
            Some(&pinned),
            &words,
        )?;
    }
    Ok(())
}

/// An answer closes its question in the write that saves the answer.
fn share_answer(conn: &Connection, request_id: &str) -> Result<(), Error> {
    let answer: Option<(String, String)> = conn
        .prepare_cached(
            "SELECT c.discussion_id, c.words FROM design_messages m
             JOIN design_message_comments c ON c.request_id = m.request_id
             WHERE m.request_id = ?1 AND m.purpose = 'answer'",
        )?
        .query_row([request_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((discussion_id, words)) = answer else {
        return Ok(());
    };
    if crate::discussions::exists(conn, &discussion_id)? {
        crate::discussions::add_answer(conn, &discussion_id, &words)?;
        crate::discussions::set_resolved(conn, &discussion_id, true)?;
    }
    Ok(())
}

/// The person took their words back before they were sent: an answer's question stands
/// again, and the comment made of typed words goes with its message.
pub(crate) fn taken_back(conn: &Connection, message_id: &str) -> Result<(), Error> {
    // New Design is not said yet again: the next words carry it.
    conn.execute(
        "UPDATE design_messages SET message_id = NULL
         WHERE message_id = ?1 AND purpose = 'new'",
        [message_id],
    )?;
    // Not where another message, still there, carries the same comment.
    let comments: Vec<(String, String)> = conn
        .prepare_cached(
            "SELECT c.discussion_id, m.purpose FROM design_messages m
             JOIN design_message_comments c ON c.request_id = m.request_id
             WHERE m.message_id = ?1 AND m.purpose IN ('answer', 'ask')
               AND NOT EXISTS(
                   SELECT 1 FROM design_message_comments c2
                   JOIN design_messages m2 ON m2.request_id = c2.request_id
                   JOIN chat_messages x ON x.id = m2.message_id
                   WHERE c2.discussion_id = c.discussion_id AND x.id <> ?1)",
        )?
        .query_map([message_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (discussion_id, purpose) in comments {
        if !crate::discussions::exists(conn, &discussion_id)? {
            continue;
        }
        if purpose == "answer" {
            crate::discussions::set_resolved(conn, &discussion_id, false)?;
        } else {
            crate::discussions::take_away(conn, &discussion_id)?;
        }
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

fn counted(comments: usize) -> String {
    match comments {
        1 => "this change".to_owned(),
        count => format!("these {count} changes"),
    }
}

/// The part and screen of a place, as the canvas names them: none for the whole Design.
fn about(locator: &FileLocator) -> Option<String> {
    let FileLocator::Design {
        title,
        words,
        selector,
        ..
    } = locator
    else {
        return None;
    };
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // A part the person pointed at has an address; these two words name what has none.
    Some(match (words.as_str(), selector) {
        ("", None) => return None,
        ("Area", None) => format!("an area of {title}"),
        ("Whole screen", None) | ("", Some(_)) => title.clone(),
        _ => format!("{words}, {title}"),
    })
}

/// A sent message without the comments closed since: what was typed stays, and the
/// list keeps the lines of the others, each under its own number. `listed` are the
/// words of every comment it listed, and whether that one stays. A message that has
/// no list, such as typed words, is kept.
fn without_closed(text: String, listed: &[(String, bool)]) -> String {
    if listed.iter().all(|(_, kept)| *kept) {
        return text;
    }
    shorter(&text, listed).unwrap_or(text)
}

fn shorter(text: &str, listed: &[(String, bool)]) -> Option<String> {
    let header = format!("Make {}", counted(listed.len()));
    let (typed, rest) = text.rsplit_once(&header)?;
    let mut marks = Vec::new();
    let mut from = 0;
    for (words, _) in listed {
        let (mark, end) = line_of(rest, from, words)?;
        marks.push(mark);
        from = end;
    }
    let head = &rest[..*marks.first()?];
    let lines: String = marks
        .iter()
        .enumerate()
        .filter(|&(position, _)| listed[position].1)
        .map(|(position, &at)| &rest[at..marks.get(position + 1).copied().unwrap_or(rest.len())])
        .collect();
    let count = counted(listed.iter().filter(|(_, kept)| *kept).count());
    Some(format!("{typed}Make {count}{head}{lines}"))
}

/// Where the line that begins with `words` starts and where those words end, from
/// `from` on. A line starts with its comment's number, or with a dash.
fn line_of(text: &str, from: usize, words: &str) -> Option<(usize, usize)> {
    text[from..].match_indices(words).find_map(|(at, _)| {
        let before = &text[..from + at];
        let mark = before.strip_suffix("\n- ").or_else(|| {
            let number = before.strip_suffix(". ")?;
            let start = number.trim_end_matches(|each: char| each.is_ascii_digit());
            start
                .strip_suffix('\n')
                .filter(|_| start.len() < number.len())
        })?;
        Some((mark.len(), from + at + words.len()))
    })
}

/// A place of a Design in words an Agent can use: pixels of the screen where the list
/// says its size, else the share of it. A locator counts in ten-thousandths.
pub(crate) fn area(
    screens: &[DesignScreen],
    screen: &str,
    [x, y, width, height]: [u32; 4],
) -> Option<String> {
    if width == 0 && height == 0 {
        return None;
    }
    Some(match screens.iter().find(|each| each.id == screen) {
        Some(screen) => {
            let across = |at: u32| (at * screen.width + 5_000) / 10_000;
            let down = |at: u32| (at * screen.height + 5_000) / 10_000;
            format!(
                "at {},{} px, size {} × {} px",
                across(x),
                down(y),
                across(width),
                down(height)
            )
        }
        None => {
            let share = |at: u32| (at + 50) / 100;
            format!(
                "at {}%,{}% of the screen, size {}% × {}% of it",
                share(x),
                share(y),
                share(width),
                share(height)
            )
        }
    })
}

/// A whole-Design question is stored on the primary File. That File
/// is not a location the person asked about.
pub(crate) fn question_place(
    screens: &[DesignScreen],
    pinned: Option<&FileRevisionRef>,
) -> Option<String> {
    let pinned = pinned?;
    if matches!(pinned.locator, FileLocator::Whole) {
        return None;
    }
    place(screens, pinned)
}

/// Where on the Design a comment sits, in words.
pub(crate) fn place(screens: &[DesignScreen], pinned: &FileRevisionRef) -> Option<String> {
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
            if let Some(area) = area(screens, screen, [*x, *y, *width, *height]) {
                place.push_str(&format!(", {area}"));
            }
            place
        }
        FileLocator::HtmlPassage { page, quote, .. } => {
            format!("page {page:?}, part {quote:?}")
        }
        FileLocator::Whole
        | FileLocator::ImageRegion { .. }
        | FileLocator::PdfRegion { .. }
        | FileLocator::Time { .. }
        | FileLocator::Slide { .. }
        | FileLocator::Cells { .. }
        | FileLocator::Unread { .. } => format!("{:?}", pinned.artifact.as_ref()?.member),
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
        if let Some(from) = &changes.again {
            return self.prepare_design_again(request_id, chat_id, from, changes);
        }
        let ask = changes.is_ask();
        let answered = match &changes.answers {
            Some(question) => Some(self.answered_question(request_id, question, changes)?),
            None => None,
        };
        let purpose = if answered.is_some() {
            DesignPurpose::Answer
        } else if ask {
            DesignPurpose::Ask
        } else {
            DesignPurpose::Change
        };
        let (comments, looked) = match changes.typed().filter(|_| ask) {
            Some(words) => (
                vec![(
                    uuid::Uuid::new_v4().to_string(),
                    crate::discussions::comment_body(words)?.to_owned(),
                )],
                Some(serde_json::to_string(&self.looked(changes)?)?),
            ),
            None => match &answered {
                Some((question, words)) => {
                    (vec![(question.discussion_id.clone(), words.clone())], None)
                }
                None => (self.design_changes_comments(changes)?, None),
            },
        };
        // An answer goes to the one who asked, while its Chat can still be reached.
        let asker = answered
            .as_ref()
            .map(|(question, _)| question)
            .filter(|question| question.chat_id.is_some());
        if let Some(question) = asker
            && (question.chat_id.as_deref() != Some(chat_id)
                || changes
                    .agent_id
                    .as_ref()
                    .is_some_and(|agent| question.agent_id.as_ref() != Some(agent)))
        {
            return Err(Error::Artifact(
                "another Agent asked this; send your words as a new request, or answer the one \
                 who asked"
                    .into(),
            ));
        }
        let recipient = match asker.map_or(changes.agent_id.as_ref(), |q| q.agent_id.as_ref()) {
            Some(agent) => {
                if asker.is_some() {
                    self.prepare_chat_input(request_id, chat_id, Some(agent), &[])?;
                }
                Some(agent.clone())
            }
            None if asker.is_some() => None,
            None => self.address_recipient(request_id, chat_id)?,
        };
        write_scope::run(&self.connection, |tx| {
            let known: Vec<(String, String, Option<String>, String)> = tx
                .prepare_cached(
                    "SELECT artifact_id, version_id, sent_to, chat_id FROM design_messages
                     WHERE request_id = ?1 AND purpose IN ('change', 'ask', 'answer')",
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
                    && if ask || answered.is_some() {
                        tx.query_row(
                            "SELECT words = ?2 FROM design_message_comments WHERE request_id = ?1",
                            params![request_id, comments[0].1],
                            |row| row.get(0),
                        )?
                    } else {
                        kept == changes.discussion_ids
                    };
                return if same {
                    Ok(())
                } else {
                    Err(Error::RequestConflict(request_id.to_owned()))
                };
            }
            refuse_if_on_its_way(tx, request_id, &changes.discussion_ids, None)?;
            tx.execute(
                "INSERT INTO design_messages
                     (request_id, artifact_id, chat_id, version_id, purpose, sent_to, generation,
                      looking)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    request_id,
                    changes.artifact_id,
                    chat_id,
                    changes.version_id,
                    purpose.as_str(),
                    recipient,
                    workspace_generation(tx)?,
                    looked,
                ],
            )?;
            for (position, (discussion_id, words)) in comments.iter().enumerate() {
                tx.execute(
                    "INSERT INTO design_message_comments
                         (request_id, chat_id, position, discussion_id, words)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![request_id, chat_id, position, discussion_id, words],
                )?;
                if purpose != DesignPurpose::Answer {
                    crate::design_waiting::sent_with(tx, request_id, discussion_id)?;
                }
            }
            Ok(())
        })
    }

    /// [`Self::design_recipient`], with the message addressed where it has to be.
    fn address_recipient(
        &mut self,
        request_id: &str,
        chat_id: &str,
    ) -> Result<Option<String>, Error> {
        let (agent, address) = self.design_recipient(request_id, chat_id)?;
        if let Some(agent) = agent.as_deref().filter(|_| address) {
            self.prepare_chat_input(request_id, chat_id, Some(agent), &[])?;
        }
        Ok(agent)
    }

    /// The record of `from`, kept again under `request_id` for the message that sends it
    /// once more: to the same Chat or another, without the comments closed since.
    fn prepare_design_again(
        &mut self,
        request_id: &str,
        chat_id: &str,
        from: &str,
        changes: &DesignChanges,
    ) -> Result<(), Error> {
        let known: Option<(String, String, Option<String>)> = self
            .connection
            .prepare_cached(
                "SELECT artifact_id, chat_id, replaces FROM design_messages WHERE request_id = ?1",
            )?
            .query_row([request_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        if let Some((artifact_id, chat, replaces)) = known {
            let same = artifact_id == changes.artifact_id
                && chat == chat_id
                && replaces.as_deref() == Some(from);
            return if same {
                Ok(())
            } else {
                Err(Error::RequestConflict(request_id.to_owned()))
            };
        }
        let source = self.sent_request(from, &changes.artifact_id)?;
        let comments = self.comments_left(&source)?;
        if comments.is_empty() {
            return Err(Error::Artifact(
                "every comment of that request is closed, so there is nothing to send again".into(),
            ));
        }
        let recipient = match &changes.agent_id {
            Some(agent) => Some(agent.clone()),
            None => self.address_recipient(request_id, chat_id)?,
        };
        write_scope::run(&self.connection, |tx| {
            let ids: Vec<String> = comments.iter().map(|(id, _)| id.clone()).collect();
            let held = held_message(tx, from)?.map(|_| from);
            refuse_if_on_its_way(tx, request_id, &ids, held)?;
            tx.execute(
                "INSERT INTO design_messages
                     (request_id, artifact_id, chat_id, version_id, purpose, sent_to, generation,
                      looking, replaces)
                 SELECT ?1, artifact_id, ?2, ?3, purpose, ?4, ?5, looking, request_id
                 FROM design_messages WHERE request_id = ?6 AND artifact_id = ?7",
                params![
                    request_id,
                    chat_id,
                    changes.version_id,
                    recipient,
                    workspace_generation(tx)?,
                    from,
                    changes.artifact_id,
                ],
            )?;
            for (position, (discussion_id, words)) in comments.iter().enumerate() {
                tx.execute(
                    "INSERT INTO design_message_comments
                         (request_id, chat_id, position, discussion_id, words)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![request_id, chat_id, position, discussion_id, words],
                )?;
            }
            Ok(())
        })
    }

    fn sent_request(&self, request_id: &str, artifact_id: &str) -> Result<Sent, Error> {
        read_sent(
            &self.connection,
            "request_id = ?1 AND artifact_id = ?2",
            &[&request_id, &artifact_id],
        )?
        .pop()
        .ok_or_else(|| Error::Artifact("that request is not here any more".into()))
    }

    /// The comments of a request that can be sent again, with their words: those still
    /// there and open. An answer closed its question itself. New Design has none.
    pub(crate) fn comments_left(&self, sent: &Sent) -> Result<Vec<(String, String)>, Error> {
        let mut left = Vec::new();
        if sent.new {
            return Ok(left);
        }
        for (comment, words) in sent.comments(&self.connection)? {
            let id = comment.discussion_id;
            let there = if crate::discussions::exists(&self.connection, &id)? {
                sent.answer || self.discussion(&id, 1, 0)?.discussion.resolved_at.is_none()
            } else {
                crate::design_waiting::waits(&self.connection, &id)?
            };
            if there {
                left.push((id, words));
            }
        }
        Ok(left)
    }

    /// The text and files that `changes` sends again: those this request has saved
    /// already, or else those of the request it repeats.
    fn stored_message(
        &self,
        request_id: &str,
        from: &str,
        artifact_id: &str,
    ) -> Result<(String, Vec<ChatAttachmentContent>), Error> {
        if let Ok(saved) = self.sent_request(request_id, artifact_id)
            && let Some(message) = crate::chats::saved_message(&self.connection, &saved.message_id)?
        {
            return Ok(message);
        }
        let source = self.sent_request(from, artifact_id)?;
        let (text, files) = crate::chats::saved_message(&self.connection, &source.message_id)?
            .ok_or_else(|| Error::Artifact("that message is not here any more".into()))?;
        let left: HashSet<String> = self
            .comments_left(&source)?
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let listed: Vec<(String, bool)> = source
            .comments(&self.connection)?
            .into_iter()
            .map(|(comment, words)| (words, left.contains(&comment.discussion_id)))
            .collect();
        Ok((without_closed(text, &listed), files))
    }

    /// The files of the message that `changes` sends again; none for a fresh Send, whose
    /// files come from the field.
    pub fn design_again_files(
        &self,
        request_id: &str,
        changes: &DesignChanges,
    ) -> Result<Vec<ChatAttachmentContent>, Error> {
        Ok(match &changes.again {
            Some(from) => {
                self.stored_message(request_id, from, &changes.artifact_id)?
                    .1
            }
            None => Vec::new(),
        })
    }

    /// The question that `changes` answers and the answer's words. A question that has
    /// its answer keeps further words too, and nothing more is sent from this computer.
    fn answered_question(
        &mut self,
        request_id: &str,
        question: &str,
        changes: &DesignChanges,
    ) -> Result<(DesignQuestion, String), Error> {
        let words = changes.typed().ok_or(Error::EmptyComment)?;
        let words = crate::discussions::comment_body(words)?.to_owned();
        let found = crate::design_questions::question(&self.connection, question)?
            .filter(|found| found.artifact_id == changes.artifact_id)
            .filter(|_| changes.discussion_ids.is_empty())
            .ok_or_else(|| Error::Artifact("that is not a question about this Design".into()))?;
        let repeated: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM design_messages WHERE request_id = ?1)",
            [request_id],
            |row| row.get(0),
        )?;
        if !found.open && !repeated {
            self.in_immediate_write(|workspace| {
                crate::discussions::add_answer(&workspace.connection, question, &words)
            })?;
            return Err(Error::Artifact(
                "this question already has its answer. Your words were added to it, and \
                 nothing more was sent"
                    .into(),
            ));
        }
        Ok((found, words))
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
        if let Some(handover) = self.open_chat_handover(chat_id)? {
            let agent = handover.to.agent_id.or(handover.from.agent_id);
            return Ok((agent, false));
        }
        if let Some(owner) = self.chat_handed_to(chat_id)? {
            return Ok((owner.agent.map(|agent| agent.id), false));
        }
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
                 WHERE chat_id = ?1 AND request_id != ?2
                   AND purpose IN ('change', 'ask', 'answer')
                   AND message_id IS NOT NULL
                 ORDER BY rowid DESC LIMIT 1",
            )?
            .query_row([chat_id, request_id], |row| row.get(0))
            .optional()?
            .flatten();
        if let Some(agent) = sent.filter(|agent| self.agent(agent).is_ok()) {
            return Ok((Some(agent), true));
        }
        // Else the one it was started for, else the Agent whose Home it is: that is who
        // answers typed words there.
        let started_for = match self.chat_started_for(chat_id)? {
            Some(to) => Some(to.agent_id),
            None => self.home_chat_agent(chat_id)?,
        };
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
        if changes.discussion_ids.is_empty() && !changes.is_ask() {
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
                None => self.unanswered_words(id)?,
            };
            comments.push((id.clone(), words));
        }
        Ok(comments)
    }

    /// What goes again for a comment with nothing waiting: the words of the latest
    /// request that took it, where that one ended without a result or an own reply,
    /// else the newest the person wrote there. Never an Agent's words.
    fn unanswered_words(&self, discussion_id: &str) -> Result<String, Error> {
        let conn = &self.connection;
        let sent = read_sent(
            conn,
            "request_id IN (SELECT request_id FROM design_message_comments
                            WHERE discussion_id = ?1)",
            &[&discussion_id],
        )?;
        let states = states(conn, &sent)?;
        // One whose message is gone, taken back, says nothing.
        let latest = sent
            .iter()
            .zip(states)
            .rev()
            .find_map(|(sent, state)| Some((sent, state?)));
        if let Some((sent, AgentRequestState::Unanswered | AgentRequestState::Stopped)) = latest
            && sent.result().is_none()
            && !sent.awaits_person(conn)?
            && let Some((comment, words)) = sent
                .comments(conn)?
                .into_iter()
                .find(|(comment, _)| comment.discussion_id == discussion_id)
            && (comment.reply_entry_id.is_none() || comment.general)
        {
            return Ok(words);
        }
        crate::discussions::newest_by_person(conn, discussion_id)?
            .ok_or_else(|| Error::Artifact("reply with what you want changed, then send it".into()))
    }

    /// Where an Ask's comment goes and what was in sight, checked against the version.
    fn looked(&self, changes: &DesignChanges) -> Result<Looked, Error> {
        let artifact = self.artifact(&changes.artifact_id, Some(&changes.version_id))?;
        if artifact.artifact_type != ArtifactType::Design {
            return Err(Error::Artifact("only a Design takes words this way".into()));
        }
        let mut looking = changes.looking.clone().unwrap_or_default();
        looking.screens.truncate(10);
        let (member, locator) = match &looking.spot {
            Some(spot) => (spot.member.as_str(), spot.locator.clone()),
            None => (artifact.version.primary.as_str(), FileLocator::Whole),
        };
        let pinned = crate::discussions::artifacts::pin(
            &self.connection,
            &changes.artifact_id,
            &changes.version_id,
            member,
            &locator,
        )?;
        Ok(Looked { pinned, looking })
    }

    /// The Chat that the request under `request_id` was sent into.
    pub fn design_request_chat(&self, request_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .prepare_cached("SELECT chat_id FROM design_messages WHERE request_id = ?1")?
            .query_row([request_id], |row| row.get(0))
            .optional()?)
    }

    /// The messages of a Chat that a Design sent, which its queue does not edit.
    pub fn design_sent_messages(&self, chat_id: &str) -> Result<HashSet<String>, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT message_id FROM design_messages
                 WHERE chat_id = ?1 AND message_id IS NOT NULL AND purpose <> 'mention'",
            )?
            .query_map([chat_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The context lines of the messages of a Chat that were sent from a Design.
    pub fn design_sent_lines(&self, chat_id: &str) -> Result<Vec<DesignSentLine>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT m.message_id, m.artifact_id, m.version_id, a.title, v.number, m.looking,
                    (SELECT count(*) FROM design_message_comments c
                     WHERE c.request_id = m.request_id), m.purpose = 'answer'
             FROM design_messages m
             JOIN artifacts a ON a.id = m.artifact_id
             JOIN artifact_versions v ON v.id = m.version_id
             WHERE m.chat_id = ?1 AND m.message_id IS NOT NULL
               AND m.purpose IN ('change', 'ask', 'answer')
             ORDER BY m.rowid",
        )?;
        let mut rows = statement.query([chat_id])?;
        let mut lines = Vec::new();
        while let Some(row) = rows.next()? {
            let looking: Option<String> = row.get(5)?;
            let line = match looking {
                None if row.get(7)? => "Your answer".to_owned(),
                Some(looking) => serde_json::from_str::<Looked>(&looking)?.line(),
                None => match row.get::<_, u32>(6)? {
                    1 => "1 comment".to_owned(),
                    count => format!("{count} comments"),
                },
            };
            lines.push(DesignSentLine {
                message_id: row.get(0)?,
                artifact_id: row.get(1)?,
                version_id: row.get(2)?,
                title: row.get(3)?,
                number: row.get(4)?,
                line,
            });
        }
        Ok(lines)
    }

    /// The version that answering this message saved, also in a turn that went on with
    /// it.
    fn saved_by_answer(&self, sent: &Sent) -> Result<Option<String>, Error> {
        let mut turns: Vec<String> = self
            .connection
            .prepare_cached(
                "SELECT turn_id FROM chat_submission_attempts
                 WHERE message_id = ?1 AND turn_id IS NOT NULL",
            )?
            .query_map([&sent.message_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        turns.extend(
            crate::chats::addressing::continued_turns(&self.connection, &turns)?.into_values(),
        );
        saved_in_turns(&self.connection, &sent.artifact_id, &sent.chat_id, &turns)
    }

    /// The words of the Chat message that carries these comments: what a person reads in
    /// the Chat. A repeated request keeps the words it was prepared with, which may have
    /// become shared entries since.
    pub fn design_changes_message(
        &self,
        request_id: &str,
        changes: &DesignChanges,
    ) -> Result<String, Error> {
        if let Some(from) = &changes.again {
            return Ok(self
                .stored_message(request_id, from, &changes.artifact_id)?
                .0);
        }
        if let Some((question, words)) = changes.answers.as_ref().zip(changes.typed()) {
            let question = crate::design_questions::question(&self.connection, question)?
                .ok_or_else(|| Error::Artifact("that question is not there any more".into()))?;
            return Ok(format!("Answer to “{}”: {words}", question.question));
        }
        // An Ask's message is the person's words and nothing else.
        if let Some(words) = changes.typed().filter(|_| changes.is_ask()) {
            return Ok(words.to_owned());
        }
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
        let count = counted(comments.len());
        let lines = comments
            .iter()
            .map(|(id, words)| {
                Ok(match self.said_about(id)? {
                    Some(about) => format!("{words} ({about})"),
                    None => words.clone(),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let mut text = changes
            .typed()
            .map_or_else(String::new, |words| format!("{words}\n\n"));
        text.push_str(&format!(
            "Make {count} to {} v{}:",
            artifact.title, artifact.version.number
        ));
        let numbers = crate::design_waiting::numbers(&self.connection, &changes.artifact_id)?;
        for ((id, _), line) in comments.iter().zip(&lines) {
            match numbers.get(id) {
                Some(number) => text.push_str(&format!("\n{number}. {line}")),
                None => text.push_str(&format!("\n- {line}")),
            }
        }
        Ok(text)
    }

    /// The part and screen a comment sits on, as the message says them behind its words.
    fn said_about(&self, discussion_id: &str) -> Result<Option<String>, Error> {
        let waiting = crate::design_waiting::place_of(&self.connection, discussion_id)?;
        let pinned = match waiting {
            Some(pinned) => Some(pinned),
            None if crate::discussions::exists(&self.connection, discussion_id)? => self
                .discussion(discussion_id, 1, 0)?
                .discussion
                .file
                .map(|file| file.pinned),
            None => None,
        };
        Ok(pinned.and_then(|pinned| about(&pinned.locator)))
    }

    /// The Sends of a Design and where each stands, in a fixed number of reads.
    pub fn design_requests(&self, artifact_id: &str) -> Result<DesignRequests, Error> {
        let writing = self
            .artifact_attempts(Some(artifact_id))?
            .iter()
            .any(|attempt| attempt.state == ArtifactAttemptState::Writing);
        self.read(|workspace| {
            let conn = &workspace.connection;
            let artifact = workspace.artifact(artifact_id, None)?;
            let sent = read_sent(
                conn,
                "artifact_id = ?1 AND purpose <> 'new'",
                &[&artifact_id],
            )?;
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
            let message_ids: Vec<_> = sent.iter().map(|sent| sent.message_id.as_str()).collect();
            let held: HashSet<_> = crate::chats::handover::held_ids(conn, &message_ids)?
                .into_iter()
                .collect();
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
                    paused: state == AgentRequestState::Waiting
                        && (paused.contains(&sent.chat_id) || held.contains(&sent.message_id)),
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
                    again: !matches!(
                        state,
                        AgentRequestState::Working | AgentRequestState::Answered
                    ) && !workspace.comments_left(sent)?.is_empty(),
                    ask: sent.ask,
                    answered_by: workspace.answerer_name(sent)?,
                    harness: conn
                        .prepare_cached(
                            "SELECT COALESCE(
                                (SELECT t.harness FROM chat_submission_attempts a
                                 JOIN chat_turns t ON t.id = a.turn_id
                                 WHERE a.message_id = ?1 ORDER BY a.rowid DESC LIMIT 1),
                                (SELECT h.harness FROM chat_held_messages h
                                 WHERE h.message_id = ?1), chats.harness)
                             FROM chats WHERE id = ?2",
                        )?
                        .query_row(params![sent.message_id, sent.chat_id], |row| row.get(0))?,
                    agent_id: sent.sent_to.clone(),
                    answer: None,
                });
                let Some(request) = requests.last_mut() else {
                    continue;
                };
                if sent.ask && request.state == AgentRequestState::Answered {
                    let version = workspace.saved_by_answer(sent)?;
                    if version.is_none()
                        && let ChatSettledResult::Answered { text, .. } =
                            workspace.chat_settled_result(&sent.chat_id, &sent.message_id)?
                    {
                        request.answer = Some(text);
                    }
                    request.result = Some(DesignRequestResult {
                        number: version.as_ref().and_then(|id| versions.get(id).copied()),
                        version_id: version,
                    });
                }
            }
            let held = workspace.held_comments(&sent, &requests)?;
            let asked = requests.iter().any(|request| match request.state {
                AgentRequestState::Working | AgentRequestState::Unconfirmed => true,
                // A paused queue delivers nothing until the person says so.
                AgentRequestState::Waiting => !request.paused,
                AgentRequestState::Answered
                | AgentRequestState::Unanswered
                | AgentRequestState::Stopped => false,
            });
            Ok(DesignRequests {
                at_work: asked || writing,
                held,
                requests,
                maker: workspace.artifact_origin_chat(&artifact.current_version_id)?,
            })
        })
    }

    /// The comments still open whose latest request ended without a result and
    /// without a reply of their own.
    fn held_comments(
        &self,
        sent: &[Sent],
        requests: &[DesignRequest],
    ) -> Result<Vec<DesignHeldComment>, Error> {
        let conn = &self.connection;
        let mut held: Vec<DesignHeldComment> = Vec::new();
        for request in requests {
            let Some(sent) = sent
                .iter()
                .find(|each| each.request_id == request.request_id)
            else {
                continue;
            };
            // What was typed has its own way to be asked again.
            if sent.ask {
                continue;
            }
            let ended = matches!(
                request.state,
                AgentRequestState::Unanswered | AgentRequestState::Stopped
            ) && request.result.is_none()
                && request.waiting_version.is_none();
            for (comment, words) in sent.comments(conn)? {
                let id = comment.discussion_id;
                held.retain(|each| each.discussion_id != id);
                let replied = comment.reply_entry_id.is_some() && !comment.general;
                if ended
                    && !replied
                    && crate::discussions::exists(conn, &id)?
                    && self.discussion(&id, 1, 0)?.discussion.resolved_at.is_none()
                {
                    held.push(DesignHeldComment {
                        discussion_id: id,
                        words,
                    });
                }
            }
        }
        Ok(held)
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
            if sent.new {
                told.push(NEW_CONTEXT.to_owned());
                continue;
            }
            let id = &sent.artifact_id;
            let version = self.artifact(id, Some(&sent.version_id))?;
            let mut text = format!(
                "The person sent this from the Design {:?} (Artifact {id}), looking at version \
                 {} ({}).",
                version.title, version.version.number, sent.version_id
            );
            // Queued behind another request of this Chat, it goes on from that answer.
            let from = sent.followed(&self.connection, &[])?;
            if from != sent.version_id {
                text.push_str(&format!(
                    " You have saved version {} since, and this goes on from it.",
                    self.artifact(id, Some(&from))?.version.number
                ));
            }
            if sent.answer {
                text.push_str(&self.answer_context(&sent)?);
                told.push(text);
                continue;
            }
            if sent.ask {
                text.push_str(&self.ask_context(&sent)?);
                told.push(text);
                continue;
            }
            let screens = self.listed_screens(id, &sent.version_id)?;
            text.push_str("\nThey ask for these changes:");
            let numbers = crate::design_waiting::numbers(&self.connection, id)?;
            for (comment, words) in sent.comments(&self.connection)? {
                let discussion = &comment.discussion_id;
                let (pinned, thread) = self.carried_comment(&sent.request_id, discussion)?;
                let Some(pinned) = pinned else { continue };
                text.push_str(&format!("\n\nComment {discussion}"));
                if let Some(number) = numbers.get(discussion) {
                    text.push_str(&format!(" (number {number})"));
                }
                if let Some(place) = place(&screens, &pinned) {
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
                 reply {id} --comment COMMENT_ID --text \"…\"` once for each comment. {}",
                crate::artifacts::DESIGN_TOOL_HINT
            ));
            told.push(text);
        }
        Ok((!told.is_empty()).then(|| told.join("\n\n")))
    }

    /// The screens the version's list names, with their sizes. Empty without a list.
    fn listed_screens(
        &self,
        artifact_id: &str,
        version_id: &str,
    ) -> Result<Vec<DesignScreen>, Error> {
        let version = self.artifact(artifact_id, Some(version_id))?.version;
        Ok(match self.design_or_page(&version) {
            ArtifactDesignStatus::Ready { design } => design.screens,
            ArtifactDesignStatus::None | ArtifactDesignStatus::Invalid { .. } => Vec::new(),
        })
    }

    fn ask_looked(&self, sent: &Sent) -> Result<Looked, Error> {
        let looking: String = self.connection.query_row(
            "SELECT looking FROM design_messages WHERE request_id = ?1 AND artifact_id = ?2",
            [&sent.request_id, &sent.artifact_id],
            |row| row.get(0),
        )?;
        Ok(serde_json::from_str(&looking)?)
    }

    /// What an Ask says about what the person had in front of them, and how to answer.
    fn ask_context(&self, sent: &Sent) -> Result<String, Error> {
        let looked = self.ask_looked(sent)?;
        let id = &sent.artifact_id;
        let mut text = format!("\nIn sight: {}.", looked.line());
        if matches!(looked.pinned.locator, FileLocator::Design { .. })
            && let Some(place) = place(
                &self.listed_screens(&sent.artifact_id, &sent.version_id)?,
                &looked.pinned,
            )
        {
            text.push_str(&format!("\n\"This\" is {place}."));
        }
        text.push_str(&format!(
            "\nThe message is what they typed on the canvas. To change the Design, run \
             `ticketd design open {id}`, edit the folder it names, and run `ticketd design save \
             {id} --note \"…\"` once. End your turn with a short answer: it is shown with their \
             words, so do not run `ticketd design reply`. {}",
            crate::artifacts::DESIGN_TOOL_HINT
        ));
        Ok(text)
    }

    /// What an answer says: the question as it was asked, the answer, and what it allows.
    fn answer_context(&self, sent: &Sent) -> Result<String, Error> {
        let mut text = String::new();
        for (comment, words) in sent.comments(&self.connection)? {
            let Some(question) =
                crate::design_questions::question(&self.connection, &comment.discussion_id)?
            else {
                continue;
            };
            text.push_str(&format!(
                "\nThe message answers the design question {} asked: \"{}\"",
                question.asked_by, question.question
            ));
            if !question.answers.is_empty() {
                text.push_str(&format!(
                    " Ready answers were: {}.",
                    question.answers.join("; ")
                ));
            }
            let screens = self.listed_screens(&sent.artifact_id, &sent.version_id)?;
            if let Some(place) = question_place(&screens, question.pinned.as_ref()) {
                text.push_str(&format!("\nIt is about {place}."));
            }
            text.push_str(&format!("\nThe answer: {words}"));
        }
        let id = &sent.artifact_id;
        text.push_str(&format!(
            "\nIf the answer changes the Design, run `ticketd design open {id}`, edit the folder \
             it names, and run `ticketd design save {id} --note \"…\"`. End your turn with a \
             short answer: it is shown under theirs, so do not run `ticketd design reply`. The \
             answer approves no command. {}",
            crate::artifacts::DESIGN_TOOL_HINT
        ));
        Ok(text)
    }

    /// The saved Agent's name, else the harness's.
    fn answerer_name(&self, sent: &Sent) -> Result<String, Error> {
        if let Some(agent) = &sent.sent_to
            && let Ok(agent) = self.agent(ParticipantKey::parse(agent).agent_id)
        {
            return Ok(agent.name);
        }
        let harness = self.chat(&sent.chat_id)?.harness;
        Ok(find_descriptor(HARNESS_DESCRIPTORS, &harness)
            .map_or(harness.clone(), |found| found.name.to_owned()))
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
        let statuses = self.read(|workspace| chat_statuses(&workspace.connection, &sent))?;
        for (sent, status) in sent.iter().zip(statuses) {
            if !matches!(status, SettledStatus::Answered { .. }) {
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
                // Words typed on the canvas are done with once they are answered.
                if sent.ask {
                    self.set_discussion_resolved(id, true)?;
                }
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
