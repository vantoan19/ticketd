//! What an addressed input carries besides the person's words, which participant's
//! native session answers it, what was supplied to that session, and what the Chat
//! can truthfully say came back.
//!
//! Chat knows participants only as opaque IDs. Who they are and what they may see is
//! decided by whoever builds the [`AddressedInput`]; ordinary Chats have none.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{ChatDelivery, ChatMessage, ChatRole, ChatTurnState, Error, Workspace};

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
    pub participant: String,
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
        self.chat_write(|connection| {
            for section in &input.sections {
                connection.execute(
                    "INSERT OR IGNORE INTO chat_context_receipts
                     (attempt_id, chat_id, participant, native_session_id, section_id, version, kind)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        attempt_id,
                        chat_id,
                        input.participant,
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
        super::read_message(&self.connection, message_id)?
            .map(|message| message.text)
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

fn settled(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<ChatSettledResult, Error> {
    let message: ChatMessage = super::read_message(connection, message_id)?
        .filter(|message| message.role == ChatRole::User)
        .ok_or_else(|| Error::Chat("saved input is missing".to_owned()))?;
    let owns: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE id = ?1 AND chat_id = ?2)",
        [message_id, chat_id],
        |row| row.get(0),
    )?;
    if !owns {
        return Err(Error::Chat("saved input is missing".to_owned()));
    }
    let Some(turn_id) = message
        .attempts
        .iter()
        .rev()
        .find_map(|attempt| attempt.turn_id.clone())
    else {
        use crate::ChatInputStanding as Standing;
        return Ok(match message.standing() {
            // Not sent, or in flight with its evidence still to come.
            Standing::Queued | Standing::Sending | Standing::Delivered => {
                ChatSettledResult::Waiting
            }
            Standing::SetAside => ChatSettledResult::SetAside,
            // Contact was lost: whether it arrived is for the person to decide.
            Standing::AwaitsDecision => ChatSettledResult::Unconfirmed,
        });
    };
    let state: ChatTurnState = connection.query_row(
        "SELECT state FROM chat_turns WHERE id = ?1 AND chat_id = ?2",
        [&turn_id, chat_id],
        |row| super::named(row, 0),
    )?;
    match state {
        ChatTurnState::Active => return Ok(ChatSettledResult::Waiting),
        ChatTurnState::Failed | ChatTurnState::Interrupted | ChatTurnState::Unknown => {
            return Ok(ChatSettledResult::Unanswered { turn_id, state });
        }
        ChatTurnState::Completed => {}
    }
    // Words before a later Step were on the way to an answer, not the answer. Records
    // ticketd writes itself are not Steps of the agent.
    let last_step: i64 = connection.query_row(
        "SELECT COALESCE(MAX(position), 0) FROM chat_tools
         WHERE turn_id = ?1 AND sub_agent_id IS NULL AND name NOT LIKE 'ticketd %'",
        [&turn_id],
        |row| row.get(0),
    )?;
    let mut statement = connection.prepare(
        "SELECT id, text, complete FROM chat_messages
         WHERE turn_id = ?1 AND role = 'assistant' AND sub_agent_id IS NULL AND position > ?2
         ORDER BY position",
    )?;
    let words = statement
        .query_map(params![turn_id, last_step], |row| {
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
        return Ok(ChatSettledResult::Unanswered { turn_id, state });
    };
    if text.is_empty() || words.iter().any(|(_, _, complete)| !complete) {
        return Ok(ChatSettledResult::Unanswered { turn_id, state });
    }
    let message_id = message_id.clone();
    let mut statement = connection.prepare(
        "SELECT message_id FROM chat_submission_attempts WHERE turn_id = ?1 ORDER BY rowid",
    )?;
    let mut seen = BTreeSet::new();
    let inputs = statement
        .query_map([&turn_id], |row| row.get::<_, String>(0))?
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
