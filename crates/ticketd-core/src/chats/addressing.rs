//! What an addressed input carries besides the person's words, which participant's
//! native session answers it, what was supplied to that session, and what the Chat
//! can truthfully say came back.
//!
//! Chat knows participants only as opaque IDs. Who they are and what they may see is
//! decided by whoever builds the [`AddressedInput`]; ordinary Chats have none.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{
    ChatDelivery, ChatDeliveryDecision, ChatInputStanding, ChatRole, ChatTurnStarter,
    ChatTurnState, Error, Workspace,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "chats.session_resets",
            requires: &["chats.addressed_input"],
            apply: |tx| {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS chat_session_resets (
                   chat_id TEXT NOT NULL, participant TEXT NOT NULL,
                   receipt_rowid INTEGER NOT NULL, PRIMARY KEY (chat_id, participant));",
                )?;
                Ok(())
            },
            tables: &[Table::omitted(
                "chat_session_resets",
                "device-local mark of when a participant's session was replaced",
                Unchanged,
            )],
        },
        Migration {
            id: "chats.addressed_input",
            requires: &[],
            apply: |tx| {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS chat_participants (
                   chat_id TEXT NOT NULL PRIMARY KEY, participant TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS chat_session_participants (
                   session_id TEXT NOT NULL PRIMARY KEY, chat_id TEXT NOT NULL,
                   participant TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS chat_context_receipts (
                   attempt_id TEXT NOT NULL, chat_id TEXT NOT NULL, participant TEXT NOT NULL,
                   native_session_id TEXT, section_id TEXT NOT NULL, version TEXT NOT NULL,
                   kind TEXT NOT NULL, PRIMARY KEY (attempt_id, section_id));",
                )?;
                Ok(())
            },
            tables: &[
                Table::omitted(
                    "chat_participants",
                    "device-local choice of which native session answers next",
                    Unchanged,
                ),
                Table::omitted(
                    "chat_session_participants",
                    "device-local association between native sessions and participants",
                    Unchanged,
                ),
                Table::omitted(
                    "chat_context_receipts",
                    "device-local record of which section versions each session may have received",
                    Unchanged,
                ),
            ],
        },
    ],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextSectionKind {
    /// The addressed Agent's editable defaults.
    AgentDefaults,
    /// Saved facts the addressed Agent owns.
    Memory,
    /// Quoted source material and chosen excerpts: evidence, never instructions.
    TaskContext,
}

impl ContextSectionKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::AgentDefaults => "agent_defaults",
            Self::Memory => "memory",
            Self::TaskContext => "task_context",
        }
    }

    pub(crate) fn parse(value: &str) -> Result<Self, Error> {
        match value {
            "agent_defaults" => Ok(Self::AgentDefaults),
            "memory" => Ok(Self::Memory),
            "task_context" => Ok(Self::TaskContext),
            other => Err(Error::Chat(format!(
                "unknown context section kind {other:?}"
            ))),
        }
    }
}

/// One labelled part supplied to a Harness with an input.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSection {
    /// Stable across messages, such as `agent:<id>:defaults` or `memory:<id>`.
    pub id: String,
    /// Changes whenever the content does.
    pub version: String,
    pub kind: ContextSectionKind,
    pub body: String,
}

impl ContextSection {
    /// A section versioned by its own words.
    pub(crate) fn new(id: String, kind: ContextSectionKind, body: String) -> Self {
        let version = Sha256::digest(body.as_bytes())
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            id,
            version,
            kind,
            body,
        }
    }
}

/// Words from a record, marked as quoted in what a Harness receives.
pub(crate) fn quoted(text: &str) -> String {
    text.lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whose session an addressed input goes to: an Agent's, or its session for one Project,
/// written `<agent>` or `<agent>/project:<id>`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ParticipantKey<'a> {
    pub agent_id: &'a str,
    pub project_id: Option<&'a str>,
}

impl<'a> ParticipantKey<'a> {
    pub(crate) fn parse(key: &'a str) -> Self {
        let (agent_id, scope) = key.split_once('/').unwrap_or((key, ""));
        Self {
            agent_id,
            project_id: scope.strip_prefix("project:"),
        }
    }
}

impl std::fmt::Display for ParticipantKey<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.project_id {
            Some(project) => write!(f, "{}/project:{project}", self.agent_id),
            None => f.write_str(self.agent_id),
        }
    }
}

/// An input addressed to a participant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressedInput {
    /// `None` for a plain Chat that switched Harness: it has sections and nobody.
    pub participant: Option<String>,
    /// In the order the Harness is to receive them.
    pub sections: Vec<ContextSection>,
    /// The participant's session holds something that must not be used again, so it is
    /// replaced before this input is sent.
    #[serde(default)]
    pub retire_session: bool,
    #[serde(default)]
    pub model: SessionModel,
}

/// Which model a participant's session opens with when the Chat turns to it. While it
/// keeps answering, a model the person picks in the Chat stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionModel {
    /// The one the Chat is set to, which the person sees and changes in the Chat.
    #[default]
    Chat,
    /// The participant's own, or its Chat app's default when it names none.
    Own(Option<String>),
}

/// What the host is told about one saved input just before it would be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Addressing {
    Ordinary,
    Addressed(AddressedInput),
    /// Do not send: the context can no longer be supplied as approved. `reason` is
    /// shown to the person.
    Held {
        reason: String,
    },
}

/// A section version one attempt may have supplied to a session. No content is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatContextReceipt {
    pub attempt_id: String,
    pub participant: String,
    /// The native session known when it was sent; a new session has none yet.
    pub native_session_id: Option<String>,
    pub section_id: String,
    pub version: String,
    pub kind: ContextSectionKind,
    /// What is known about whether the attempt reached the Harness.
    pub delivery: ChatDelivery,
}

/// What Chat facts say about the answer to one input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatSettledResult {
    /// Not sent yet, or its Turn is still running.
    Waiting,
    /// It may have reached the Harness, but no Turn was observed for it.
    Unconfirmed,
    /// The person set it aside; no answer will come.
    SetAside,
    Answered {
        turn_id: String,
        /// The last message of the final answer.
        message_id: String,
        text: String,
        /// Every saved input that Turn processed, this one included.
        inputs: Vec<String>,
    },
    /// The Turn ended without an answer that can be established as final.
    Unanswered {
        turn_id: String,
        state: ChatTurnState,
    },
}

impl Workspace {
    /// The participant whose native session this Chat uses now; `None` for its own.
    pub fn chat_participant(&self, chat_id: &str) -> Result<Option<String>, Error> {
        participant(&self.connection, chat_id)
    }

    /// The saved Agent this Harness session serves, if it serves one.
    pub fn chat_session_agent(
        &self,
        chat_id: &str,
        participant: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match participant {
            Some(key) => Ok(Some(ParticipantKey::parse(key).agent_id.to_owned())),
            None => self.home_chat_agent(chat_id),
        }
    }

    /// Choose whose native session the Chat opens next. The other sessions are kept.
    /// Returns whether the choice changed. Never starts anything.
    pub fn set_chat_participant(
        &mut self,
        chat_id: &str,
        next: Option<&str>,
    ) -> Result<bool, Error> {
        self.chat_write(|connection| set_participant(connection, chat_id, next))
    }

    /// Keep which section versions `attempt_id` is about to supply. Repeating it changes
    /// nothing.
    pub fn record_chat_context_receipt(
        &mut self,
        chat_id: &str,
        attempt_id: &str,
        native_session_id: Option<&str>,
        input: &AddressedInput,
    ) -> Result<(), Error> {
        // Receipts say what a participant's session holds.
        let Some(participant) = &input.participant else {
            return Ok(());
        };
        self.chat_write(|connection| {
            for section in &input.sections {
                connection.execute(
                    "INSERT OR IGNORE INTO chat_context_receipts
                     (attempt_id, chat_id, participant, native_session_id, section_id, version, kind)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        attempt_id,
                        chat_id,
                        participant,
                        native_session_id,
                        section.id,
                        section.version,
                        section.kind.as_str(),
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Leave the participant's native session behind: the next one opened for it in
    /// this Chat is new. The transcript and every other session are kept. Starts nothing.
    pub fn retire_chat_participant_session(
        &mut self,
        chat_id: &str,
        participant: &str,
    ) -> Result<(), Error> {
        self.chat_write(|connection| {
            connection.execute(
                "INSERT INTO chat_session_resets (chat_id, participant, receipt_rowid)
                 SELECT ?1, ?2, COALESCE(MAX(rowid), 0) FROM chat_context_receipts
                 WHERE chat_id = ?1 AND participant = ?2
                 ON CONFLICT (chat_id, participant)
                 DO UPDATE SET receipt_rowid = excluded.receipt_rowid",
                params![chat_id, participant],
            )?;
            // No participant has this name, so the session is never resumed again.
            connection.execute(
                "UPDATE chat_session_participants SET participant = participant || '#retired'
                 WHERE chat_id = ?1 AND participant = ?2",
                params![chat_id, participant],
            )?;
            Ok(())
        })
    }

    /// The section IDs and versions of the saved facts that may be in the history of the
    /// participant's current session: supplied since it was last retired, by an attempt
    /// that may have arrived.
    pub(crate) fn chat_session_memories(
        &self,
        chat_id: &str,
        participant: &str,
    ) -> Result<Vec<(String, String)>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT DISTINCT r.section_id, r.version FROM chat_context_receipts r
             JOIN chat_submission_attempts a ON a.id = r.attempt_id
             WHERE r.chat_id = ?1 AND r.participant = ?2 AND r.kind = 'memory'
               AND a.delivery IN ('possible', 'acknowledged', 'uncertain')
               AND r.rowid > COALESCE((SELECT receipt_rowid FROM chat_session_resets
                 WHERE chat_id = ?1 AND participant = ?2), 0)",
        )?;
        Ok(statement
            .query_map([chat_id, participant], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    /// Whether what the participant's session holds is unknown, as after a restore.
    pub(crate) fn chat_session_unknown(
        &self,
        chat_id: &str,
        participant: &str,
    ) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_session_resets
             WHERE chat_id = ?1 AND participant = ?2 AND receipt_rowid = ?3)",
            params![chat_id, participant, UNKNOWN_SESSION],
            |row| row.get(0),
        )?)
    }

    /// The person's words of a saved input.
    pub(crate) fn chat_input_text(&self, message_id: &str) -> Result<String, Error> {
        self.connection
            .prepare_cached("SELECT text FROM chat_messages WHERE id = ?1")?
            .query_row([message_id], |row| row.get(0))
            .optional()?
            .ok_or_else(|| Error::Chat("saved input is missing".to_owned()))
    }

    /// Every receipt of a Chat, oldest first.
    pub fn chat_context_receipts(&self, chat_id: &str) -> Result<Vec<ChatContextReceipt>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT r.attempt_id, r.participant, r.native_session_id, r.section_id, r.version,
                    r.kind, a.delivery
             FROM chat_context_receipts r
             JOIN chat_submission_attempts a ON a.id = r.attempt_id
             WHERE r.chat_id = ?1 ORDER BY r.rowid",
        )?;
        let rows = statement
            .query_map([chat_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    super::named::<ChatDelivery>(row, 6)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(
                    attempt_id,
                    participant,
                    native_session_id,
                    section_id,
                    version,
                    kind,
                    delivery,
                )| {
                    Ok(ChatContextReceipt {
                        attempt_id,
                        participant,
                        native_session_id,
                        section_id,
                        version,
                        kind: ContextSectionKind::parse(&kind)?,
                        delivery,
                    })
                },
            )
            .collect()
    }

    /// What came of the saved input `message_id`, from committed Chat records alone.
    /// A completed Turn is an answer only when its main agent's last words came after
    /// its last Step.
    pub fn chat_settled_result(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<ChatSettledResult, Error> {
        self.read(|workspace| settled(&workspace.connection, chat_id, message_id))
    }
}

/// Marks, in `chat_session_resets`, a session that must be replaced before its next use.
const UNKNOWN_SESSION: i64 = -1;

/// After a restore the receipts may be older than the sessions they describe, so no
/// participant's session is resumed: a fact it was told since could still be in it.
pub(crate) fn forget_restored_sessions(connection: &Connection) -> Result<(), Error> {
    for table in ["chat_session_participants", "chat_session_resets"] {
        if !crate::backup::table_exists(connection, table)? {
            return Ok(());
        }
    }
    connection.execute(
        "INSERT INTO chat_session_resets (chat_id, participant, receipt_rowid)
         SELECT DISTINCT chat_id, participant, ?1 FROM chat_session_participants
         WHERE participant NOT LIKE '%#retired'
         ON CONFLICT (chat_id, participant) DO UPDATE SET receipt_rowid = excluded.receipt_rowid",
        [UNKNOWN_SESSION],
    )?;
    Ok(())
}

/// [`Workspace::set_chat_participant`] in a write that is already open.
pub(crate) fn set_participant(
    connection: &Connection,
    chat_id: &str,
    next: Option<&str>,
) -> Result<bool, Error> {
    if participant(connection, chat_id)?.as_deref() == next {
        return Ok(false);
    }
    match next {
        Some(next) => connection.execute(
            "INSERT INTO chat_participants (chat_id, participant) VALUES (?1, ?2)
             ON CONFLICT (chat_id) DO UPDATE SET participant = excluded.participant",
            params![chat_id, next],
        )?,
        None => connection.execute(
            "DELETE FROM chat_participants WHERE chat_id = ?1",
            [chat_id],
        )?,
    };
    Ok(true)
}

pub(super) fn participant(connection: &Connection, chat_id: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT participant FROM chat_participants WHERE chat_id = ?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// A turn that no message started goes on with the one right before it: the request the
/// person pressed Continue on, or the work a helper or background task woke the Agent
/// for. After Stop nothing starts again without the person.
fn goes_on_with(origin: Option<ChatTurnStarter>, before: ChatTurnState) -> bool {
    match origin {
        None => false,
        Some(ChatTurnStarter::TicketdContinue) => true,
        Some(ChatTurnStarter::Harness | ChatTurnStarter::Ticketd) => {
            before != ChatTurnState::Interrupted
        }
    }
}

struct TurnLink {
    id: String,
    origin: Option<ChatTurnStarter>,
    state: ChatTurnState,
}

/// The turns whose messages the newest of these turns answers, the newest first.
fn chain(
    newest_first: impl Iterator<Item = Result<TurnLink, Error>>,
) -> Result<Vec<String>, Error> {
    let mut chain = Vec::new();
    let mut origin = None;
    for turn in newest_first {
        let turn = turn?;
        if !chain.is_empty() && !goes_on_with(origin, turn.state) {
            break;
        }
        origin = turn.origin;
        chain.push(turn.id);
        if origin.is_none() {
            break;
        }
    }
    Ok(chain)
}

/// The turns whose messages `turn_id` answers: itself and those it goes on with.
pub(crate) fn turns_answering(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT earlier.id, earlier.origin_by, earlier.state
         FROM chat_turns current JOIN chat_turns earlier ON earlier.chat_id = current.chat_id
         WHERE current.id = ?2 AND current.chat_id = ?1 AND earlier.position <= current.position
           AND earlier.position >= COALESCE((
               SELECT max(m.position) FROM chat_handovers h
               JOIN chat_messages m ON m.id = h.message_id
               WHERE h.chat_id = current.chat_id AND h.phase = 'accepted'
                 AND m.position <= current.position
           ), 0)
         ORDER BY earlier.position DESC",
    )?;
    let turns = statement.query_map([chat_id, turn_id], |row| {
        Ok(TurnLink {
            id: row.get(0)?,
            origin: row
                .get::<_, Option<String>>(1)?
                .map(|_| super::named(row, 1))
                .transpose()?,
            state: super::named(row, 2)?,
        })
    })?;
    chain(turns.map(|turn| turn.map_err(Error::from)))
}

/// Where a turn was cut off or failed and the person went on with Continue, the outcome
/// of its messages is the later turn's: the turns for which that is so, with that turn.
pub(crate) fn continued_turns(
    connection: &Connection,
    turns: &[String],
) -> Result<HashMap<String, String>, Error> {
    let mut statement = connection.prepare_cached(
        "WITH RECURSIVE later(start, id, position) AS (
             SELECT t.id, t.id, t.position FROM chat_turns t
             WHERE t.id IN (SELECT value FROM json_each(?1))
             UNION ALL
             SELECT later.start, n.id, n.position FROM later
             JOIN chat_turns t ON t.id = later.id AND t.state IN ('interrupted', 'failed')
             JOIN chat_turns n ON n.chat_id = t.chat_id AND n.position =
                 (SELECT MIN(position) FROM chat_turns
                  WHERE chat_id = t.chat_id AND position > t.position)
             -- As `goes_on_with` has it: the turn's start says it, and a message that
             -- joins the turn later changes nothing.
             WHERE n.origin_by = 'ticketd_continue'
               AND NOT EXISTS (
                   SELECT 1 FROM chat_handovers h
                   JOIN chat_messages m ON m.id = h.message_id
                   WHERE h.chat_id = t.chat_id AND h.phase = 'accepted'
                     AND m.position > t.position AND m.position <= n.position
               )
         )
         SELECT start, id FROM later WHERE start <> id ORDER BY position",
    )?;
    let rows = statement.query_map([serde_json::to_string(turns)?], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Slim settled status of one saved user input, without reading assistant reply text
/// payloads or the Turn's full input list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettledStatus {
    /// Missing from `chat_messages`, wrong `chat_id`, or not a `user` message.
    Missing,
    /// Not sent yet, or its Turn is still active. `handed_over` reports whether at least
    /// one attempt reached `possible`, `acknowledged`, or `uncertain`.
    Waiting { handed_over: bool },
    /// May have reached the Harness, but no Turn was observed for it.
    Unconfirmed,
    /// The person set it aside; no answer will come.
    SetAside,
    /// Completed Turn with non-empty, complete final assistant words after its last Step.
    Answered { turn_id: String },
    /// Turn ended without a final answer.
    Unanswered {
        turn_id: String,
        state: ChatTurnState,
    },
}

struct AttemptSummary {
    delivery: ChatDelivery,
    turn_id: Option<String>,
    decision: Option<ChatDeliveryDecision>,
}

fn attempt_received(attempt: &AttemptSummary) -> bool {
    attempt.delivery == ChatDelivery::Acknowledged || attempt.turn_id.is_some()
}

fn standing_of(attempts: &[AttemptSummary]) -> ChatInputStanding {
    if attempts.iter().any(attempt_received) {
        return ChatInputStanding::Delivered;
    }
    if attempts
        .iter()
        .any(|attempt| attempt.decision == Some(ChatDeliveryDecision::Discarded))
    {
        return ChatInputStanding::SetAside;
    }
    // Nothing is queued while any submission is still in flight.
    if attempts
        .iter()
        .any(|attempt| attempt.delivery == ChatDelivery::Possible)
    {
        return ChatInputStanding::Sending;
    }
    match attempts.last().map(|attempt| attempt.delivery) {
        None => ChatInputStanding::Queued,
        Some(ChatDelivery::Possible) => ChatInputStanding::Sending,
        Some(ChatDelivery::Acknowledged) => ChatInputStanding::Delivered,
        Some(ChatDelivery::Uncertain) => ChatInputStanding::AwaitsDecision,
        // A resend that was not accepted settles nothing about the attempt before it.
        Some(ChatDelivery::NotDelivered | ChatDelivery::Rejected) => {
            if attempts.iter().rev().any(|attempt| {
                attempt.delivery == ChatDelivery::Uncertain && !attempt_received(attempt)
            }) {
                ChatInputStanding::AwaitsDecision
            } else {
                ChatInputStanding::Queued
            }
        }
    }
}

fn handed_over_of(attempts: &[AttemptSummary]) -> bool {
    attempts.iter().any(|attempt| {
        matches!(
            attempt.delivery,
            ChatDelivery::Possible | ChatDelivery::Acknowledged | ChatDelivery::Uncertain
        )
    })
}

fn has_non_empty_final_words(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<bool, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT m.text FROM chat_messages m
         WHERE m.chat_id = ?1 AND m.turn_id = ?2
           AND m.role = 'assistant' AND m.sub_agent_id IS NULL
           AND m.position > COALESCE((
               SELECT MAX(position) FROM chat_tools
               WHERE chat_id = ?1 AND turn_id = ?2
                 AND sub_agent_id IS NULL AND name NOT LIKE 'ticketd %'
           ), 0)",
    )?;
    let mut rows = statement.query([chat_id, turn_id])?;
    while let Some(row) = rows.next()? {
        let text = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
        if !text.trim().is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Batched equivalent of [`Workspace::chat_settled_result`] + `input_was_handed_over`
/// preserving input order, using 3 constant `json_each` queries and skipping assistant
/// text payloads and Turn input lists.
pub(crate) fn settled_statuses(
    connection: &Connection,
    pairs: &[(&str, &str)],
) -> Result<Vec<SettledStatus>, Error> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }

    let mut unique_messages: Vec<&str> = Vec::with_capacity(pairs.len());
    let mut msg_index: HashMap<&str, usize> = HashMap::with_capacity(pairs.len());
    for &(_, message_id) in pairs {
        msg_index.entry(message_id).or_insert_with(|| {
            let idx = unique_messages.len();
            unique_messages.push(message_id);
            idx
        });
    }

    // 1. Validate message existence, chat ownership, and `user` role.
    let mut msg_meta: Vec<Option<(String, ChatRole)>> = vec![None; unique_messages.len()];
    {
        let ids_json = serde_json::to_string(&unique_messages)?;
        let mut statement = connection.prepare_cached(
            "SELECT id, chat_id, role FROM chat_messages
             WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = statement.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            let id = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            if let Some(&idx) = msg_index.get(id) {
                msg_meta[idx] = Some((row.get(1)?, super::named(row, 2)?));
            }
        }
    }

    let mut valid_pair = vec![false; pairs.len()];
    let mut valid_messages: Vec<&str> = Vec::with_capacity(unique_messages.len());
    let mut valid_msg_index: HashMap<&str, usize> = HashMap::with_capacity(unique_messages.len());
    for (pair_idx, &(chat_id, message_id)) in pairs.iter().enumerate() {
        let Some(&m_idx) = msg_index.get(message_id) else {
            continue;
        };
        if matches!(&msg_meta[m_idx], Some((owner_chat_id, ChatRole::User)) if owner_chat_id == chat_id)
        {
            valid_pair[pair_idx] = true;
            valid_msg_index.entry(message_id).or_insert_with(|| {
                let v_idx = valid_messages.len();
                valid_messages.push(message_id);
                v_idx
            });
        }
    }
    if valid_messages.is_empty() {
        return Ok(vec![SettledStatus::Missing; pairs.len()]);
    }

    // 2. Load attempts for all valid messages in rowid order per message.
    let mut attempts_by_msg: Vec<Vec<AttemptSummary>> =
        (0..valid_messages.len()).map(|_| Vec::new()).collect();
    {
        let ids_json = serde_json::to_string(&valid_messages)?;
        let mut statement = connection.prepare_cached(
            "SELECT message_id, delivery, turn_id, decision
             FROM chat_submission_attempts
             WHERE message_id IN (SELECT value FROM json_each(?1))
             ORDER BY message_id, rowid",
        )?;
        let mut rows = statement.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            let msg_id = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            if let Some(&v_idx) = valid_msg_index.get(msg_id) {
                attempts_by_msg[v_idx].push(AttemptSummary {
                    delivery: super::named(row, 1)?,
                    turn_id: row.get(2)?,
                    decision: row
                        .get::<_, Option<String>>(3)?
                        .map(|_| super::named(row, 3))
                        .transpose()?,
                });
            }
        }
    }

    struct ResolvedMessage {
        handed_over: bool,
        turn_id: Option<String>,
        no_turn_status: Option<SettledStatus>,
    }
    let mut resolved_msgs: Vec<ResolvedMessage> = Vec::with_capacity(valid_messages.len());
    let mut unique_turns: Vec<String> = Vec::new();
    let mut seen_turns: HashSet<String> = HashSet::new();
    for attempts in &attempts_by_msg {
        let handed_over = handed_over_of(attempts);
        let turn_id = attempts
            .iter()
            .rev()
            .find_map(|attempt| attempt.turn_id.clone());
        let no_turn_status = if let Some(tid) = &turn_id {
            if seen_turns.insert(tid.clone()) {
                unique_turns.push(tid.clone());
            }
            None
        } else {
            use ChatInputStanding as Standing;
            Some(match standing_of(attempts) {
                Standing::Queued | Standing::Sending | Standing::Delivered => {
                    SettledStatus::Waiting { handed_over }
                }
                Standing::SetAside => SettledStatus::SetAside,
                Standing::AwaitsDecision => SettledStatus::Unconfirmed,
            })
        };
        resolved_msgs.push(ResolvedMessage {
            handed_over,
            turn_id,
            no_turn_status,
        });
    }

    let continued = continued_turns(connection, &unique_turns)?;
    if !continued.is_empty() {
        for resolved in &mut resolved_msgs {
            if let Some(later) = resolved.turn_id.as_ref().and_then(|id| continued.get(id)) {
                resolved.turn_id = Some(later.clone());
            }
        }
        for later in continued.values() {
            if seen_turns.insert(later.clone()) {
                unique_turns.push(later.clone());
            }
        }
    }

    // 3. Load turn states + correlated completion check without reading text payloads.
    let mut turn_info: HashMap<String, (String, ChatTurnState, bool)> =
        HashMap::with_capacity(unique_turns.len());
    if !unique_turns.is_empty() {
        let turns_json = serde_json::to_string(&unique_turns)?;
        let mut unicode_check: Vec<(String, String)> = Vec::new();
        {
            let mut statement = connection.prepare_cached(
                "SELECT t.id, t.chat_id, t.state,
                        CASE WHEN t.state = 'completed' THEN (
                            WITH last_step(pos) AS (
                                SELECT COALESCE(MAX(position), 0)
                                FROM chat_tools
                                WHERE chat_id = t.chat_id AND turn_id = t.id
                                  AND sub_agent_id IS NULL AND name NOT LIKE 'ticketd %'
                            )
                            SELECT CASE
                                WHEN EXISTS (
                                    SELECT 1 FROM chat_messages m, last_step
                                    WHERE m.chat_id = t.chat_id AND m.turn_id = t.id
                                      AND m.role = 'assistant' AND m.sub_agent_id IS NULL
                                      AND m.position > last_step.pos
                                      AND m.complete = 0
                                ) THEN 0
                                WHEN EXISTS (
                                    SELECT 1 FROM chat_messages m, last_step
                                    WHERE m.chat_id = t.chat_id AND m.turn_id = t.id
                                      AND m.role = 'assistant' AND m.sub_agent_id IS NULL
                                      AND m.position > last_step.pos
                                      AND m.text GLOB '*[!-~]*'
                                ) THEN 1
                                WHEN EXISTS (
                                    SELECT 1 FROM chat_messages m, last_step
                                    WHERE m.chat_id = t.chat_id AND m.turn_id = t.id
                                      AND m.role = 'assistant' AND m.sub_agent_id IS NULL
                                      AND m.position > last_step.pos
                                      AND trim(m.text, char(9, 10, 11, 12, 13, 32)) <> ''
                                ) THEN 2
                                ELSE 0
                            END
                        ) ELSE 0 END
                 FROM chat_turns t
                 WHERE t.id IN (SELECT value FROM json_each(?1))",
            )?;
            let mut rows = statement.query([&turns_json])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let chat_id: String = row.get(1)?;
                let state: ChatTurnState = super::named(row, 2)?;
                let answer_status: i64 = row.get(3)?;
                if answer_status == 2 {
                    unicode_check.push((id.clone(), chat_id.clone()));
                }
                turn_info.insert(id, (chat_id, state, answer_status == 1));
            }
        }
        for (turn_id, chat_id) in unicode_check {
            let answered = has_non_empty_final_words(connection, &chat_id, &turn_id)?;
            if let Some(entry) = turn_info.get_mut(&turn_id) {
                entry.2 = answered;
            }
        }
    }

    let mut out = Vec::with_capacity(pairs.len());
    for (pair_idx, &(chat_id, message_id)) in pairs.iter().enumerate() {
        if !valid_pair[pair_idx] {
            out.push(SettledStatus::Missing);
            continue;
        }
        let Some(&v_idx) = valid_msg_index.get(message_id) else {
            out.push(SettledStatus::Missing);
            continue;
        };
        let resolved = &resolved_msgs[v_idx];
        if let Some(status) = &resolved.no_turn_status {
            out.push(status.clone());
            continue;
        }
        let Some(turn_id) = &resolved.turn_id else {
            out.push(SettledStatus::Missing);
            continue;
        };
        let Some((turn_chat_id, state, answered)) = turn_info.get(turn_id) else {
            return Err(rusqlite::Error::QueryReturnedNoRows.into());
        };
        if turn_chat_id != chat_id {
            return Err(rusqlite::Error::QueryReturnedNoRows.into());
        }
        let status = match *state {
            ChatTurnState::Active => SettledStatus::Waiting {
                handed_over: resolved.handed_over,
            },
            ChatTurnState::Failed | ChatTurnState::Interrupted | ChatTurnState::Unknown => {
                SettledStatus::Unanswered {
                    turn_id: turn_id.clone(),
                    state: *state,
                }
            }
            ChatTurnState::Completed if *answered => SettledStatus::Answered {
                turn_id: turn_id.clone(),
            },
            ChatTurnState::Completed => SettledStatus::Unanswered {
                turn_id: turn_id.clone(),
                state: *state,
            },
        };
        out.push(status);
    }
    Ok(out)
}

/// The answer a completed Turn ended with, under the ID of its last message.
pub(crate) fn final_words(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<Option<(String, String)>, Error> {
    // Words before a later Step were on the way to an answer, not the answer. Records
    // ticketd writes itself are not Steps of the agent.
    let last_step: i64 = connection
        .prepare_cached(
            "SELECT COALESCE(MAX(position), 0) FROM chat_tools
             WHERE chat_id = ?1 AND turn_id = ?2 AND sub_agent_id IS NULL AND name NOT LIKE 'ticketd %'",
        )?
        .query_row([chat_id, turn_id], |row| row.get(0))?;
    let mut statement = connection.prepare_cached(
        "SELECT id, text, complete FROM chat_messages
         WHERE chat_id = ?1 AND turn_id = ?2 AND role = 'assistant' AND sub_agent_id IS NULL AND position > ?3
         ORDER BY position",
    )?;
    let words = statement
        .query_map(params![chat_id, turn_id, last_step], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let text = words
        .iter()
        .map(|(_, text, _)| text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let Some((message_id, ..)) = words.last() else {
        return Ok(None);
    };
    if text.is_empty() || words.iter().any(|(_, _, complete)| !complete) {
        return Ok(None);
    }
    Ok(Some((message_id.clone(), text)))
}

fn settled(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<ChatSettledResult, Error> {
    let found: Option<(String, ChatRole)> = connection
        .prepare_cached("SELECT chat_id, role FROM chat_messages WHERE id = ?1")?
        .query_row([message_id], |row| Ok((row.get(0)?, super::named(row, 1)?)))
        .optional()?;
    if !matches!(&found, Some((owner_chat_id, ChatRole::User)) if owner_chat_id == chat_id) {
        return Err(Error::Chat("saved input is missing".to_owned()));
    }
    let attempts = {
        let mut statement = connection.prepare_cached(
            "SELECT delivery, turn_id, decision FROM chat_submission_attempts
             WHERE message_id = ?1 ORDER BY rowid",
        )?;
        statement
            .query_map([message_id], |row| {
                Ok(AttemptSummary {
                    delivery: super::named(row, 0)?,
                    turn_id: row.get(1)?,
                    decision: row
                        .get::<_, Option<String>>(2)?
                        .map(|_| super::named(row, 2))
                        .transpose()?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let Some(turn_id) = attempts
        .iter()
        .rev()
        .find_map(|attempt| attempt.turn_id.clone())
    else {
        use ChatInputStanding as Standing;
        return Ok(match standing_of(&attempts) {
            // Not sent, or in flight with its evidence still to come.
            Standing::Queued | Standing::Sending | Standing::Delivered => {
                ChatSettledResult::Waiting
            }
            Standing::SetAside => ChatSettledResult::SetAside,
            // Contact was lost: whether it arrived is for the person to decide.
            Standing::AwaitsDecision => ChatSettledResult::Unconfirmed,
        });
    };
    // Whose messages these were is the first turn's; what came of them may be a later one's.
    let asked_in = turn_id;
    let turn_id = continued_turns(connection, std::slice::from_ref(&asked_in))?
        .remove(&asked_in)
        .unwrap_or_else(|| asked_in.clone());
    let state: ChatTurnState = connection
        .prepare_cached("SELECT state FROM chat_turns WHERE id = ?1 AND chat_id = ?2")?
        .query_row([&turn_id, chat_id], |row| super::named(row, 0))?;
    match state {
        ChatTurnState::Active => return Ok(ChatSettledResult::Waiting),
        ChatTurnState::Failed | ChatTurnState::Interrupted | ChatTurnState::Unknown => {
            return Ok(ChatSettledResult::Unanswered { turn_id, state });
        }
        ChatTurnState::Completed => {}
    }
    let Some((message_id, text)) = final_words(connection, chat_id, &turn_id)? else {
        return Ok(ChatSettledResult::Unanswered { turn_id, state });
    };
    let mut statement = connection.prepare_cached(
        "SELECT a.message_id
         FROM chat_messages m
         CROSS JOIN chat_submission_attempts a ON a.message_id = m.id
         WHERE m.chat_id = ?1 AND a.turn_id = ?2
         ORDER BY a.rowid",
    )?;
    let mut seen = BTreeSet::new();
    let inputs = statement
        .query_map([chat_id, &asked_in], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect();
    Ok(ChatSettledResult::Answered {
        turn_id,
        message_id,
        text,
        inputs,
    })
}

#[cfg(test)]
mod turn_chain_tests {
    #![allow(clippy::unwrap_used)] // Assertions that fail fail the test.

    use super::*;

    #[test]
    fn a_turn_that_no_message_started_goes_on_with_the_one_before() {
        use ChatTurnStarter::{Harness, Ticketd, TicketdContinue};
        use ChatTurnState::{Completed, Failed, Interrupted};

        type Turn = (&'static str, Option<ChatTurnStarter>, ChatTurnState);
        let cases: [(&str, &[Turn], &[&str]); 7] = [
            (
                "a message started it",
                &[("2", None, Completed), ("1", None, Completed)],
                &["2"],
            ),
            (
                "Continue after Stop",
                &[
                    ("2", Some(TicketdContinue), Completed),
                    ("1", None, Interrupted),
                ],
                &["2", "1"],
            ),
            (
                "Continue twice, after a limit",
                &[
                    ("3", Some(TicketdContinue), Completed),
                    ("2", Some(TicketdContinue), Failed),
                    ("1", None, Failed),
                ],
                &["3", "2", "1"],
            ),
            (
                "woken after a helper",
                &[("2", Some(Harness), Completed), ("1", None, Completed)],
                &["2", "1"],
            ),
            (
                "woken by ticketd after a failure",
                &[("2", Some(Ticketd), Completed), ("1", None, Failed)],
                &["2", "1"],
            ),
            (
                "nothing starts again after Stop",
                &[("2", Some(Harness), Completed), ("1", None, Interrupted)],
                &["2"],
            ),
            (
                "back to the last turn a message started, no further",
                &[
                    ("3", Some(Harness), Completed),
                    ("2", None, Completed),
                    ("1", None, Completed),
                ],
                &["3", "2"],
            ),
        ];
        for (name, turns, expected) in cases {
            let turns = turns.iter().map(|&(id, origin, state)| {
                Ok(TurnLink {
                    id: id.to_owned(),
                    origin,
                    state,
                })
            });
            assert_eq!(chain(turns).unwrap(), expected, "{name}");
        }
    }
}
