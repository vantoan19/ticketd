//! Who works on a Design now, on which of its screens, what waits after that and how
//! the last request ended: all of it read from the messages, their turns and the
//! unfinished versions. Nothing is stored.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Serialize;

use super::{DesignPurpose, Sent, sent_columns, sent_rows, states};
use crate::chats::addressing::{continued_turns, turns_answering};
use crate::{
    AgentRequestState, ArtifactAttemptReason, ArtifactAttemptState, ChatSettledResult,
    ChatTurnState, Error, FileLocator, Workspace,
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One request from a Design, or writing that no request started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignWorkJob {
    pub chat_id: String,
    /// Absent where a Chat writes a version that nobody asked for on the Design.
    pub request_id: Option<String>,
    pub message_id: Option<String>,
    /// The saved Agent asked; absent for the Chat's own harness.
    pub agent_id: Option<String>,
    pub state: AgentRequestState,
    /// The turn that answers it now: after Continue, the later one.
    pub turn_id: Option<String>,
    /// When that turn started.
    pub since: Option<String>,
    /// How that turn stands: failed, cut off, or contact with it lost.
    pub turn_state: Option<ChatTurnState>,
    /// The comments it carries, by Discussion.
    pub comments: Vec<String>,
    /// The words of the comments it carries.
    pub words: Vec<String>,
    /// Something of it can be sent again.
    pub again: bool,
    /// The screens and states it is about. Empty where that cannot be known.
    pub screens: Vec<String>,
    /// The new and changed screens of its unfinished version.
    pub handed: Vec<String>,
    pub attempt_id: Option<String>,
    /// The stopped turn left work behind.
    pub kept: bool,
    /// It ended with its result, and no version was added.
    pub unchanged: bool,
    /// The last words of the turn that ended without a new version.
    pub answer: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Every request that still runs or waits, and the latest one however it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignWork {
    /// Oldest first.
    pub jobs: Vec<DesignWorkJob>,
}

fn open(state: AgentRequestState) -> bool {
    matches!(
        state,
        AgentRequestState::Waiting | AgentRequestState::Working | AgentRequestState::Unconfirmed
    )
}

/// The screen or state a comment sits on; none for one on the whole Design.
fn screen_of(locator: &FileLocator) -> Option<String> {
    match locator {
        FileLocator::Design { screen, state, .. } => {
            Some(state.clone().unwrap_or_else(|| screen.clone()))
        }
        FileLocator::Whole
        | FileLocator::ImageRegion { .. }
        | FileLocator::PdfRegion { .. }
        | FileLocator::HtmlPassage { .. }
        | FileLocator::Time { .. }
        | FileLocator::Slide { .. }
        | FileLocator::Cells { .. }
        | FileLocator::Unread { .. } => None,
    }
}

/// The turn that answers a message now, and when it started.
pub(super) fn turn_of(
    conn: &Connection,
    message_id: &str,
) -> Result<Option<(String, String, ChatTurnState)>, Error> {
    let first: Option<String> = conn
        .prepare_cached(
            "SELECT turn_id FROM chat_submission_attempts
             WHERE message_id = ?1 AND turn_id IS NOT NULL
               AND delivery NOT IN ('not_delivered', 'rejected')
             ORDER BY rowid DESC LIMIT 1",
        )?
        .query_row([message_id], |row| row.get(0))
        .optional()?;
    let Some(first) = first else { return Ok(None) };
    let turn = continued_turns(conn, std::slice::from_ref(&first))?
        .remove(&first)
        .unwrap_or(first);
    let (since, state) = conn
        .prepare_cached("SELECT started_at, state FROM chat_turns WHERE id = ?1")?
        .query_row([&turn], |row| {
            Ok((row.get(0)?, crate::chats::named(row, 1)?))
        })?;
    Ok(Some((turn, since, state)))
}

/// Keep old unfinished work on the canvas without attributing it to a later Stop.
pub(super) fn kept_by_stopped_turn(
    conn: &Connection,
    artifact_id: &str,
    chat_id: &str,
    turn_id: &str,
) -> Result<bool, Error> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(
                SELECT 1 FROM artifact_attempts a
                JOIN artifact_attempt_parts p ON p.attempt_id = a.id
                WHERE a.artifact_id = ?1 AND a.chat_id = ?2 AND a.stopped_turn = ?3
                UNION ALL
                SELECT 1 FROM chat_artifact_versions c
                JOIN artifact_versions v ON v.id = c.version_id
                WHERE v.artifact_id = ?1 AND c.chat_id = ?2 AND c.turn_id = ?3
            )",
        )?
        .query_row(params![artifact_id, chat_id, turn_id], |row| row.get(0))?)
}

impl Workspace {
    /// Whether this turn answers a request from a Design. The person's Stop then leaves
    /// Continue on offer: the same request goes on, and nothing is sent again.
    pub fn chat_turn_serves_a_design(&self, chat_id: &str, turn_id: &str) -> Result<bool, Error> {
        self.read(|workspace| {
            let conn = &workspace.connection;
            let turns = serde_json::to_string(&turns_answering(conn, chat_id, turn_id)?)?;
            Ok(conn
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM design_messages m
                     JOIN chat_submission_attempts a ON a.message_id = m.message_id
                     WHERE m.chat_id = ?1 AND m.purpose <> ?2
                       AND a.turn_id IN (SELECT value FROM json_each(?3)))",
                )?
                .query_row(
                    params![chat_id, DesignPurpose::Mention.as_str(), turns],
                    |row| row.get(0),
                )?)
        })
    }

    /// What the canvas of a Design shows about the Agents on it.
    pub fn design_work(&self, artifact_id: &str) -> Result<DesignWork, Error> {
        let attempts = self.artifact_attempts(Some(artifact_id))?;
        // A save that failed waits for the person's choice and is shown as that.
        let mut unfinished: HashMap<&str, &str> = HashMap::new();
        for attempt in &attempts {
            let Some(chat) = attempt.chat_id.as_deref() else {
                continue;
            };
            let kept = attempt.state == ArtifactAttemptState::Writing
                || attempt.reason != Some(ArtifactAttemptReason::SaveFailed);
            if kept {
                // Newest first, so the first one of a Chat stays.
                unfinished.entry(chat).or_insert(&attempt.id);
            }
        }
        // The screens it wrote, and those of them to name: a screen whose File holds
        // others too was not asked for just because that File changed.
        let handed = |attempt: &str| -> Result<(Vec<String>, Vec<String>), Error> {
            let parts = self.artifact_attempt(attempt)?.parts;
            let mut holds: HashMap<&str, usize> = HashMap::new();
            for part in &parts {
                *holds
                    .entry(part.screen.destination.file.as_str())
                    .or_default() += 1;
            }
            let delivered = || parts.iter().filter(|part| part.delivered);
            Ok((
                delivered().map(|part| part.screen.id.clone()).collect(),
                delivered()
                    .filter(|part| holds[part.screen.destination.file.as_str()] == 1)
                    .map(|part| part.screen.id.clone())
                    .collect(),
            ))
        };

        let (sent, states) = self.read(|workspace| {
            let conn = &workspace.connection;
            let sent: Vec<Sent> = sent_rows(
                conn,
                concat!(
                    sent_columns!(),
                    "WHERE artifact_id = ?1 AND purpose <> ?2 AND message_id IS NOT NULL
                     ORDER BY rowid"
                ),
                &[&artifact_id, &DesignPurpose::Mention.as_str()],
            )?;
            let states = states(conn, &sent)?;
            Ok((sent, states))
        })?;
        // A message that is gone, such as one taken back, is left out.
        let there: Vec<(Sent, AgentRequestState)> = sent
            .into_iter()
            .zip(states)
            .filter_map(|(sent, state)| Some((sent, state?)))
            .collect();
        let latest = there.len().checked_sub(1);
        let mut jobs = Vec::new();
        let mut asked: HashSet<String> = HashSet::new();
        for (index, (sent, state)) in there.into_iter().enumerate() {
            let is_open = open(state);
            if !is_open && Some(index) != latest {
                continue;
            }
            let turn = turn_of(&self.connection, &sent.message_id)?;
            let mut comments = Vec::new();
            let mut words = Vec::new();
            let mut screens = Vec::new();
            for (comment, said) in sent.comments(&self.connection)? {
                words.push(said);
                let pinned = if sent.ask && !sent.answer && !sent.new {
                    Some(self.ask_looked(&sent)?.pinned)
                } else {
                    self.carried_comment(&sent.request_id, &comment.discussion_id)?
                        .0
                };
                screens.extend(pinned.and_then(|pinned| screen_of(&pinned.locator)));
                comments.push(comment.discussion_id);
            }
            // What waits has written nothing yet; the unfinished version of its Chat
            // is the earlier request's.
            let attempt = (state != AgentRequestState::Waiting)
                .then(|| unfinished.get(sent.chat_id.as_str()).copied())
                .flatten();
            let (handed, own) = attempt.map(handed).transpose()?.unwrap_or_default();
            screens.extend(own);
            let mut seen = HashSet::new();
            screens.retain(|screen| seen.insert(screen.clone()));
            // An Agent that answered comments without opening the Design left no
            // result either. Typed words say this on a line of their own.
            let answered_only = state == AgentRequestState::Answered
                && !sent.ask
                && sent.result().is_none()
                && sent.waiting_attempt_id.is_none()
                && turn
                    .as_ref()
                    .is_some_and(|(.., state)| *state == ChatTurnState::Completed)
                && self.saved_by_answer(&sent)?.is_none();
            let unchanged = !is_open && (sent.result() == Some(None) || answered_only);
            let answer = if is_open {
                None
            } else {
                match self.chat_settled_result(&sent.chat_id, &sent.message_id)? {
                    ChatSettledResult::Answered { text, .. } => Some(text),
                    ChatSettledResult::Waiting
                    | ChatSettledResult::Unconfirmed
                    | ChatSettledResult::SetAside
                    | ChatSettledResult::Unanswered { .. } => None,
                }
            };
            let kept = if let (AgentRequestState::Stopped, Some((turn_id, ..))) = (state, &turn) {
                kept_by_stopped_turn(&self.connection, artifact_id, &sent.chat_id, turn_id)?
            } else {
                false
            };
            let again = !self.comments_left(&sent)?.is_empty();
            asked.insert(sent.chat_id.clone());
            jobs.push(DesignWorkJob {
                chat_id: sent.chat_id,
                request_id: Some(sent.request_id),
                message_id: Some(sent.message_id),
                agent_id: sent.sent_to,
                state,
                turn_id: turn.as_ref().map(|(id, ..)| id.clone()),
                turn_state: turn.as_ref().map(|(.., state)| *state),
                since: turn.map(|(_, since, _)| since),
                comments,
                words,
                again,
                screens,
                handed,
                attempt_id: attempt.map(str::to_owned),
                kept,
                unchanged,
                answer,
            });
        }
        // A Chat may write without a request from the Design, as through the CLI.
        for attempt in &attempts {
            let Some(chat) = attempt.chat_id.as_deref() else {
                continue;
            };
            if attempt.state != ArtifactAttemptState::Writing || !asked.insert(chat.to_owned()) {
                continue;
            }
            let (handed, own) = handed(&attempt.id)?;
            jobs.push(DesignWorkJob {
                chat_id: chat.to_owned(),
                request_id: None,
                message_id: None,
                agent_id: None,
                state: AgentRequestState::Working,
                turn_id: None,
                turn_state: None,
                since: Some(attempt.started_at.clone()),
                comments: Vec::new(),
                words: Vec::new(),
                again: false,
                screens: own,
                handed,
                attempt_id: Some(attempt.id.clone()),
                kept: false,
                unchanged: false,
                answer: None,
            });
        }
        Ok(DesignWork { jobs })
    }
}
