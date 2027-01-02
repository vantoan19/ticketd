//! A Discussion's Chat that changes hands. A request stays the one's who was asked:
//! the same Agent on another Harness answers it in the handover's own message, and
//! another Agent ends it, so nothing is ever published under a name nobody asked.

use rusqlite::{Connection, OptionalExtension, params};

use super::{Stored, input_of, one, quoted};
use crate::chats::addressing::{SettledStatus, settled_statuses};
use crate::{ContextSection, ContextSectionKind, Error, Workspace};

/// Who a handover gives the Chat to.
pub(crate) struct Successor<'a> {
    pub agent_id: Option<&'a str>,
    pub name: &'a str,
    pub harness: &'a str,
}

/// Where the work a Chat owes stands.
pub(crate) enum Owed {
    Open,
    Answered,
    /// Why it cannot be carried on, as a sentence of its own.
    Over(String),
}

/// What a Chat's kind says about one handover of it.
#[derive(Default)]
pub(crate) struct KindPart {
    /// Why this destination cannot take the Chat.
    pub refusal: Option<String>,
    pub notes: Vec<String>,
    /// The work, under the name it is kept by while the handover is open.
    pub work: Option<(String, Owed)>,
}

/// What a handover's message carries of the work that goes on with it.
#[derive(Default)]
pub(crate) struct CarriedWork {
    /// Each with its title in the review.
    pub sections: Vec<(ContextSection, String)>,
    /// Saved facts the person kept from this work.
    pub left_out: Vec<String>,
}

const KEY: &str = "discussion:";

impl Workspace {
    /// `live` is the work noted when the handover began, and `None` before that.
    pub(crate) fn discussion_handover(
        &self,
        chat_id: &str,
        to: &Successor<'_>,
        live: Option<&[String]>,
    ) -> Result<Option<KindPart>, Error> {
        if self.chat_discussion(chat_id)?.is_none() {
            return Ok(None);
        }
        let owner = self.chat_owner(chat_id)?.agent.map(|agent| agent.id);
        let same = owner.is_some() && to.agent_id == owner.as_deref();
        let noted = live
            .unwrap_or_default()
            .iter()
            .find_map(|key| key.strip_prefix(KEY));
        let request = match (noted, &owner) {
            (Some(id), _) => one(&self.connection, id)?,
            (None, Some(owner)) => self.request_in_hand(chat_id, owner)?,
            (None, None) => None,
        };
        let new = to.name;
        let elsewhere = format!(
            "{new}'s answers stay in this Chat. To have one in the Discussion, ask {new} there."
        );
        let mut part = KindPart::default();
        let Some(request) = request else {
            if !same {
                part.notes.push(elsewhere);
            }
            return Ok(Some(part));
        };
        let asked = request.agent_name.clone();
        let answered =
            request.answer_entry_id.is_some() || answered(&self.connection, chat_id, &request.id)?;
        // Why the question cannot go on, which matters to nobody but its own Agent.
        let ended = if answered {
            None
        } else if request.stopped {
            Some(format!("{asked}'s question in the Discussion was stopped."))
        } else if request.generation
            != crate::chats::journal::workspace_generation(&self.connection)?
        {
            Some(format!(
                "{asked}'s question in the Discussion came back from a backup."
            ))
        } else if same && self.approved_again(chat_id, &request)?.is_none() {
            Some(format!(
                "What {asked} was asked about changed since you sent it."
            ))
        } else {
            None
        };
        let key = format!("{KEY}{}", request.id);
        let waited = live.is_some_and(|live| live.contains(&key));
        let state = match ended {
            _ if answered => {
                part.notes.push(format!(
                    "{asked} has answered in the Discussion. What {new} writes next stays in this \
                     Chat."
                ));
                Owed::Answered
            }
            Some(reason) if same => {
                // Work that ended under the handover is what blocks it, not a note.
                if !waited {
                    part.notes.push(format!(
                        "{reason} No answer to it will reach the Discussion."
                    ));
                }
                Owed::Over(reason)
            }
            // The next Agent was never going to answer it, so nothing about it can
            // hold them up. It stays noted in case the destination changes back.
            ended => {
                if same {
                    part.notes.push(format!(
                        "{asked}'s answer to the open question still goes to the Discussion."
                    ));
                } else {
                    part.notes
                        .push(ended.unwrap_or_else(|| {
                            format!("{asked}'s open question ends as stopped.")
                        }));
                    part.notes.push(elsewhere);
                }
                Owed::Open
            }
        };
        part.work = Some((key, state));
        Ok(Some(part))
    }

    /// The request an Agent is on in this Chat: the latest one of theirs that reached
    /// it, unless something else has happened there since it ended without an answer.
    fn request_in_hand(&self, chat_id: &str, agent_id: &str) -> Result<Option<Stored>, Error> {
        let ids: Vec<String> = self
            .connection
            .prepare_cached(
                "SELECT id FROM agent_requests WHERE chat_id = ?1 AND agent_id = ?2
                 ORDER BY rowid DESC",
            )?
            .query_map([chat_id, agent_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in ids {
            let Some(message) = input_of(&self.connection, &id)? else {
                continue;
            };
            if !self.input_was_handed_over(&message)? {
                continue;
            }
            let Some(request) = one(&self.connection, &id)?.filter(|request| !request.stopped)
            else {
                return Ok(None);
            };
            if request.answer_entry_id.is_some() {
                return Ok(Some(request));
            }
            let status = settled_statuses(&self.connection, &[(chat_id, &message)])?.pop();
            let stale = match status {
                Some(SettledStatus::Unanswered { turn_id, .. }) => {
                    let latest: Option<String> = self
                        .connection
                        .prepare_cached(
                            "SELECT id FROM chat_turns WHERE chat_id = ?1
                             ORDER BY position DESC LIMIT 1",
                        )?
                        .query_row([chat_id], |row| row.get(0))
                        .optional()?;
                    latest.as_deref() != Some(turn_id.as_str())
                }
                Some(SettledStatus::SetAside) => true,
                _ => false,
            };
            return Ok((!stale).then_some(request));
        }
        Ok(None)
    }

    /// The source material of a request as it would be read now, or `None` when it is
    /// no longer what the person approved.
    fn approved_again(
        &self,
        chat_id: &str,
        request: &Stored,
    ) -> Result<Option<Vec<ContextSection>>, Error> {
        match self.asked_again(chat_id, request) {
            Ok(sections) => {
                Ok((super::approved(&sections)? == request.approved).then_some(sections))
            }
            Err(Error::AutomationAgentNotFound(_)) => Ok(None),
            Err(error) if super::unreadable_source(&error).is_some() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// What the message of a handover carries for the request that goes on with it:
    /// the question and what was approved with it, nothing more.
    pub(crate) fn discussion_carried(
        &self,
        chat_id: &str,
        agent_id: &str,
        live: &[String],
    ) -> Result<CarriedWork, Error> {
        let mut carried = CarriedWork::default();
        let Some(id) = live.iter().find_map(|key| key.strip_prefix(KEY)) else {
            return Ok(carried);
        };
        let Some(request) = one(&self.connection, id)?.filter(|request| {
            request.agent_id == agent_id && !request.stopped && request.answer_entry_id.is_none()
        }) else {
            return Ok(carried);
        };
        if answered(&self.connection, chat_id, &request.id)? {
            return Ok(carried);
        }
        let Some(excerpts) = self.approved_again(chat_id, &request)? else {
            return Ok(carried);
        };
        carried.sections.push((
            ContextSection::new(
                format!("discussion:{}:question", request.discussion_id),
                ContextSectionKind::TaskContext,
                format!(
                    "You are answering a question asked in a Discussion. Your final reply to \
                     this message is published there.\n\n{}",
                    quoted(&request.question)
                ),
            ),
            "The question in the Discussion".to_owned(),
        ));
        for section in excerpts {
            let title = match section.id.rsplit(':').next() {
                Some("passage") => "Where it was asked",
                Some("surrounding") => "Surrounding paragraph",
                Some("thread") => "Earlier comments in the Discussion",
                _ => "The change asked for",
            };
            carried.sections.push((section, title.to_owned()));
        }
        carried.left_out = serde_json::from_str(&request.excluded)?;
        Ok(carried)
    }
}

/// Whether the request's current input has its answer in the Chat, published or not.
fn answered(connection: &Connection, chat_id: &str, request_id: &str) -> Result<bool, Error> {
    let Some(message) = input_of(connection, request_id)? else {
        return Ok(false);
    };
    Ok(matches!(
        settled_statuses(connection, &[(chat_id, &message)])?.pop(),
        Some(SettledStatus::Answered { .. })
    ))
}

struct OpenRequest {
    id: String,
    agent_id: String,
    created_at: String,
}

/// The Chat's requests that still wait for an answer.
fn open_requests(connection: &Connection, chat_id: &str) -> Result<Vec<OpenRequest>, Error> {
    let requests = connection
        .prepare_cached(
            "SELECT id, agent_id, created_at FROM agent_requests
             WHERE chat_id = ?1 AND stopped = 0 AND answer_entry_id IS NULL",
        )?
        .query_map([chat_id], |row| {
            Ok(OpenRequest {
                id: row.get(0)?,
                agent_id: row.get(1)?,
                created_at: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut open = Vec::new();
    for request in requests {
        // An answer that is there is published, whatever ends afterwards.
        if !answered(connection, chat_id, &request.id)? {
            open.push(request);
        }
    }
    Ok(open)
}

fn stop(connection: &Connection, request_id: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE agent_requests SET stopped = 1 WHERE id = ?1",
        [request_id],
    )?;
    Ok(())
}

/// The handover's own Stop waited for its end, and it was cancelled: every request
/// that was there when it began ends now.
pub(crate) fn cancelled(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let stopped_since: Option<String> = connection
        .prepare_cached(
            "SELECT CASE timing WHEN 'stop' THEN COALESCE(stop_at, started_at) END FROM chat_handovers
             WHERE chat_id = ?1 ORDER BY rowid DESC LIMIT 1",
        )?
        .query_row([chat_id], |row| row.get(0))
        .optional()?
        .flatten();
    let Some(since) = stopped_since else {
        return Ok(());
    };
    for request in open_requests(connection, chat_id)? {
        if request.created_at <= since {
            stop(connection, &request.id)?;
        }
    }
    Ok(())
}

/// In the write that accepts a handover: the request noted for it goes on under the
/// handover's message, and what the outgoing side can no longer answer ends.
pub(crate) fn accepted(
    connection: &Connection,
    handover_id: &str,
    live: &[String],
) -> Result<(), Error> {
    let (chat_id, command, from, to, stopped_since): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = connection.query_row(
        "SELECT chat_id, claim_request_id, from_agent_id, to_agent_id,
                CASE timing WHEN 'stop' THEN COALESCE(stop_at, started_at) END
         FROM chat_handovers WHERE id = ?1",
        [handover_id],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )?;
    let same = from.is_some() && from == to;
    let noted = live.iter().find_map(|key| key.strip_prefix(KEY));
    for request in open_requests(connection, &chat_id)? {
        if same && noted == Some(request.id.as_str()) {
            connection.execute(
                "UPDATE agent_requests SET resume_command = ?2 WHERE id = ?1",
                params![request.id, command],
            )?;
        } else if (!same && from.as_ref() == Some(&request.agent_id))
            || stopped_since
                .as_ref()
                .is_some_and(|since| request.created_at <= *since)
        {
            stop(connection, &request.id)?;
        }
    }
    Ok(())
}
