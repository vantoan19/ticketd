//! Who works on a Design now, on which of its screens, what waits after that and how
//! the last request ended: all of it read from the messages, their turns and the
//! unfinished versions. Nothing is stored.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _};
use serde::Serialize;

use super::{DesignPurpose, Sent, sent_rows, states};
use crate::chats::addressing::continued_turns;
use crate::{
    AgentRequestState, ArtifactAttemptReason, ArtifactAttemptState, ChatSettledResult, Error,
    FileLocator, Workspace,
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
    /// The words of the comments it carries.
    pub words: Vec<String>,
    /// The screens and states it is about. Empty where that cannot be known.
    pub screens: Vec<String>,
    /// The new and changed screens of its unfinished version.
    pub handed: Vec<String>,
    pub attempt_id: Option<String>,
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
        AgentRequestState::Waiting
            | AgentRequestState::Working
            | AgentRequestState::Unconfirmed
    )
}

/// The screen or state a comment sits on; none for one on the whole Design.
fn screen_of(locator: &FileLocator) -> Option<String> {
    match locator {
        FileLocator::Design { screen, state, .. } => {
            Some(state.clone().unwrap_or_else(|| screen.clone()))
        }
        _ => None,
    }
}

/// The turn that answers a message now, and when it started.
fn turn_of(conn: &Connection, message_id: &str) -> Result<Option<(String, String)>, Error> {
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
    let since = conn
        .prepare_cached("SELECT started_at FROM chat_turns WHERE id = ?1")?
        .query_row([&turn], |row| row.get(0))?;
    Ok(Some((turn, since)))
}

impl Workspace {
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
        let handed = |attempt: &str| -> Result<Vec<String>, Error> {
            Ok(self
                .artifact_attempt(attempt)?
                .parts
                .into_iter()
                .filter(|part| part.delivered)
                .map(|part| part.screen.id)
                .collect())
        };

        let (sent, states) = self.read(|workspace| {
            let conn = &workspace.connection;
            let sent: Vec<Sent> = sent_rows(
                conn,
                "SELECT request_id, chat_id, message_id, artifact_id, version_id, sent_to,
                     generation, has_result, result_version_id, waiting_attempt_id
                 FROM design_messages
                 WHERE artifact_id = ?1 AND purpose <> ?2 AND message_id IS NOT NULL
                 ORDER BY rowid",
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
            let mut words = Vec::new();
            let mut screens = Vec::new();
            for (comment, said) in sent.comments(&self.connection)? {
                words.push(said);
                let (pinned, _) =
                    self.carried_comment(&sent.request_id, &comment.discussion_id)?;
                screens.extend(pinned.and_then(|pinned| screen_of(&pinned.locator)));
            }
            // What waits has written nothing yet; the unfinished version of its Chat
            // is the earlier request's.
            let attempt = (state != AgentRequestState::Waiting)
                .then(|| unfinished.get(sent.chat_id.as_str()).copied())
                .flatten();
            let handed = attempt.map(handed).transpose()?.unwrap_or_default();
            screens.extend(handed.iter().cloned());
            let mut seen = HashSet::new();
            screens.retain(|screen| seen.insert(screen.clone()));
            let unchanged = !is_open && sent.result() == Some(None);
            let answer = if is_open {
                None
            } else {
                match self.chat_settled_result(&sent.chat_id, &sent.message_id)? {
                    ChatSettledResult::Answered { text, .. } => Some(text),
                    _ => None,
                }
            };
            asked.insert(sent.chat_id.clone());
            jobs.push(DesignWorkJob {
                chat_id: sent.chat_id,
                request_id: Some(sent.request_id),
                message_id: Some(sent.message_id),
                agent_id: sent.sent_to,
                state,
                turn_id: turn.as_ref().map(|(id, _)| id.clone()),
                since: turn.map(|(_, since)| since),
                words,
                screens,
                handed,
                attempt_id: attempt.map(str::to_owned),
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
            let handed = handed(&attempt.id)?;
            jobs.push(DesignWorkJob {
                chat_id: chat.to_owned(),
                request_id: None,
                message_id: None,
                agent_id: None,
                state: AgentRequestState::Working,
                turn_id: None,
                since: Some(attempt.started_at.clone()),
                words: Vec::new(),
                screens: handed.clone(),
                handed,
                attempt_id: Some(attempt.id.clone()),
                unchanged: false,
                answer: None,
            });
        }
        Ok(DesignWork { jobs })
    }
}
