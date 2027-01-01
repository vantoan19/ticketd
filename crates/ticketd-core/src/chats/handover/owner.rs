//! Who answers words that name nobody, and whether a Chat may be handed to another Agent.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{HandoverTo, kinds::Taker, open};
use crate::chats::{background_tasks, read_chat};
use crate::today::{planning_agent, planning_chat};
use crate::{Chat, ChatAgentInput, Error, Workspace};

/// Said of a Chat a run that has ended still owns: replying in it takes it over.
pub(super) const AUTOMATIONS_CHAT: &str =
    "This Chat belongs to an Automation. Reply in it to take it over, then hand it off.";

/// Who the Chat shows as responsible. It is not always who is running right now: a
/// guest answers in between without taking the Chat over.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatResponsible {
    /// `None` is the Chat's ordinary Agent.
    pub agent: Option<ResponsibleAgent>,
    /// Set when a handover decides it.
    pub handover_id: Option<String>,
    /// The Harness that handover gave them here is not the one their profile names.
    pub for_this_chat_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponsibleAgent {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverBlockerCode {
    Trashed,
    Automation,
    Home,
    Today,
    Planning,
    Discussion,
    Advice,
    Pending,
    /// The work that was live when the handoff began is over.
    AssignmentOver,
    AgentUnavailable,
    SameAgent,
    OtherHarness,
}

/// Why a handoff cannot be started here and now, in words a person can act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverBlocker {
    pub code: HandoverBlockerCode,
    pub message: String,
}

/// The Agent the last accepted handover gave the Chat to, and that handover's ID. A
/// switch of Harness alone leaves the Agent that had it.
pub(crate) struct AcceptedOwner {
    pub handover_id: String,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    /// The Harness the handover chose.
    pub harness: String,
}

pub(crate) fn accepted_owner(
    connection: &Connection,
    chat_id: &str,
) -> Result<Option<AcceptedOwner>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT id, COALESCE(to_agent_id, from_agent_id),
                    COALESCE(to_agent_name, from_agent_name), to_harness
             FROM chat_handovers WHERE chat_id = ?1 AND phase = 'accepted'
             ORDER BY rowid DESC LIMIT 1",
        )?
        .query_row([chat_id], |row| {
            Ok(AcceptedOwner {
                handover_id: row.get(0)?,
                agent_id: row.get(1)?,
                agent_name: row.get(2)?,
                harness: row.get(3)?,
            })
        })
        .optional()?)
}

/// The messages accepted handovers went with, each to the Agent the person picked.
pub(crate) fn handed_inputs(
    connection: &Connection,
    chat_id: &str,
) -> Result<Vec<ChatAgentInput>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT message_id, COALESCE(to_agent_id, from_agent_id) AS agent_id,
                    COALESCE(to_agent_name, from_agent_name, '')
             FROM chat_handovers
             WHERE chat_id = ?1 AND phase = 'accepted'
               AND message_id IS NOT NULL AND agent_id IS NOT NULL
             ORDER BY rowid",
        )?
        .query_map([chat_id], |row| {
            Ok(ChatAgentInput {
                message_id: row.get(0)?,
                agent_id: row.get(1)?,
                agent_name: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Who each message of a handed-over Chat went to, for the ones that name nobody.
/// Empty where nothing was handed over.
pub(crate) fn unaddressed(
    connection: &Connection,
    chat_id: &str,
) -> Result<Vec<ChatAgentInput>, Error> {
    if accepted_owner(connection, chat_id)?.is_none() {
        return Ok(Vec::new());
    }
    // Words typed in a planning Chat before it was handed over went to no Agent.
    let planning = planning_chat(connection, chat_id)?;
    let mut statement = connection.prepare_cached(
        "SELECT m.id,
                CASE WHEN held.message_id IS NOT NULL THEN held.agent_id
                     WHEN taken.id IS NOT NULL THEN COALESCE(taken.to_agent_id, taken.from_agent_id)
                     WHEN NOT ?2 THEN opening.from_agent_id END,
                CASE WHEN held.message_id IS NOT NULL THEN held.agent_name
                     WHEN taken.id IS NOT NULL
                         THEN COALESCE(taken.to_agent_name, taken.from_agent_name)
                     WHEN NOT ?2 THEN opening.from_agent_name END
         FROM chat_messages m
         LEFT JOIN chat_held_messages held ON held.message_id = m.id
         LEFT JOIN chat_handovers taken ON taken.rowid = (
             SELECT MAX(h.rowid) FROM chat_handovers h
             WHERE h.chat_id = m.chat_id AND h.phase = 'accepted' AND h.position <= m.position)
         LEFT JOIN chat_handovers opening ON opening.rowid = (
             SELECT MIN(h.rowid) FROM chat_handovers h
             WHERE h.chat_id = m.chat_id AND h.phase = 'accepted')
         WHERE m.chat_id = ?1 AND m.role = 'user' AND m.sub_agent_id IS NULL
         ORDER BY m.position",
    )?;
    let sent = statement
        .query_map(params![chat_id, planning], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(sent
        .into_iter()
        .filter_map(|(message_id, agent_id, agent_name)| {
            Some(ChatAgentInput {
                message_id,
                agent_id: agent_id?,
                agent_name: agent_name.unwrap_or_default(),
            })
        })
        .collect())
}

/// The Agent responsible for each Chat that was handed over.
pub(crate) fn handed_over(connection: &Connection) -> Result<Vec<(String, String)>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(to_agent_id, from_agent_id) AS agent_id, chat_id
             FROM chat_handovers
             WHERE rowid IN (SELECT MAX(rowid) FROM chat_handovers
                             WHERE phase = 'accepted' GROUP BY chat_id)
               AND agent_id IS NOT NULL
             ORDER BY chat_id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

/// Whether a Turn, a sub-agent or a background task still works in the Chat, or a
/// message is on its way to start one.
pub(super) fn running(connection: &Connection, chat_id: &str) -> Result<bool, Error> {
    Ok(exists(
        connection,
        "SELECT 1 FROM chat_turns WHERE chat_id = ?1 AND state = 'active'
         UNION ALL
         SELECT 1 FROM chat_submission_attempts
         WHERE chat_id = ?1 AND delivery = 'possible' AND turn_id IS NULL
         UNION ALL
         SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = ?1 AND state = 'running'",
        chat_id,
    )? || background_tasks::read_all(connection, chat_id)?
        .iter()
        .any(|task| task.state.is_live()))
}

pub(super) fn exists(connection: &Connection, sql: &str, chat_id: &str) -> Result<bool, Error> {
    Ok(
        connection.query_row(&format!("SELECT EXISTS({sql})"), [chat_id], |row| {
            row.get(0)
        })?,
    )
}

impl Workspace {
    /// The one answer to who is responsible for a Chat: the last accepted handover,
    /// else whoever the Chat was asked, started or set up for.
    pub fn chat_owner(&self, chat_id: &str) -> Result<ChatResponsible, Error> {
        self.read(|workspace| {
            let last = accepted_owner(&workspace.connection, chat_id)?;
            let (handover_id, id, saved, given) = match last {
                Some(last) => (
                    Some(last.handover_id),
                    last.agent_id,
                    last.agent_name,
                    Some(last.harness),
                ),
                None => (None, workspace.first_owner(chat_id)?, None, None),
            };
            let mut for_this_chat_only = false;
            let agent = match id {
                None => None,
                Some(id) => match workspace.agent(&id) {
                    Ok(agent) => {
                        for_this_chat_only =
                            given.is_some_and(|given| given != agent.runs_with.harness.as_str());
                        Some(ResponsibleAgent {
                            id,
                            name: agent.name,
                        })
                    }
                    Err(Error::AutomationAgentNotFound(_)) => {
                        saved.map(|name| ResponsibleAgent { id, name })
                    }
                    Err(error) => return Err(error),
                },
            };
            Ok(ChatResponsible {
                agent,
                handover_id,
                for_this_chat_only,
            })
        })
    }

    /// [`Workspace::chat_owner`] of a Chat that was handed over, for the places that
    /// show who is responsible; `None` where nothing was.
    pub fn chat_handed_to(&self, chat_id: &str) -> Result<Option<ChatResponsible>, Error> {
        self.read(|workspace| {
            if accepted_owner(&workspace.connection, chat_id)?.is_none() {
                return Ok(None);
            }
            workspace.chat_owner(chat_id).map(Some)
        })
    }

    /// [`Workspace::chat_handed_to`] while that Agent is also the one at work: `None`
    /// while a guest answers, whose work is not the owner's.
    pub fn chat_handed_to_at_work(&self, chat_id: &str) -> Result<Option<ChatResponsible>, Error> {
        let Some(owner) = self.chat_handed_to(chat_id)? else {
            return Ok(None);
        };
        let acting = self.chat_participant(chat_id)?;
        let acting = acting
            .as_deref()
            .map(|participant| participant.split('/').next().unwrap_or(participant));
        Ok(Some(owner)
            .filter(|owner| owner.agent.as_ref().map(|agent| agent.id.as_str()) == acting))
    }

    /// The one rule for whether an Agent may answer in a Chat: it runs the Agent's own
    /// Harness, or the Agent is responsible through the last accepted handover and the
    /// Chat still runs the Harness that one chose.
    pub(crate) fn agent_answers_in(
        &self,
        chat: &Chat,
        agent_id: &str,
        own_harness: &str,
    ) -> Result<bool, Error> {
        Ok(chat.harness == own_harness
            || accepted_owner(&self.connection, &chat.id)?.is_some_and(|last| {
                last.agent_id.as_deref() == Some(agent_id) && last.harness == chat.harness
            }))
    }

    /// Who a Chat that was never handed over belongs to.
    pub(super) fn first_owner(&self, chat_id: &str) -> Result<Option<String>, Error> {
        if let Some((adviser, _)) = self.advice_chat(chat_id)? {
            return Ok(Some(adviser));
        }
        if self.chat_discussion(chat_id)?.is_some() {
            return Ok(self
                .connection
                .prepare_cached(
                    "SELECT agent_id FROM agent_requests
                     WHERE chat_id = ?1 ORDER BY rowid DESC LIMIT 1",
                )?
                .query_row([chat_id], |row| row.get(0))
                .optional()?);
        }
        if let Some(planner) = planning_agent(&self.connection, chat_id)? {
            return Ok(Some(planner));
        }
        match self.chat_started_for(chat_id)? {
            Some(to) => Ok(Some(to.agent_id)),
            None => self.home_chat_agent(chat_id),
        }
    }

    /// Whether something still runs there, so a handoff waits for it.
    pub fn chat_running(&self, chat_id: &str) -> Result<bool, Error> {
        crate::read_scope::run(&self.connection, |connection| running(connection, chat_id))
    }

    /// Why the Harness alone cannot be switched here: an Agent works in this Chat, and
    /// dropping them must never happen in silence. `None` where nobody does.
    pub(super) fn switch_would_drop(&self, chat_id: &str) -> Result<Option<String>, Error> {
        // A deleted Agent still counts: their words are not the ordinary Agent's.
        let agent_id = match accepted_owner(&self.connection, chat_id)? {
            Some(last) => last.agent_id,
            None => self.first_owner(chat_id)?,
        };
        if agent_id.is_none() {
            return Ok(None);
        }
        let name = self
            .chat_owner(chat_id)?
            .agent
            .map_or_else(|| "A deleted Agent".to_owned(), |agent| agent.name);
        Ok(Some(format!(
            "{name} is responsible for this Chat, and switching only the Harness would \
             leave them out."
        )))
    }

    /// Whether a handoff may be started in this Chat now; `None` means it may.
    pub fn chat_handover_blocker(
        &self,
        chat_id: &str,
        to: &HandoverTo,
    ) -> Result<Option<HandoverBlocker>, Error> {
        self.blocker(chat_id, to, false)
    }

    /// The same for another destination of the handover that is already pending.
    pub fn chat_handover_change_blocker(
        &self,
        chat_id: &str,
        to: &HandoverTo,
    ) -> Result<Option<HandoverBlocker>, Error> {
        self.blocker(chat_id, to, true)
    }

    fn blocker(
        &self,
        chat_id: &str,
        to: &HandoverTo,
        changing: bool,
    ) -> Result<Option<HandoverBlocker>, Error> {
        use HandoverBlockerCode as Code;
        self.read(|workspace| {
            let connection = &workspace.connection;
            let chat = read_chat(connection, chat_id)?;
            let blocked = |code, message: &str| {
                Ok(Some(HandoverBlocker {
                    code,
                    message: message.to_owned(),
                }))
            };
            if chat.trashed {
                return blocked(
                    Code::Trashed,
                    "Restore this Chat from Trash to hand it off.",
                );
            }
            let (name, harness) = workspace.taker_of(&chat, to)?;
            let taker = Taker {
                agent_id: to.agent_id.as_deref(),
                agent_name: name.as_deref(),
                harness: &harness,
                permission: to.permission.as_deref(),
            };
            if let Some(refusal) = workspace.kind_rule(chat_id, Some(&taker), None)?.refusal {
                return Ok(Some(refusal));
            }
            if !changing && open(connection, chat_id)?.is_some() {
                return blocked(
                    Code::Pending,
                    "A handoff is waiting in this Chat. Finish or cancel it first.",
                );
            }
            let owner = workspace.chat_owner(chat_id)?.agent.map(|agent| agent.id);
            let agent = match &to.agent_id {
                None => None,
                Some(id) => match workspace.agent(id) {
                    Ok(agent) => Some(agent),
                    Err(Error::AutomationAgentNotFound(_)) => {
                        return blocked(
                            Code::AgentUnavailable,
                            "That Agent is no longer available.",
                        );
                    }
                    Err(error) => return Err(error),
                },
            };
            let same = agent.is_some() && to.agent_id == owner;
            // Whoever is responsible already moves only to a Harness the person names.
            let other_harness = to
                .harness
                .as_deref()
                .or(agent
                    .as_ref()
                    .filter(|_| !same)
                    .map(|agent| agent.runs_with.harness.as_str()))
                .is_some_and(|harness| harness != chat.harness);
            if same && !other_harness {
                return blocked(
                    Code::SameAgent,
                    "That Agent is already responsible for this Chat.",
                );
            }
            if other_harness
                && agent.is_none()
                && let Some(message) = workspace.switch_would_drop(chat_id)?
            {
                return blocked(Code::OtherHarness, &message);
            }
            Ok(None)
        })
    }
}
