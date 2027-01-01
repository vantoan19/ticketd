//! An adviser's Chat that changes hands. The question, what was approved with it, the
//! deadline and the way back stay: the destination answers the Agent who asked, if
//! that Agent may ask them.

use rusqlite::{Connection, OptionalExtension, params};

use super::{ADVICE_TIMEOUT_MS, Stored, direct_question_harness, one};
use crate::chats::addressing::{SettledStatus, quoted, settled_statuses};
use crate::harnesses::descriptor;
use crate::participation::handover::{CarriedWork, KindPart, Owed, Successor};
use crate::{Agent, ContextSection, ContextSectionKind, Error, Workspace};

const KEY: &str = "advice:";

impl Workspace {
    /// `live` is the work noted when the handover began, and `None` before that.
    pub(crate) fn advice_handover(
        &self,
        chat_id: &str,
        to: &Successor<'_>,
        live: Option<&[String]>,
    ) -> Result<Option<KindPart>, Error> {
        let Some(request) = self.advice_of_chat(chat_id)? else {
            return Ok(None);
        };
        let lead = self.known_agent(&request.advice.lead_agent_id)?;
        let asker = lead
            .as_ref()
            .map_or("The Agent who asked", |lead| lead.name.as_str());
        let state = self.advice_owed(chat_id, &request, lead.is_some(), asker)?;
        let key = format!("{KEY}{}", request.advice.id);
        let waited = live.is_some_and(|live| live.contains(&key));
        let mut part = KindPart::default();
        let new = to.name;
        match &state {
            Owed::Open => {
                part.notes
                    .push(format!("The answer still goes back to {asker}."));
                if let Some(minutes) = self.minutes_left(&request.advice.id)? {
                    let are = if minutes == 1 {
                        "minute is"
                    } else {
                        "minutes are"
                    };
                    part.notes.push(format!("{minutes} {are} left to answer."));
                }
                if let (Some(lead), Some(id)) = (&lead, to.agent_id) {
                    part.refusal = if !lead.advisers.iter().any(|adviser| adviser == id) {
                        Some(format!(
                            "{asker} may not ask {new} for advice. Add {new} to {asker}'s \
                             advisers, or choose another Agent."
                        ))
                    } else if direct_question_harness(to.harness)? {
                        let harness =
                            descriptor(to.harness).map_or(to.harness, |harness| harness.name);
                        Some(format!(
                            "{new} would run with {harness}, which only takes messages you \
                             send, so {asker} cannot be answered from it. Choose another \
                             Harness."
                        ))
                    } else {
                        None
                    };
                }
            }
            Owed::Answered => part.notes.push(format!(
                "{} has answered {asker}. What {new} writes next stays in this Chat.",
                request.advice.adviser_name
            )),
            // Work that ended under the handover is what blocks it, not a note.
            Owed::Over(_) if waited => {}
            Owed::Over(reason) => part
                .notes
                .push(format!("{reason} This is an ordinary Chat now.")),
        }
        part.work = Some((key, state));
        Ok(Some(part))
    }

    pub(super) fn known_agent(&self, id: &str) -> Result<Option<Agent>, Error> {
        match self.agent(id) {
            Ok(agent) => Ok(Some(agent)),
            Err(Error::AutomationAgentNotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn advice_owed(
        &self,
        chat_id: &str,
        request: &Stored,
        lead_known: bool,
        asker: &str,
    ) -> Result<Owed, Error> {
        let over = |what: &str| Ok(Owed::Over(format!("{asker}'s question {what}.")));
        if request.advice.chat_id.as_deref() != Some(chat_id) {
            return over("was asked again in another Chat");
        }
        // Only advice that ran out or failed can be asked again.
        let again = |what: &str| {
            Ok(Owed::Over(format!(
                "{asker}'s question {what}. The asking Chat can ask again."
            )))
        };
        match request.state.as_str() {
            "answered" => return Ok(Owed::Answered),
            "cancelled" => return over("was withdrawn"),
            "timed_out" => return again("timed out"),
            "failed" => return again("ended without an answer"),
            "interrupted" => return over("was interrupted when ticketd quit"),
            _ => {}
        }
        if self.advice_answer(request)?.flatten().is_some() {
            return Ok(Owed::Answered);
        }
        if request.generation != crate::chats::journal::workspace_generation(&self.connection)? {
            return over("came back from a backup");
        }
        if !lead_known {
            return over("has nobody to go back to");
        }
        let lead_stopped: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM advice_requests r
             JOIN chat_turns t ON t.id = r.lead_turn_id
             WHERE r.id = ?1 AND r.attempt = 1 AND t.state IN ('failed', 'interrupted'))",
            [&request.advice.id],
            |row| row.get(0),
        )?;
        if lead_stopped {
            return over("was withdrawn");
        }
        Ok(Owed::Open)
    }

    /// Said only when little of the time is left. The desktop's clock sets deadlines.
    fn minutes_left(&self, request_id: &str) -> Result<Option<i64>, Error> {
        let deadline: Option<i64> = self
            .connection
            .prepare_cached(
                "SELECT a.deadline_ms FROM advice_requests r
                 JOIN advice_attempts a ON a.request_id = r.id AND a.number = r.attempt
                 WHERE r.id = ?1",
            )?
            .query_row([request_id], |row| row.get(0))
            .optional()?;
        let left = deadline.map(|deadline| deadline - chrono::Utc::now().timestamp_millis());
        Ok(left
            .filter(|left| *left > 0 && *left < ADVICE_TIMEOUT_MS / 2)
            .map(|left| (left + 59_999) / 60_000))
    }

    /// What the message of a handover carries for an open question: the question and
    /// what was approved with it.
    pub(crate) fn advice_carried(
        &self,
        chat_id: &str,
        live: &[String],
    ) -> Result<CarriedWork, Error> {
        let mut carried = CarriedWork::default();
        let Some(id) = live.iter().find_map(|key| key.strip_prefix(KEY)) else {
            return Ok(carried);
        };
        let request = one(&self.connection, id)?;
        if request.advice.chat_id.as_deref() != Some(chat_id)
            || request.state != "open"
            || self.advice_answer(&request)?.flatten().is_some()
        {
            return Ok(carried);
        }
        let section = |part: &str, body: String| {
            ContextSection::new(
                format!("advice:{id}:{part}"),
                ContextSectionKind::TaskContext,
                body,
            )
        };
        carried.sections.push((
            section(
                "role",
                "Another Agent asked you for advice. Your final reply to this message is your \
                 answer to it. It stays responsible for what is published, and you cannot ask \
                 anyone else."
                    .to_owned(),
            ),
            "Asked for advice".to_owned(),
        ));
        carried.sections.push((
            section(
                "question",
                format!("The question:\n{}", quoted(&request.advice.question)),
            ),
            "The question".to_owned(),
        ));
        carried.sections.extend(
            self.advice_excerpts(id)?
                .into_iter()
                .map(|excerpt| (excerpt, "Approved excerpt".to_owned())),
        );
        Ok(carried)
    }
}

/// The request noted for a handover, if the Chat is still where it is answered and no
/// answer is there yet.
fn open_request(
    connection: &Connection,
    chat_id: &str,
    request_id: &str,
) -> Result<Option<Option<String>>, Error> {
    let command: Option<String> = connection
        .prepare_cached(
            "SELECT a.command_id FROM advice_requests r
             JOIN advice_attempts a ON a.request_id = r.id AND a.number = r.attempt
             WHERE r.id = ?1 AND a.chat_id = ?2 AND r.state = 'open'",
        )?
        .query_row([request_id, chat_id], |row| row.get(0))
        .optional()?;
    let Some(command) = command else {
        return Ok(None);
    };
    let Some(message) = crate::participation::saved_input(connection, &command)? else {
        return Ok(Some(None));
    };
    let status = settled_statuses(connection, &[(chat_id, &message)])?.pop();
    Ok(
        (!matches!(status, Some(SettledStatus::Answered { .. }))).then_some(match status {
            Some(SettledStatus::Unanswered { .. }) => Some(message),
            _ => None,
        }),
    )
}

/// In the write that accepts a handover: the answer is read from the handover's
/// message from here, and the destination is who was asked.
pub(crate) fn accepted(
    connection: &Connection,
    handover_id: &str,
    live: &[String],
) -> Result<(), Error> {
    let Some(id) = live.iter().find_map(|key| key.strip_prefix(KEY)) else {
        return Ok(());
    };
    let (chat_id, command, agent_id, agent_name): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = connection.query_row(
        "SELECT chat_id, claim_request_id, to_agent_id, to_agent_name
         FROM chat_handovers WHERE id = ?1",
        [handover_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    if open_request(connection, &chat_id, id)?.is_none() {
        return Ok(());
    }
    connection.execute(
        "UPDATE advice_attempts SET command_id = ?3 WHERE request_id = ?1 AND chat_id = ?2",
        params![id, chat_id, command],
    )?;
    connection.execute(
        "UPDATE advice_requests SET adviser_id = COALESCE(?2, adviser_id),
             adviser_name = COALESCE(?3, adviser_name)
         WHERE id = ?1",
        params![id, agent_id, agent_name],
    )?;
    Ok(())
}

/// The handover's own Stop waited for its end, and it was cancelled: the question it
/// stopped has failed.
pub(crate) fn cancelled(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let request: Option<String> = connection
        .prepare_cached(
            "SELECT a.request_id FROM advice_attempts a
             WHERE a.chat_id = ?1 AND (SELECT timing FROM chat_handovers h
                 WHERE h.chat_id = ?1 ORDER BY h.rowid DESC LIMIT 1) = 'stop'",
        )?
        .query_row([chat_id], |row| row.get(0))
        .optional()?;
    let Some(request) = request else {
        return Ok(());
    };
    if matches!(open_request(connection, chat_id, &request)?, Some(Some(_))) {
        connection.execute(
            "UPDATE advice_requests SET state = 'failed' WHERE id = ?1",
            [&request],
        )?;
    }
    Ok(())
}
