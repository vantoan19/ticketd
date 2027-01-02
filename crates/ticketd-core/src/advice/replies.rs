//! Who a private reply belongs to once a Chat was handed over, and what the person is
//! told about one that is still waiting. A reply the Agent now responsible may not have
//! is withheld: its text is for the person only.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Advice, AdviceState, Stored, one, person_driven, refused, stored};
use crate::{Agent, Error, Workspace};

/// `resumed` for an answer owed to the lead after a resume.
pub(super) const RESUMED: i64 = 1;
/// Asked again, and answered after the lead had replied: owed with or without a handover.
pub(super) const LATE: i64 = 2;
/// Answered after the lead had replied: owed only once a handover touches the question.
pub(super) const AFTER_REPLY: i64 = 3;
/// The person read it while it waited. It is theirs to pass on and is never sent.
const READ: i64 = 4;
/// Answered while the Turn that asked still ran, which has not read it: once that Turn
/// is over, owed only if a handover touches the question.
pub(super) const UNREAD: i64 = 5;

/// Holds while the Turn that asked request `r` runs.
const ASKING: &str = "EXISTS (SELECT 1 FROM chat_turns t
    WHERE t.id = r.lead_turn_id AND t.state = 'active')";

/// Holds for an accepted handover `h` that came after request `r` was asked. A Turn's
/// words stay where they were sent, so this needs no clock.
const HANDED_OVER_SINCE: &str = "h.phase = 'accepted'
    AND COALESCE(h.position,
            (SELECT position FROM chat_messages WHERE id = h.message_id), 0)
        > COALESCE((SELECT position FROM chat_messages WHERE id = r.lead_message_id), 0)";

/// Holds for an advice request `r` that a handover of its Chat is pending for, or was
/// settled after it was asked.
pub(super) fn touched_sql() -> String {
    format!(
        "EXISTS (SELECT 1 FROM chat_handovers h WHERE h.chat_id = r.lead_chat_id
             AND (h.settled_at IS NULL
                  OR (h.phase <> 'accepted' AND h.settled_at >= r.created_at)
                  OR ({HANDED_OVER_SINCE})))"
    )
}

/// A private reply nobody was given yet. Its text is never part of this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingReply {
    pub advice_id: String,
    pub adviser_name: String,
    /// The Agent that asked.
    pub asked_by: String,
    pub standing: ReplyStanding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplyStanding {
    /// A handover is pending, so who gets it isn't settled.
    Held,
    /// It goes with the next message to this Agent.
    NextMessage {
        agent_id: String,
        agent_name: String,
    },
    /// Only the person can read it.
    Withheld { reason: String },
}

pub(super) struct Reply {
    pub(super) asked_by: String,
    /// The asker was responsible for the Chat and it was handed over since.
    pub(super) handed_over: bool,
    pub(super) standing: ReplyStanding,
}

fn exists(connection: &Connection, condition: &str, id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT EXISTS(SELECT 1 FROM advice_requests r WHERE r.id = ?1 AND {condition})"
        ))?
        .query_row([id], |row| row.get(0))?)
}

impl Workspace {
    /// Whether how an answer was saved leaves it owed.
    fn owes(&self, id: &str, resumed: i64) -> Result<bool, Error> {
        Ok(match resumed {
            RESUMED | LATE => true,
            AFTER_REPLY => exists(&self.connection, &touched_sql(), id)?,
            UNREAD => {
                let condition = format!("{} AND NOT {ASKING}", touched_sql());
                exists(&self.connection, &condition, id)?
            }
            _ => false,
        })
    }

    /// The Turn that asked has read the answer, so no later Agent is given it again.
    /// Only a read from the asking Chat while that Turn runs says so.
    pub fn read_advice_as_asker(&mut self, chat_id: &str, advice_id: &str) -> Result<(), Error> {
        self.connection.execute(
            &format!(
                "UPDATE advice_requests AS r SET resumed = 0
                 WHERE r.id = ?1 AND r.lead_chat_id = ?2 AND r.resumed = ?3 AND {ASKING}"
            ),
            params![advice_id, chat_id, UNREAD],
        )?;
        Ok(())
    }

    /// Whether this answer is still to reach somebody.
    pub(super) fn reply_owed(&self, request: &Stored) -> Result<bool, Error> {
        if request.state != "answered" || request.advice.answer.is_none() {
            return Ok(false);
        }
        Ok(self.owes(&request.advice.id, request.resumed)?
            && !self.advice_supplied(&request.advice)?)
    }

    /// Who the reply belongs to now.
    pub(super) fn reply_route(&self, advice: &Advice) -> Result<Reply, Error> {
        // Who was responsible when it was asked is who the next handover took over from.
        let first: Option<(Option<String>, Option<String>)> = self
            .connection
            .prepare_cached(&format!(
                "SELECT h.from_agent_id, h.from_agent_name
                 FROM chat_handovers h JOIN advice_requests r ON r.id = ?1
                 WHERE h.chat_id = r.lead_chat_id AND {HANDED_OVER_SINCE}
                 ORDER BY h.rowid LIMIT 1"
            ))?
            .query_row([&advice.id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let (from_id, from_name) = first.unwrap_or_default();
        let handed_over = from_id.as_deref() == Some(advice.lead_agent_id.as_str());
        let asked_by = match self.reply_agent(&advice.lead_agent_id)? {
            Some(agent) => agent.name,
            None => from_name.unwrap_or_else(|| "an Agent".to_owned()),
        };
        let standing = if self.open_chat_handover(&advice.lead_chat_id)?.is_some() {
            ReplyStanding::Held
        } else if !handed_over {
            ReplyStanding::NextMessage {
                agent_id: advice.lead_agent_id.clone(),
                agent_name: asked_by.clone(),
            }
        } else {
            self.successor_standing(advice)?
        };
        Ok(Reply {
            asked_by,
            handed_over,
            standing,
        })
    }

    fn reply_agent(&self, id: &str) -> Result<Option<Agent>, Error> {
        match self.agent(id) {
            Ok(agent) => Ok(Some(agent)),
            Err(Error::AutomationAgentNotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether whoever is responsible now may have it: only if they could have asked
    /// that adviser themselves. What can't be told withholds it.
    fn successor_standing(&self, advice: &Advice) -> Result<ReplyStanding, Error> {
        let withheld = |reason: String| Ok(ReplyStanding::Withheld { reason });
        let Some(owner) = self.chat_owner(&advice.lead_chat_id)?.agent else {
            return withheld("The Chat's Agent has no list of advisers.".to_owned());
        };
        let next = ReplyStanding::NextMessage {
            agent_id: owner.id.clone(),
            agent_name: owner.name.clone(),
        };
        if owner.id == advice.lead_agent_id {
            return Ok(next);
        }
        let Some(agent) = self.reply_agent(&owner.id)? else {
            return withheld(format!("{} is no longer available.", owner.name));
        };
        let adviser_name = &advice.adviser_name;
        if !agent.advisers.contains(&advice.adviser_id) {
            return withheld(format!("{} may not ask {adviser_name}.", agent.name));
        }
        let Some(adviser) = self.reply_agent(&advice.adviser_id)? else {
            return withheld(format!("{adviser_name} is no longer available."));
        };
        if person_driven(&adviser.runs_with.harness) {
            return withheld(format!("Only you can ask {adviser_name}."));
        }
        if let Some(request) = &advice.discussion_request_id {
            let invited: bool = self
                .connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM agent_requests asked
                     JOIN agent_requests theirs ON theirs.discussion_id = asked.discussion_id
                     WHERE asked.id = ?1 AND theirs.agent_id = ?2)",
                )?
                .query_row([request, &agent.id], |row| row.get(0))?;
            if !invited {
                return withheld(format!(
                    "{} was not invited to the discussion this was asked for.",
                    agent.name
                ));
            }
        }
        Ok(next)
    }

    /// Settle what a view of one request says about its reply, and keep from it what
    /// the Agent reading it may not have. The person reads that with
    /// [`Workspace::read_waiting_reply`].
    pub(super) fn show_reply(&self, advice: &mut Advice, resumed: i64) -> Result<(), Error> {
        advice.with_next_message = false;
        if resumed == 0 || advice.state != AdviceState::Answered || advice.answer.is_none() {
            return Ok(());
        }
        let owed = resumed == READ || self.owes(&advice.id, resumed)?;
        if !owed || self.advice_supplied(advice)? {
            return Ok(());
        }
        let hidden = match self.reply_route(advice)?.standing {
            ReplyStanding::NextMessage { .. } => {
                advice.with_next_message = resumed != READ;
                false
            }
            ReplyStanding::Withheld { .. } => true,
            // The Agent that asked may still be finishing the Turn it asked in.
            ReplyStanding::Held => self.chat(&advice.lead_chat_id)?.active_turn.is_none(),
        };
        if hidden {
            advice.answer = None;
        }
        Ok(())
    }

    /// The private replies of a Chat that nobody was given and the person has not read.
    pub fn chat_waiting_replies(&self, chat_id: &str) -> Result<Vec<WaitingReply>, Error> {
        self.read(|workspace| {
            let mut waiting = Vec::new();
            for request in stored(&workspace.connection, "r.lead_chat_id = ?1", chat_id)? {
                if !workspace.reply_owed(&request)? {
                    continue;
                }
                let reply = workspace.reply_route(&request.advice)?;
                waiting.push(WaitingReply {
                    advice_id: request.advice.id,
                    adviser_name: request.advice.adviser_name,
                    asked_by: reply.asked_by,
                    standing: reply.standing,
                });
            }
            Ok(waiting)
        })
    }

    /// The person reads a reply that waits. From then on it is theirs to pass on.
    pub fn read_waiting_reply(&mut self, chat_id: &str, advice_id: &str) -> Result<String, Error> {
        self.in_immediate_write(|workspace| {
            let request = one(&workspace.connection, advice_id)?;
            if request.advice.lead_chat_id != chat_id
                || !(request.resumed == READ || workspace.reply_owed(&request)?)
            {
                return Err(refused("that reply is not waiting"));
            }
            workspace.connection.execute(
                "UPDATE advice_requests SET resumed = ?2 WHERE id = ?1",
                params![advice_id, READ],
            )?;
            request
                .advice
                .answer
                .ok_or_else(|| refused("that reply is not waiting"))
        })
    }
}
