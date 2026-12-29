//! Advice: a lead Agent asks an Agent on its allowed list a question, one level deep, in
//! a Chat of the adviser's own. The lead stays responsible for the answer.
//!
//! The record here is the request and its attempts. What the adviser said is read from
//! committed Chat facts, only for the attempt that is current. Nothing here runs a
//! Harness: the desktop asks what is to be sent ([`Workspace::dispatch_advice`]) and
//! what came of it ([`Workspace::settle_advice`]). Times are passed in, so the caller
//! owns the clock.

use std::fmt::Write;

use crate::chats::addressing::{ParticipantKey, quoted};
use crate::participation::{profile_section, saved_input};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::harnesses::{HARNESS_DESCRIPTORS, UnattendedSupport, find_descriptor};
use crate::{
    AddressedInput, Addressing, Agent, AgentHarness, ChatSettledResult, ChatTurnState,
    ContextSection, ContextSectionKind, Error, NewChat, SessionModel, Workspace,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "advice.create",
        requires: &[
            "chats.addressed_input",
            "agent-advisers",
            "agent-home-chats",
            "participation.resume",
        ],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS advice_requests (
                   id TEXT NOT NULL PRIMARY KEY, lead_chat_id TEXT NOT NULL,
                   lead_message_id TEXT NOT NULL, lead_turn_id TEXT NOT NULL,
                   lead_agent_id TEXT NOT NULL, adviser_id TEXT NOT NULL,
                   adviser_name TEXT NOT NULL, question TEXT NOT NULL, excerpts TEXT NOT NULL,
                   state TEXT NOT NULL, attempt INTEGER NOT NULL DEFAULT 1, answer TEXT,
                   resumed INTEGER NOT NULL DEFAULT 0, generation TEXT NOT NULL,
                   discussion_request_id TEXT,
                   created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
                 CREATE INDEX IF NOT EXISTS advice_requests_lead
                   ON advice_requests(lead_chat_id);
                 CREATE TABLE IF NOT EXISTS advice_attempts (
                   request_id TEXT NOT NULL, number INTEGER NOT NULL, chat_id TEXT NOT NULL,
                   command_id TEXT NOT NULL, deadline_ms INTEGER NOT NULL,
                   PRIMARY KEY (request_id, number));
                 CREATE INDEX IF NOT EXISTS advice_attempts_chat ON advice_attempts(chat_id);",
            )?;
            Ok(())
        },
        tables: &[
            Table::omitted(
                "advice_requests",
                "device-local private exchange between Agents",
                Unchanged,
            ),
            Table::omitted(
                "advice_attempts",
                "device-local Chats and deadlines of advice attempts",
                Unchanged,
            ),
        ],
    }],
};

/// How long one attempt may take before the lead is told there is a gap.
pub const ADVICE_TIMEOUT_MS: i64 = 10 * 60 * 1000;
const QUESTION_CHARS: usize = 8_000;

/// What a lead asks. Only the question is taken from it: the source material comes from
/// what the person approved for the lead's own request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAdvice {
    /// Repeating a request with this ID returns it.
    pub request_id: String,
    /// The Chat the lead is answering in now.
    pub lead_chat_id: String,
    /// The adviser's ID or handle.
    pub adviser: String,
    pub question: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdviceState {
    /// Saved; not yet handed to the adviser.
    Waiting,
    Asking,
    Answered,
    /// No answer in time. It can be retried.
    TimedOut,
    /// The adviser ended without a final answer. It can be retried.
    Failed,
    /// Stopped with the lead's request.
    Cancelled,
    /// The desktop quit first. It waits for the person to resume.
    Interrupted,
}

impl AdviceState {
    fn stored(self) -> &'static str {
        match self {
            Self::Waiting | Self::Asking => "open",
            Self::Answered => "answered",
            Self::TimedOut => "timed_out",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    pub id: String,
    pub lead_chat_id: String,
    /// The lead's input this advice was asked for.
    pub lead_message_id: String,
    /// The discussion request the lead was answering, if it came from one.
    pub discussion_request_id: Option<String>,
    pub lead_agent_id: String,
    pub adviser_id: String,
    pub adviser_name: String,
    pub question: String,
    /// The adviser's Chat for the current attempt, where the exchange can be read.
    pub chat_id: Option<String>,
    pub attempt: u32,
    pub state: AdviceState,
    pub answer: Option<String>,
    /// It was stopped, and the adviser's Turn has not been seen to end.
    pub stop_unconfirmed: bool,
    /// The answer came after the lead had replied and goes with the next message.
    pub with_next_message: bool,
}

/// One saved attempt the desktop still has to send, exactly once, as `command_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdviceDispatch {
    pub advice_id: String,
    pub chat_id: String,
    pub command_id: String,
    pub question: String,
}

/// A lead's question to save in its Chat again, as `command_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadInput {
    pub command_id: String,
    pub text: String,
}

struct Stored {
    advice: Advice,
    lead_turn_id: String,
    excerpts: String,
    /// The answer is still owed to the lead: after a resume, or (`late`) because it
    /// was asked for again and came after the lead had replied.
    resumed: bool,
    late: bool,
    generation: String,
    command_id: Option<String>,
    deadline_ms: i64,
    state: String,
}

/// `resumed` for an answer that came after the lead had replied.
const LATE: i64 = 2;

const SELECT: &str = "SELECT r.id, r.lead_chat_id, r.lead_message_id, r.lead_agent_id,
        r.adviser_id, r.adviser_name, r.question, r.attempt, r.answer, r.lead_turn_id,
        r.excerpts, r.resumed, r.generation, r.state, a.chat_id, a.command_id, a.deadline_ms,
        r.discussion_request_id
     FROM advice_requests r
     LEFT JOIN advice_attempts a ON a.request_id = r.id AND a.number = r.attempt";

fn stored_row(row: &Row<'_>) -> rusqlite::Result<Stored> {
    Ok(Stored {
        advice: Advice {
            id: row.get(0)?,
            lead_chat_id: row.get(1)?,
            lead_message_id: row.get(2)?,
            lead_agent_id: row.get(3)?,
            adviser_id: row.get(4)?,
            adviser_name: row.get(5)?,
            question: row.get(6)?,
            attempt: row.get(7)?,
            answer: row.get(8)?,
            chat_id: row.get(14)?,
            discussion_request_id: row.get(17)?,
            // Both are worked out by `view`.
            state: AdviceState::Waiting,
            stop_unconfirmed: false,
            with_next_message: false,
        },
        lead_turn_id: row.get(9)?,
        excerpts: row.get(10)?,
        resumed: row.get::<_, i64>(11)? > 0,
        late: row.get::<_, i64>(11)? == LATE,
        generation: row.get(12)?,
        state: row.get(13)?,
        command_id: row.get(15)?,
        deadline_ms: row.get::<_, Option<i64>>(16)?.unwrap_or_default(),
    })
}

fn stored(connection: &Connection, filter: &str, value: &str) -> Result<Vec<Stored>, Error> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE {filter} ORDER BY r.rowid"))?;
    Ok(statement
        .query_map([value], stored_row)?
        .collect::<Result<_, _>>()?)
}

fn one(connection: &Connection, id: &str) -> Result<Stored, Error> {
    stored(connection, "r.id = ?1", id)?
        .pop()
        .ok_or_else(|| Error::Advice("that request for advice is unknown".into()))
}

fn refused(reason: impl Into<String>) -> Error {
    Error::Advice(reason.into())
}

/// Whether the Chat app only takes messages the person sends (ADR 0025).
fn person_driven(harness: &AgentHarness) -> bool {
    find_descriptor(HARNESS_DESCRIPTORS, harness.as_str()).is_none_or(|descriptor| {
        matches!(descriptor.unattended, UnattendedSupport::Unsupported { .. })
    })
}

fn direct_question(adviser: &Agent) -> String {
    format!(
        "{} runs with a Chat app that only takes messages you send. Nothing was sent: offer the \
         person a direct question to @{} instead.",
        adviser.name, adviser.handle
    )
}

impl Workspace {
    /// The Agent that answers in this Chat: the addressed participant, or the Agent whose
    /// Home it is.
    fn lead_of(&self, chat_id: &str) -> Result<Option<String>, Error> {
        if let Some(participant) = self.chat_participant(chat_id)? {
            return Ok(Some(
                ParticipantKey::parse(&participant).agent_id.to_owned(),
            ));
        }
        self.home_chat_agent(chat_id)
    }

    /// The advice whose adviser answers in this Chat, if it is an advice Chat.
    fn advice_of_chat(&self, chat_id: &str) -> Result<Option<Stored>, Error> {
        Ok(stored(
            &self.connection,
            "r.id = (SELECT request_id FROM advice_attempts WHERE chat_id = ?1)",
            chat_id,
        )?
        .pop())
    }

    /// Save a lead's question for one of its allowed advisers. Accepted only while the
    /// lead is answering in that Chat. Nothing is sent here.
    pub fn request_advice(&mut self, request: NewAdvice) -> Result<Advice, Error> {
        let question = request.question.trim().to_owned();
        if question.is_empty() || question.chars().count() > QUESTION_CHARS {
            return Err(refused(format!(
                "a question is 1 to {QUESTION_CHARS} characters"
            )));
        }
        self.in_immediate_write(|workspace| {
            let adviser = workspace.find_agent(&request.adviser)?;
            if let Some(known) =
                stored(&workspace.connection, "r.id = ?1", &request.request_id)?.pop()
            {
                if known.advice.lead_chat_id != request.lead_chat_id
                    || known.advice.adviser_id != adviser.id
                    || known.advice.question != question
                {
                    return Err(Error::RequestConflict(request.request_id.clone()));
                }
                return workspace.advice_view(known);
            }
            let unattended: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM chats
                 WHERE id = ?1 AND automation_run_id IS NOT NULL)",
                [&request.lead_chat_id],
                |row| row.get(0),
            )?;
            if unattended {
                return Err(refused("an Automation run cannot ask for advice"));
            }
            if workspace.advice_of_chat(&request.lead_chat_id)?.is_some() {
                return Err(refused(
                    "an Agent that was asked for advice cannot ask another. Answer yourself.",
                ));
            }
            let lead = match workspace.lead_of(&request.lead_chat_id)? {
                Some(lead) => workspace.agent(&lead)?,
                None => return Err(refused("this Chat is not answered by a saved Agent")),
            };
            if !lead.advisers.contains(&adviser.id) {
                return Err(refused(format!(
                    "{} is not on {}'s list of advisers",
                    adviser.name, lead.name
                )));
            }
            if person_driven(&adviser.runs_with.harness) {
                return Err(refused(direct_question(&adviser)));
            }
            let Some(turn) = workspace.chat(&request.lead_chat_id)?.active_turn else {
                return Err(refused("advice can be asked only while you are answering"));
            };
            // The harness's acknowledgment may not be recorded yet: then the Chat's latest
            // unmatched submission is the one being answered.
            let message_id: Option<String> = workspace
                .connection
                .query_row(
                    "SELECT a.message_id FROM chat_submission_attempts a
                     JOIN chat_messages m ON m.id = a.message_id
                     WHERE m.chat_id = ?1 AND (a.turn_id = ?2 OR a.turn_id IS NULL)
                     ORDER BY a.turn_id IS NULL,
                       CASE WHEN a.turn_id IS NULL THEN -a.rowid ELSE a.rowid END
                     LIMIT 1",
                    [&request.lead_chat_id, &turn.id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(message_id) = message_id else {
                return Err(refused("advice can be asked only while you are answering"));
            };
            let generation = crate::chats::journal::workspace_generation(&workspace.connection)?;
            let (discussion_request, excerpts) =
                workspace.approved_excerpts(&request.lead_chat_id, &message_id)?;
            workspace.connection.execute(
                "INSERT INTO advice_requests (id, lead_chat_id, lead_message_id, lead_turn_id,
                   lead_agent_id, adviser_id, adviser_name, question, excerpts, state, generation,
                   discussion_request_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'open', ?10, ?11)",
                params![
                    request.request_id,
                    request.lead_chat_id,
                    message_id,
                    turn.id,
                    lead.id,
                    adviser.id,
                    adviser.name,
                    question,
                    serde_json::to_string(&excerpts)?,
                    generation,
                    discussion_request,
                ],
            )?;
            let known = one(&workspace.connection, &request.request_id)?;
            workspace.advice_view(known)
        })
    }

    pub fn advice(&self, id: &str) -> Result<Advice, Error> {
        self.read(|workspace| workspace.advice_view(one(&workspace.connection, id)?))
    }

    /// What this Chat's lead asked for, oldest first.
    pub fn advice_asked_in(&self, lead_chat_id: &str) -> Result<Vec<Advice>, Error> {
        self.read(|workspace| {
            stored(&workspace.connection, "r.lead_chat_id = ?1", lead_chat_id)?
                .into_iter()
                .map(|request| workspace.advice_view(request))
                .collect()
        })
    }

    /// The lead's Chat an adviser's Chat belongs to, so the way back to the source can
    /// be found from the exchange.
    pub fn advice_lead_chat(&self, chat_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .advice_of_chat(chat_id)?
            .map(|request| request.advice.lead_chat_id))
    }

    /// Whether any request still waits for a tick to send or settle it.
    pub fn advice_outstanding(&self) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM advice_requests WHERE state = 'open')",
            [],
            |row| row.get(0),
        )?)
    }

    fn advice_view(&self, request: Stored) -> Result<Advice, Error> {
        let mut advice = request.advice;
        let sent = match &request.command_id {
            Some(command) => saved_input(&self.connection, command)?,
            None => None,
        };
        advice.state = match request.state.as_str() {
            "open" if sent.is_some() => AdviceState::Asking,
            "open" => AdviceState::Waiting,
            "answered" => AdviceState::Answered,
            "timed_out" => AdviceState::TimedOut,
            "failed" => AdviceState::Failed,
            "cancelled" => AdviceState::Cancelled,
            "interrupted" => AdviceState::Interrupted,
            other => return Err(refused(format!("unknown advice state {other:?}"))),
        };
        if let (Some(chat_id), Some(message), None) = (&advice.chat_id, &sent, &advice.answer) {
            advice.stop_unconfirmed =
                matches!(advice.state, AdviceState::Cancelled | AdviceState::TimedOut)
                    && match self.chat_settled_result(chat_id, message) {
                        Ok(ChatSettledResult::Unconfirmed) => true,
                        Ok(ChatSettledResult::Unanswered { state, .. }) => {
                            state == ChatTurnState::Unknown
                        }
                        Ok(ChatSettledResult::Waiting) => self.chat(chat_id)?.active_turn.is_some(),
                        Ok(_) | Err(Error::Chat(_)) => false,
                        Err(error) => return Err(error),
                    };
        }
        advice.with_next_message = request.late && !self.advice_supplied(&advice)?;
        Ok(advice)
    }

    /// Whether the lead was already handed this answer with one of its inputs.
    fn advice_supplied(&self, advice: &Advice) -> Result<bool, Error> {
        let section_id = format!("advice:{}", advice.id);
        Ok(self
            .connection
            .prepare_cached(
                "SELECT EXISTS(
                     SELECT 1
                     FROM chat_context_receipts r
                     JOIN chat_submission_attempts a ON a.id = r.attempt_id
                     WHERE r.chat_id = ?1
                       AND r.section_id = ?2
                       AND a.delivery NOT IN ('not_delivered', 'rejected')
                 )",
            )?
            .query_row(params![advice.lead_chat_id, section_id], |row| row.get(0))?)
    }

    fn set_advice_state(&self, id: &str, state: AdviceState) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE advice_requests SET state = ?2 WHERE id = ?1",
            params![id, state.stored()],
        )?;
        Ok(())
    }

    /// Give every open request that has none an attempt, with its own Chat and deadline,
    /// and return the attempts whose question is not yet saved as that Chat's input.
    /// Permission and the adviser's Chat app are checked again.
    pub fn dispatch_advice(
        &mut self,
        now_ms: i64,
        timeout_ms: i64,
    ) -> Result<Vec<AdviceDispatch>, Error> {
        self.in_immediate_write(|workspace| {
            let generation = crate::chats::journal::workspace_generation(&workspace.connection)?;
            let mut pending = Vec::new();
            for request in stored(&workspace.connection, "r.state = ?1", "open")? {
                let id = request.advice.id.clone();
                // A restore leaves requests behind without the authority to send.
                if request.generation != generation {
                    workspace.set_advice_state(&id, AdviceState::Cancelled)?;
                    continue;
                }
                let (chat_id, command_id) = match (request.advice.chat_id, request.command_id) {
                    (Some(chat), Some(command)) => {
                        if saved_input(&workspace.connection, &command)?.is_some() {
                            continue;
                        }
                        (chat, command)
                    }
                    _ => {
                        let found = |id: &str| match workspace.agent(id) {
                            Ok(agent) => Ok(Some(agent)),
                            Err(Error::AutomationAgentNotFound(_)) => Ok(None),
                            Err(error) => Err(error),
                        };
                        let lead = found(&request.advice.lead_agent_id)?;
                        let adviser = found(&request.advice.adviser_id)?;
                        let (Some(lead), Some(adviser)) = (lead, adviser) else {
                            workspace.set_advice_state(&id, AdviceState::Failed)?;
                            continue;
                        };
                        if !lead.advisers.contains(&adviser.id)
                            || person_driven(&adviser.runs_with.harness)
                        {
                            workspace.set_advice_state(&id, AdviceState::Failed)?;
                            continue;
                        }
                        let lead_chat = workspace.chat(&request.advice.lead_chat_id)?;
                        let chat = crate::chats::create_chat_in(
                            &workspace.connection,
                            None,
                            NewChat {
                                title: Some(format!("Advice from {}", adviser.name)),
                                harness: adviser.runs_with.harness.as_str().to_owned(),
                                execution_folder: lead_chat.execution_folder,
                                folder_managed: false,
                                links: lead_chat.links,
                            },
                        )?;
                        let command = Uuid::new_v4().to_string();
                        workspace.connection.execute(
                            "INSERT INTO advice_attempts
                             (request_id, number, chat_id, command_id, deadline_ms)
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![
                                id,
                                request.advice.attempt,
                                chat.id,
                                command,
                                now_ms.saturating_add(timeout_ms)
                            ],
                        )?;
                        (chat.id, command)
                    }
                };
                pending.push(AdviceDispatch {
                    advice_id: id,
                    chat_id,
                    command_id,
                    question: request.advice.question,
                });
            }
            Ok(pending)
        })
    }

    /// The final answer of the current attempt, if Chat facts establish one. `Ok(None)`
    /// while it may still come; `Ok(Some(None))` when it never will.
    fn advice_answer(&self, request: &Stored) -> Result<Option<Option<String>>, Error> {
        let (Some(chat_id), Some(command)) = (&request.advice.chat_id, &request.command_id) else {
            return Ok(None);
        };
        let Some(message) = saved_input(&self.connection, command)? else {
            return Ok(None);
        };
        Ok(match self.chat_settled_result(chat_id, &message) {
            Ok(ChatSettledResult::Answered { text, .. }) => Some(Some(text)),
            Ok(ChatSettledResult::Unanswered { .. } | ChatSettledResult::SetAside)
            | Err(Error::Chat(_)) => Some(None),
            Ok(ChatSettledResult::Waiting | ChatSettledResult::Unconfirmed) => None,
            Err(error) => return Err(error),
        })
    }

    fn save_advice_answer(&self, id: &str, answer: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE advice_requests SET state = 'answered', answer = ?2,
               resumed = CASE WHEN attempt > 1 AND EXISTS(SELECT 1 FROM chat_turns
                 WHERE id = lead_turn_id AND state = 'completed') THEN ?3 ELSE resumed END
             WHERE id = ?1",
            params![id, answer, LATE],
        )?;
        Ok(())
    }

    /// Record what came of each open request: an answer, a failure, a timeout, or the end
    /// of the lead's own Turn without one. Returns the adviser Chats to stop.
    pub fn settle_advice(&mut self, now_ms: i64) -> Result<Vec<String>, Error> {
        self.in_immediate_write(|workspace| {
            let mut stop = Vec::new();
            for request in stored(&workspace.connection, "r.state = ?1", "open")? {
                let id = &request.advice.id;
                let lead_stopped: bool = workspace.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_turns
                     WHERE id = ?1 AND state IN ('failed', 'interrupted'))",
                    [&request.lead_turn_id],
                    |row| row.get(0),
                )?;
                if lead_stopped && request.advice.attempt == 1 {
                    workspace.set_advice_state(id, AdviceState::Cancelled)?;
                    stop.extend(request.advice.chat_id.clone());
                    continue;
                }
                match workspace.advice_answer(&request)? {
                    Some(Some(answer)) => workspace.save_advice_answer(id, &answer)?,
                    Some(None) => workspace.set_advice_state(id, AdviceState::Failed)?,
                    None if request.advice.chat_id.is_some() && now_ms >= request.deadline_ms => {
                        workspace.set_advice_state(id, AdviceState::TimedOut)?;
                        stop.extend(request.advice.chat_id.clone());
                    }
                    None => {}
                }
            }
            Ok(stop)
        })
    }

    /// Ask again, as a new attempt. Only the new one can supply the advice.
    pub fn retry_advice(&mut self, id: &str) -> Result<Advice, Error> {
        self.in_immediate_write(|workspace| {
            let request = one(&workspace.connection, id)?;
            if !matches!(request.state.as_str(), "timed_out" | "failed") {
                return Err(refused(
                    "only advice that timed out or failed can be retried",
                ));
            }
            workspace.connection.execute(
                "UPDATE advice_requests SET state = 'open', attempt = attempt + 1 WHERE id = ?1",
                [id],
            )?;
            let request = one(&workspace.connection, id)?;
            workspace.advice_view(request)
        })
    }

    /// Cancel what is not answered yet for a lead's Chat, or for one of its inputs.
    pub(crate) fn withdraw_advice(
        &self,
        lead_chat_id: &str,
        lead_message_id: Option<&str>,
    ) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE advice_requests SET resumed = 0,
               state = CASE state WHEN 'answered' THEN state ELSE 'cancelled' END
             WHERE lead_chat_id = ?1 AND (?2 IS NULL OR lead_message_id = ?2)",
            params![lead_chat_id, lead_message_id],
        )?;
        Ok(())
    }

    /// The adviser Chats of a lead that still run something nobody is waiting for.
    pub fn abandoned_advice_chats(&self, lead_chat_id: &str) -> Result<Vec<String>, Error> {
        self.read(|workspace| {
            let mut chats = Vec::new();
            for request in stored(&workspace.connection, "r.lead_chat_id = ?1", lead_chat_id)? {
                if matches!(request.state.as_str(), "cancelled" | "timed_out")
                    && let Some(chat) = request.advice.chat_id
                    && workspace.chat(&chat)?.active_turn.is_some()
                {
                    chats.push(chat);
                }
            }
            Ok(chats)
        })
    }

    /// Withdraw everything outstanding for a lead's Chat before anything is stopped.
    /// Answers already given stay. Returns the adviser Chats to stop.
    pub fn cancel_advice(&mut self, lead_chat_id: &str) -> Result<Vec<String>, Error> {
        let open = "r.lead_chat_id = ?1 AND r.state = 'open'";
        if stored(&self.connection, open, lead_chat_id)?.is_empty() {
            // Most Chats asked for nothing, and their Stop must not wait for a write.
            return self.abandoned_advice_chats(lead_chat_id);
        }
        self.in_immediate_write(|workspace| {
            workspace.withdraw_advice(lead_chat_id, None)?;
            workspace.abandoned_advice_chats(lead_chat_id)
        })
    }

    /// The desktop is quitting, or started after it did: keep the answers that arrived,
    /// mark the rest interrupted and pause both Chats' queues.
    pub fn interrupt_advice(&mut self) -> Result<(), Error> {
        let chats = self.in_immediate_write(|workspace| {
            let mut chats = Vec::new();
            for request in stored(&workspace.connection, "r.state = ?1", "open")? {
                let id = request.advice.id.clone();
                match workspace.advice_answer(&request)? {
                    Some(Some(answer)) => workspace.save_advice_answer(&id, &answer)?,
                    _ => workspace.set_advice_state(&id, AdviceState::Interrupted)?,
                }
                chats.push(request.advice.lead_chat_id);
                chats.extend(request.advice.chat_id);
            }
            Ok(chats)
        })?;
        for chat in chats {
            self.set_chat_queue_paused(&chat, true)?;
        }
        Ok(())
    }

    /// The person resumes a lead's Chat. An answer that arrived is supplied with the next
    /// input, once; an unanswered question is asked again as a new attempt. Returns the
    /// lead's open requests from discussions to save again, so their answers can be
    /// published.
    pub fn resume_advice(&mut self, lead_chat_id: &str) -> Result<Vec<LeadInput>, Error> {
        self.in_immediate_write(|workspace| {
            // A lead that is still answering is not asked again.
            if workspace.chat(lead_chat_id)?.active_turn.is_some() {
                return Ok(Vec::new());
            }
            let mut resumed = std::collections::BTreeSet::new();
            // Requests that asked for no advice are sent again too.
            resumed.extend(workspace.interrupted_request_inputs(lead_chat_id)?);
            for request in stored(&workspace.connection, "r.lead_chat_id = ?1", lead_chat_id)? {
                let id = &request.advice.id;
                let lead_answered = matches!(
                    workspace.chat_settled_result(lead_chat_id, &request.advice.lead_message_id)?,
                    ChatSettledResult::Answered { .. }
                );
                match request.state.as_str() {
                    "interrupted" => match workspace.advice_answer(&request)? {
                        Some(Some(answer)) => workspace.save_advice_answer(id, &answer)?,
                        _ => {
                            workspace.connection.execute(
                                "UPDATE advice_requests SET state = 'open', attempt = attempt + 1
                                 WHERE id = ?1",
                                [id],
                            )?;
                        }
                    },
                    "answered" if !lead_answered && !request.resumed => {}
                    _ => continue,
                }
                workspace.mark_resumed(id)?;
                resumed.insert(request.advice.lead_message_id);
            }
            // An earlier resume that never reached the Chat goes out under its own ID, so
            // it cannot be sent twice.
            let mut inputs: Vec<LeadInput> = workspace
                .unsent_resumes(lead_chat_id)?
                .into_iter()
                .map(|(command_id, text)| LeadInput { command_id, text })
                .collect();
            for message in resumed {
                if let Some((command_id, text)) =
                    workspace.rearm_agent_request(lead_chat_id, &message)?
                {
                    inputs.push(LeadInput { command_id, text });
                }
            }
            Ok(inputs)
        })
    }

    fn mark_resumed(&self, id: &str) -> Result<(), Error> {
        self.connection
            .execute("UPDATE advice_requests SET resumed = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The host's question about an input in an adviser's Chat; `None` for any other
    /// Chat. The adviser gets its own defaults and the approved excerpts only.
    pub fn address_advice_input(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Option<Addressing>, Error> {
        self.read(|workspace| {
            let Some(request) = workspace.advice_of_chat(chat_id)? else {
                return Ok(None);
            };
            let current = request.advice.chat_id.as_deref() == Some(chat_id);
            let own: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM request_outcomes r
                 JOIN advice_attempts a ON a.command_id = r.id
                 WHERE a.chat_id = ?1 AND r.outcome = json_quote(?2))",
                [chat_id, message_id],
                |row| row.get(0),
            )?;
            if own && (!current || request.state != "open") {
                return Ok(Some(Addressing::Held {
                    reason: "this request for advice is no longer waiting".into(),
                }));
            }
            let adviser = match workspace.agent(&request.advice.adviser_id) {
                Ok(adviser) => adviser,
                Err(Error::AutomationAgentNotFound(_)) => {
                    return Ok(Some(Addressing::Held {
                        reason: "the Agent is no longer available".into(),
                    }));
                }
                Err(error) => return Err(error),
            };
            if own && person_driven(&adviser.runs_with.harness) {
                return Ok(Some(Addressing::Held {
                    reason: direct_question(&adviser),
                }));
            }
            let opening = format!(
                "You are {}. Another Agent asked you for advice. Answer its question; it stays \
                 responsible for what is published, and you cannot ask anyone else.",
                adviser.name
            );
            let mut sections = vec![profile_section(&adviser, opening)];
            // The adviser recalls its own memories, in the scope of the lead's work.
            let lead_chat = &request.advice.lead_chat_id;
            let project = match workspace.chat_discussion(lead_chat)? {
                Some(discussion) => workspace.discussion_project(&discussion)?,
                None => workspace
                    .resolve_chat_project(lead_chat)?
                    .map(|project| project.id),
            };
            sections.extend(workspace.memory_sections(
                &adviser.id,
                project.as_deref(),
                adviser.runs_with.harness.as_str(),
                &request.advice.question,
                None,
            )?);
            sections.extend(serde_json::from_str::<Vec<ContextSection>>(
                &request.excerpts,
            )?);
            let retire_session = workspace.session_holds_withdrawn_memory(
                chat_id,
                &adviser.id,
                project.as_deref(),
                &[],
            )?;
            Ok(Some(Addressing::Addressed(AddressedInput {
                participant: adviser.id,
                sections,
                retire_session,
                model: SessionModel::Own(adviser.runs_with.model),
            })))
        })
    }

    /// What a lead is told about its advisers, in the Chat it is answering in.
    pub(crate) fn adviser_guide(
        &self,
        chat_id: &str,
        lead: &Agent,
    ) -> Result<Option<String>, Error> {
        if lead.advisers.is_empty() {
            return Ok(None);
        }
        let ids_json = serde_json::to_string(&lead.advisers)?;
        let rows = {
            let mut statement = self.connection.prepare_cached(
                "SELECT id, name, handle, COALESCE(chat_harness, harness)
                 FROM automation_agents
                 WHERE id IN (SELECT value FROM json_each(?1)) AND trashed = 0
                 ORDER BY name COLLATE NOCASE, id",
            )?;
            statement
                .query_map([&ids_json], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        let derived = if rows.iter().any(|(_, _, handle, _)| handle.is_empty()) {
            Some(crate::agents::handles(&self.connection)?)
        } else {
            None
        };
        let mut askable: Vec<(String, String)> = Vec::new();
        let mut direct: Vec<String> = Vec::new();
        for (id, name, handle, harness_key) in rows {
            let handle = if handle.is_empty() {
                derived
                    .as_ref()
                    .and_then(|handles| handles.get(&id))
                    .cloned()
                    .unwrap_or_default()
            } else {
                handle
            };
            let harness = crate::agents::parse_harness(harness_key)?;
            if person_driven(&harness) {
                direct.push(handle);
            } else {
                askable.push((handle, name));
            }
        }
        let mut text = String::new();
        if !askable.is_empty() {
            let names: Vec<String> = askable
                .iter()
                .map(|(handle, name)| format!("@{handle} ({name})"))
                .collect();
            // Writing to a String cannot fail.
            let _ = write!(
                text,
                "You may ask these Agents for advice: {}. Run `ticketd advice ask @handle --chat \
                 {chat_id} --question \"…\"`, then `ticketd advice wait <id>`. Send only the \
                 question; ticketd adds the approved excerpts. You stay responsible for the \
                 answer. If no advice comes, say what is missing.",
                names.join(", ")
            );
        }
        for handle in direct {
            let _ = write!(
                text,
                "\nDo not ask @{handle} yourself. If its view would help, offer the person a \
                 direct question to @{handle}.",
            );
        }
        Ok((!text.is_empty()).then(|| text.trim().to_owned()))
    }

    /// Add a lead's advisers, and saved advice that is being reused after a resume, to
    /// what an addressed input carries.
    pub fn extend_lead_addressing(
        &self,
        chat_id: &str,
        base: Addressing,
    ) -> Result<Addressing, Error> {
        let Addressing::Addressed(mut address) = base else {
            return Ok(base);
        };
        self.read(|workspace| {
            let lead = workspace.agent(ParticipantKey::parse(&address.participant).agent_id)?;
            // An input without its recipient's defaults is a Home Chat's, whose defaults
            // carry the advisers. Adding a defaults section here would replace them.
            let carries_defaults = address
                .sections
                .iter()
                .any(|section| section.kind == ContextSectionKind::AgentDefaults);
            if carries_defaults && let Some(guide) = workspace.adviser_guide(chat_id, &lead)? {
                address.sections.push(ContextSection::new(
                    format!("agent:{}:advisers", lead.id),
                    ContextSectionKind::AgentDefaults,
                    guide,
                ));
            }
            let resumed = {
                let mut statement = workspace.connection.prepare_cached(&format!(
                    "{SELECT} WHERE r.lead_chat_id = ?1 AND r.resumed > 0 AND r.lead_agent_id = ?2 ORDER BY r.rowid"
                ))?;
                statement
                    .query_map(params![chat_id, lead.id], stored_row)?
                    .collect::<Result<Vec<_>, _>>()?
            };
            for request in resumed {
                let id = format!("advice:{}", request.advice.id);
                if workspace.advice_supplied(&request.advice)? {
                    continue;
                }
                let (name, asked) = (&request.advice.adviser_name, &request.advice.id);
                if let Some(answer) = &request.advice.answer {
                    let when = if request.late {
                        format!("Advice from {name} that arrived after you had replied")
                    } else {
                        format!("Advice {name} gave before the interruption")
                    };
                    address.sections.push(ContextSection::new(
                        id,
                        ContextSectionKind::TaskContext,
                        format!("{when}:\n{}", quoted(answer)),
                    ));
                } else if request.state == "open" {
                    address.sections.push(ContextSection::new(
                        format!("{id}:pending"),
                        ContextSectionKind::TaskContext,
                        format!(
                            "{name} was asked again after the interruption: `ticketd advice wait \
                             {asked}`."
                        ),
                    ));
                }
            }
            Ok(Addressing::Addressed(address))
        })
    }
}
