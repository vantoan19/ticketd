//! What kind of Chat is being handed over: whether it may be, whether this destination
//! may take it, what the person is told first, and the work it owes somebody outside it.
//! That work waits with the Chat while a handover is open: what the end of the outgoing
//! Turn means for it is decided when the handover settles.

use rusqlite::Connection;
use serde::Serialize;

use super::{ChatHandover, HandoverBlocker, HandoverBlockerCode, open, owner};
use crate::advice::handover as advice;
use crate::chats::{Chat, owns_running_chat, read_chat};
use crate::harnesses::{HarnessDescriptor, descriptor};
use crate::participation::handover::{self, KindPart, Owed, Successor};
use crate::today::{
    TodayWork, planning_chat, planning_day_passed, planning_handed_over, planning_helper_taken,
    working_planning_turn,
};
use crate::{Error, Workspace};

/// Who would take over.
pub(super) struct Taker<'a> {
    /// A destination rule asks who it is, not only their name.
    pub agent_id: Option<&'a str>,
    pub agent_name: Option<&'a str>,
    pub harness: &'a str,
    /// What the person chose it may do without asking, when they chose.
    pub permission: Option<&'a str>,
}

impl<'a> Taker<'a> {
    pub(super) fn of(handover: &'a ChatHandover) -> Self {
        Self {
            agent_id: handover.to.agent_id.as_deref(),
            agent_name: handover.to.agent_name.as_deref(),
            harness: &handover.to.harness,
            permission: handover.to.permission.as_deref(),
        }
    }

    fn name(&self) -> &str {
        self.agent_name
            .unwrap_or_else(|| harness_name(self.harness))
    }
}

fn harness_name(harness: &str) -> &str {
    descriptor(harness).map_or(harness, |harness| harness.name)
}

/// Where the work a Chat owes stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum AssignmentState {
    Open,
    /// The answer went where it belongs. What follows is an ordinary Chat.
    Answered,
    /// Why it cannot be carried on any more.
    Over {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Assignment {
    /// Names the work, for what was live when the handover began.
    pub key: String,
    #[serde(flatten)]
    pub state: AssignmentState,
}

pub(super) struct KindRule {
    /// The Chat's kind refuses the handover, or refuses this destination.
    pub refusal: Option<HandoverBlocker>,
    pub notes: Vec<String>,
    pub assignments: Vec<Assignment>,
}

impl KindRule {
    /// What one kind says; the first refusal stands.
    fn add(&mut self, code: HandoverBlockerCode, part: Option<KindPart>) {
        let Some(part) = part else {
            return;
        };
        if self.refusal.is_none() {
            self.refusal = part
                .refusal
                .map(|message| HandoverBlocker { code, message });
        }
        self.notes.extend(part.notes);
        if let Some((key, owed)) = part.work {
            let state = match owed {
                Owed::Open => AssignmentState::Open,
                Owed::Answered => AssignmentState::Answered,
                Owed::Over(reason) => AssignmentState::Over { reason },
            };
            self.assignments.push(Assignment { key, state });
        }
    }

    /// Why Continue would be refused as things stand. Work that was live when the
    /// handover began and is over now cannot be given to anyone.
    pub(super) fn blocker(&self, live: &[String]) -> Option<HandoverBlocker> {
        self.refusal.clone().or_else(|| {
            self.assignments
                .iter()
                .find_map(|assignment| match &assignment.state {
                    AssignmentState::Over { reason } if live.contains(&assignment.key) => {
                        Some(HandoverBlocker {
                            code: HandoverBlockerCode::AssignmentOver,
                            message: reason.clone(),
                        })
                    }
                    _ => None,
                })
        })
    }

    /// The work that is not over, as a handover notes it when it begins.
    pub(super) fn live(&self) -> Vec<&str> {
        self.assignments
            .iter()
            .filter(|assignment| !matches!(assignment.state, AssignmentState::Over { .. }))
            .map(|assignment| assignment.key.as_str())
            .collect()
    }
}

/// The work that was live when this handover began.
pub(super) fn live_at_begin(
    connection: &Connection,
    handover_id: &str,
) -> Result<Vec<String>, Error> {
    let saved: String = connection.query_row(
        "SELECT assignments FROM chat_handovers WHERE id = ?1",
        [handover_id],
        |row| row.get(0),
    )?;
    Ok(serde_json::from_str(&saved)?)
}

/// What waited for the handover and is done now that it is cancelled: a Stop of the
/// outgoing Turn returns a to-do to Today. Cancelling starts no work.
pub(super) fn cancelled(workspace: &mut Workspace, chat_id: &str) -> Result<(), Error> {
    workspace.settle_stopped_today_delegation(chat_id)?;
    handover::cancelled(&workspace.connection, chat_id)?;
    advice::cancelled(&workspace.connection, chat_id)?;
    Ok(())
}

/// What the acceptance of a handover changes in the work the Chat owes, in that same
/// write. A to-do learns of its new worker where its outcome is published instead.
pub(super) fn accepted(connection: &Connection, handover: &ChatHandover) -> Result<(), Error> {
    planning_handed_over(
        connection,
        &handover.chat_id,
        handover.to.agent_id.as_deref(),
        &handover.to.harness,
    )?;
    let live = live_at_begin(connection, &handover.id)?;
    handover::accepted(connection, &handover.id, &live)?;
    advice::accepted(connection, &handover.id, &live)
}

impl Workspace {
    /// The one answer about a Chat's kind. `live` is what [`live_at_begin`] saved, and
    /// `None` before a handover began.
    pub(super) fn kind_rule(
        &self,
        chat_id: &str,
        taker: Option<&Taker<'_>>,
        live: Option<&[String]>,
    ) -> Result<KindRule, Error> {
        let connection = &self.connection;
        let chat = read_chat(connection, chat_id)?;
        let mut rule = KindRule {
            refusal: kind_refusal(connection, &chat)?,
            notes: Vec::new(),
            assignments: Vec::new(),
        };
        use HandoverBlockerCode as Code;
        let taker_name = taker.map_or("The next one", Taker::name);
        if planning_chat(connection, chat_id)? {
            if rule.refusal.is_none()
                && let Some(taker) = taker
            {
                rule.refusal = self.planning_taker_refusal(chat_id, taker)?;
            }
            rule.notes.push(format!(
                "{taker_name} carries on with this day's planning. Your saved planning helper \
                 stays as it is."
            ));
        }
        if let Some(taker) = taker
            && let Some(note) = self.home_note(chat_id, taker)?
        {
            rule.notes.push(note);
        }
        if let Some((todo, work)) = self.today_work_of_chat(chat_id)? {
            let key = format!("today:{todo}");
            let state = match work {
                TodayWork::Open => AssignmentState::Open,
                TodayWork::Answered => AssignmentState::Answered,
                TodayWork::Over(reason) => AssignmentState::Over { reason },
            };
            rule.notes.extend(match &state {
                AssignmentState::Open => Some(format!(
                    "This to-do stays on Today, and {taker_name} answers it."
                )),
                AssignmentState::Answered => Some(format!(
                    "This to-do has an answer. {taker_name}'s replies show on it too."
                )),
                // Work that ended under the handover is what blocks it, not a note.
                AssignmentState::Over { reason } => (!live.is_some_and(|live| live.contains(&key)))
                    .then(|| format!("{reason} This is an ordinary Chat now.")),
            });
            rule.assignments.push(Assignment { key, state });
        }
        if let Some(taker) = taker {
            let to = Successor {
                agent_id: taker.agent_id,
                name: taker.name(),
                harness: taker.harness,
            };
            rule.add(
                Code::Discussion,
                self.discussion_handover(chat_id, &to, live)?,
            );
            rule.add(Code::Advice, self.advice_handover(chat_id, &to, live)?);
        }
        // Work that was live and left no trace is over too.
        for key in live.unwrap_or_default() {
            if !rule.assignments.iter().any(|known| known.key == *key) {
                rule.assignments.push(Assignment {
                    key: key.clone(),
                    state: AssignmentState::Over {
                        reason: "This Chat's work was taken away.".to_owned(),
                    },
                });
            }
        }
        Ok(rule)
    }

    /// An Agent's Home Chat stays theirs, whoever else answers in it.
    fn home_note(&self, chat_id: &str, taker: &Taker<'_>) -> Result<Option<String>, Error> {
        let Some(home) = self.home_chat_agent(chat_id)? else {
            return Ok(None);
        };
        if taker.agent_id.is_none_or(|agent| agent == home) {
            return Ok(None);
        }
        let owner = match self.agent(&home) {
            Ok(agent) => agent.name,
            Err(Error::AutomationAgentNotFound(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(Some(format!(
            "This stays {owner}'s Home Chat. {} gets none of {owner}'s Home defaults or memory.",
            taker.name()
        )))
    }

    /// A day has one planning Chat for each helper, and a planning Turn has the
    /// permission ticketd gives it.
    fn planning_taker_refusal(
        &self,
        chat_id: &str,
        taker: &Taker<'_>,
    ) -> Result<Option<HandoverBlocker>, Error> {
        let asking = descriptor(taker.harness).and_then(HarnessDescriptor::asking_permission);
        let message =
            if planning_helper_taken(&self.connection, chat_id, taker.agent_id, taker.harness)? {
                format!(
                    "{} already has a planning Chat for this day. Open that one instead.",
                    taker.name()
                )
            } else if taker
                .permission
                .is_some_and(|chosen| Some(chosen) != asking)
            {
                "A planning Chat uses fixed permissions.".to_owned()
            } else {
                return Ok(None);
            };
        Ok(Some(HandoverBlocker {
            code: HandoverBlockerCode::Planning,
            message,
        }))
    }

    /// Whether a pending handover keeps what the outgoing Turn's end means undecided.
    pub(crate) fn chat_work_waits(&self, chat_id: &str) -> Result<bool, Error> {
        Ok(open(&self.connection, chat_id)?.is_some())
    }

    /// What the person must know before they choose this destination for the Chat.
    pub fn chat_handover_notes(
        &self,
        chat_id: &str,
        to: &super::HandoverTo,
    ) -> Result<Vec<String>, Error> {
        self.read(|workspace| {
            let pending = open(&workspace.connection, chat_id)?;
            let live = pending
                .map(|pending: ChatHandover| live_at_begin(&workspace.connection, &pending.id))
                .transpose()?;
            let chat = read_chat(&workspace.connection, chat_id)?;
            let (agent, harness) = workspace.taker_of(&chat, to)?;
            let taker = Taker {
                agent_id: to.agent_id.as_deref(),
                agent_name: agent.as_deref(),
                harness: &harness,
                permission: to.permission.as_deref(),
            };
            Ok(workspace
                .kind_rule(chat_id, Some(&taker), live.as_deref())?
                .notes)
        })
    }

    /// The name and Harness of who `to` means. A deleted Agent has no name.
    pub(super) fn taker_of(
        &self,
        chat: &Chat,
        to: &super::HandoverTo,
    ) -> Result<(Option<String>, String), Error> {
        let agent = match &to.agent_id {
            Some(id) => match self.agent(id) {
                Ok(agent) => Some(agent),
                Err(Error::AutomationAgentNotFound(_)) => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        // Whoever is responsible already moves only to a Harness the person names.
        let owner = self.chat_owner(&chat.id)?.agent.map(|agent| agent.id);
        let harness = to.harness.clone().unwrap_or_else(|| {
            agent.as_ref().filter(|_| to.agent_id != owner).map_or_else(
                || chat.harness.clone(),
                |agent| agent.runs_with.harness.as_str().to_owned(),
            )
        });
        Ok((agent.map(|agent| agent.name), harness))
    }
}

/// What the Chat's kind says against a handover, whoever would take over.
fn kind_refusal(connection: &Connection, chat: &Chat) -> Result<Option<HandoverBlocker>, Error> {
    use HandoverBlockerCode as Code;
    let blocked = |code, message: &str| {
        Ok(Some(HandoverBlocker {
            code,
            message: message.to_owned(),
        }))
    };
    let chat_id = chat.id.as_str();
    let run: Option<String> = connection.query_row(
        "SELECT automation_run_id FROM chats WHERE id = ?1",
        [chat_id],
        |row| row.get(0),
    )?;
    if let Some(run) = run {
        return blocked(
            Code::Automation,
            if owns_running_chat(connection, chat_id, &run)? {
                "An Automation is running this Chat. Stop it before you hand off."
            } else {
                owner::AUTOMATIONS_CHAT
            },
        );
    }
    if planning_chat(connection, chat_id)?
        && let Some(message) = planning_refusal(connection, chat)?
    {
        return blocked(Code::Planning, message);
    }
    Ok(None)
}

/// What a planning Chat says against a handover, whoever would take over.
fn planning_refusal(connection: &Connection, chat: &Chat) -> Result<Option<&'static str>, Error> {
    if chat.archived {
        return Ok(Some("Restore this planning Chat to hand it off."));
    }
    if planning_day_passed(connection, &chat.id)? {
        return Ok(Some("This planning Chat is for a day that has passed."));
    }
    // Only Antigravity plans in a Turn the person can stop and hand over.
    if chat.harness != "antigravity" && working_planning_turn(connection, &chat.id)?.is_some() {
        return Ok(Some(
            "Planning is still working. Hand off when it has finished.",
        ));
    }
    Ok(None)
}
