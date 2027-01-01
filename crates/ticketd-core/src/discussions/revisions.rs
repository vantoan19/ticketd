//! The one result of an Artifact revision request. A person's click makes the request;
//! the save that the addressed Agent makes during that request's turn delivers it. The
//! version (or "unchanged"), its link to the discussion and the end of the request are
//! written in the transaction of the save itself. A reply, a finished turn, a helper's
//! own save or a save made by hand never fulfils a request.
//!
//! The request and its right to publish stay on this computer. The recorded result
//! travels with the discussion.

use rusqlite::{Connection, OptionalExtension, params};

use super::outcomes::{self, DiscussionOutcomeKind};
use super::{find, touch};
use crate::artifacts::{VersionKey, read_artifact, read_version, version_key};
use crate::chats::addressing::turns_answering;
use crate::chats::artifacts::writing_turn;
use crate::participation::input_of;
use crate::{
    Artifact, ArtifactSaveStatus, ChangeBaseline, ChangeCheck, ChangeTarget, Error, Workspace,
};

/// The request the writing turn is answering for one Artifact.
pub(crate) struct Asked {
    request_id: String,
    discussion_id: String,
    agent: String,
    artifact_id: String,
    /// The version the person asked to start from.
    base: String,
    /// The person stopped it, or it came back from a backup.
    withdrawn: bool,
    /// The draft already kept aside for the person's decision.
    draft: Option<String>,
    /// The unfinished version that waits for the person's decision.
    waiting: Option<String>,
}

/// What an earlier save of this request recorded.
enum Recorded {
    /// None where no version was added.
    Result(Option<String>),
    Draft(String),
}

fn not_verified(message: &str) -> Error {
    Error::Artifact(message.to_owned())
}

/// One request made from a discussion for one Artifact, as a Chat holds it.
pub(crate) struct Request {
    pub(crate) asked: Asked,
    pub(crate) agent_id: String,
    /// The Chat input that carries it.
    message: String,
    /// What the person asked, as it was sent.
    pub(crate) question: String,
}

/// The requests of `chat` for `artifact_id` whose input the Chat has, newest first.
fn requests(conn: &Connection, chat: &str, artifact_id: &str) -> Result<Vec<Request>, Error> {
    let rows = conn
        .prepare_cached(
            "SELECT r.id, r.discussion_id, r.agent_id, r.agent_name, r.stopped, r.generation,
                    c.baseline, c.draft_version_id, c.draft_attempt_id, r.question
             FROM agent_requests r
             JOIN discussion_change_requests c ON c.request_id = r.id
             WHERE r.chat_id = ?1 ORDER BY r.rowid DESC",
        )?
        .query_map([chat], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = Vec::new();
    for (
        request_id,
        discussion_id,
        agent_id,
        agent,
        stopped,
        generation,
        baseline,
        draft,
        waiting,
        question,
    ) in rows
    {
        let baseline: ChangeBaseline = serde_json::from_str(&baseline)?;
        let ChangeTarget::Artifact { id, version_id } = baseline.target else {
            continue;
        };
        if id != artifact_id {
            continue;
        }
        let Some(message) = input_of(conn, &request_id)? else {
            continue;
        };
        let withdrawn = stopped || generation != crate::chats::journal::workspace_generation(conn)?;
        found.push(Request {
            asked: Asked {
                request_id,
                discussion_id,
                agent,
                artifact_id: id,
                base: version_id,
                withdrawn,
                draft,
                waiting,
            },
            agent_id,
            message,
            question,
        });
    }
    Ok(found)
}

/// The requests for `artifact_id` that this turn answers: its first input and every one
/// that joined it, and those of the turns it goes on with. Who may answer them is the caller's question.
pub(crate) fn requests_of_turn(
    conn: &Connection,
    chat: &str,
    turn: &str,
    artifact_id: &str,
) -> Result<Vec<Request>, Error> {
    let turns = serde_json::to_string(&turns_answering(conn, chat, turn)?)?;
    let mut found = Vec::new();
    for request in requests(conn, chat, artifact_id)? {
        let answered_here: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_submission_attempts
             WHERE message_id = ?1 AND turn_id IN (SELECT value FROM json_each(?2))
               AND delivery NOT IN ('not_delivered', 'rejected'))",
            params![request.message, turns],
            |row| row.get(0),
        )?;
        if answered_here {
            found.push(request);
        }
    }
    Ok(found)
}

/// The request behind the current writer's turn that targets `artifact_id`, if any.
/// The writer is the lead only when its turn was given the request's input and was run
/// for the Agent the request names.
pub(crate) fn answering(conn: &Connection, artifact_id: &str) -> Result<Option<Asked>, Error> {
    let Some((chat, turn)) = writing_turn(conn)? else {
        return Ok(None);
    };
    for request in requests(conn, &chat, artifact_id)? {
        let lead: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_submission_attempts a
             JOIN chat_context_receipts x ON x.attempt_id = a.id
             WHERE a.message_id = ?1 AND a.turn_id = ?2 AND x.participant = ?3)",
            params![request.message, turn, request.agent_id],
            |row| row.get(0),
        )?;
        if lead {
            return Ok(Some(request.asked));
        }
    }
    Ok(None)
}

/// An unfinished version a request waits on became a version, or was saved already: that
/// is the request's result, once. The person's own saves only.
pub(crate) fn decided_attempt(
    conn: &Connection,
    attempt_id: &str,
    artifact_id: &str,
    version_id: Option<&str>,
) -> Result<(), Error> {
    if writing_turn(conn)?.is_some() {
        return Ok(());
    }
    let waiting = conn
        .prepare_cached(
            "SELECT r.id, r.discussion_id FROM agent_requests r
             JOIN discussion_change_requests c ON c.request_id = r.id
             WHERE c.draft_attempt_id = ?1
               AND NOT EXISTS(SELECT 1 FROM discussion_outcomes o WHERE o.id = r.id)",
        )?
        .query_map([attempt_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    crate::design_messages::decided_attempt(conn, attempt_id, version_id)?;
    for (request_id, discussion_id) in waiting {
        record(
            conn,
            &request_id,
            &discussion_id,
            artifact_id,
            version_id,
            None,
        )?;
    }
    Ok(())
}

/// Whether a request waits for the person to decide about this unfinished version.
pub(crate) fn waits_on(conn: &Connection, attempt_id: &str) -> Result<bool, Error> {
    if crate::design_messages::waits_on(conn, attempt_id)? {
        return Ok(true);
    }
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM discussion_change_requests c
         WHERE c.draft_attempt_id = ?1
           AND NOT EXISTS(SELECT 1 FROM discussion_outcomes o WHERE o.id = c.request_id))",
        [attempt_id],
        |row| row.get(0),
    )?)
}

impl Asked {
    pub(crate) fn request_id(&self) -> &str {
        &self.request_id
    }

    /// The Agent the request names.
    pub(crate) fn agent(&self) -> &str {
        &self.agent
    }

    pub(crate) fn discussion_id(&self) -> &str {
        &self.discussion_id
    }

    /// The version the person asked to start from.
    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    pub(crate) fn withdrawn(&self) -> bool {
        self.withdrawn
    }

    /// The result this request has: the version, or none where nothing was added.
    pub(crate) fn result(&self, conn: &Connection) -> Result<Option<Option<String>>, Error> {
        Ok(match self.recorded(conn)? {
            Some(Recorded::Result(version)) => Some(version),
            Some(Recorded::Draft(_)) | None => None,
        })
    }

    /// Whether the person still has to decide about a save that met a newer version.
    pub(crate) fn awaits_person(&self, conn: &Connection) -> Result<bool, Error> {
        if matches!(self.recorded(conn)?, Some(Recorded::Result(_))) {
            return Ok(false);
        }
        let Some(attempt) = &self.waiting else {
            return Ok(self.draft.is_some());
        };
        // A discarded unfinished version leaves nothing to decide.
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM artifact_attempts WHERE id = ?1)",
            [attempt],
            |row| row.get(0),
        )?)
    }

    /// Current moved on: the unfinished version waits for the person.
    pub(crate) fn waits_on_attempt(
        &self,
        conn: &Connection,
        attempt_id: &str,
    ) -> Result<(), Error> {
        conn.execute(
            "UPDATE discussion_change_requests SET draft_attempt_id = ?2 WHERE request_id = ?1",
            params![self.request_id, attempt_id],
        )?;
        touch(conn, &self.discussion_id)
    }

    fn recorded(&self, conn: &Connection) -> Result<Option<Recorded>, Error> {
        let outcome: Option<Option<String>> = conn
            .query_row(
                "SELECT revision FROM discussion_outcomes WHERE id = ?1",
                [&self.request_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(match (outcome, &self.draft) {
            (Some(version), _) => Some(Recorded::Result(version)),
            (None, Some(draft)) => Some(Recorded::Draft(draft.clone())),
            (None, None) => None,
        })
    }

    /// Whether this turn may still publish from `expected`.
    fn may_save(&self, expected: &str) -> Result<(), Error> {
        if self.withdrawn {
            return Err(not_verified(
                "the person stopped this request, so nothing was saved",
            ));
        }
        if expected != self.base {
            return Err(not_verified(&format!(
                "this turn answers a request to revise version {}; save with that as the \
                 expected version. Nothing was saved",
                self.base
            )));
        }
        Ok(())
    }

    /// Decide a save of the targeted Artifact before anything is written: the status
    /// and version to answer it with, or `None` to go on and save. A repeated save gets
    /// the recorded result; anything else after a result is refused.
    pub(crate) fn settle(
        &self,
        conn: &Connection,
        current: &Artifact,
        expected: &str,
        submitted: &VersionKey<'_>,
    ) -> Result<Option<(ArtifactSaveStatus, Artifact)>, Error> {
        let read = |id: &str| read_artifact(conn, &self.artifact_id, Some(id));
        let has_result = || {
            not_verified(
                "this request already has its result; ask the person before saving another \
                 version",
            )
        };
        let base = read_version(conn, &self.artifact_id, &self.base)?;
        let held = version_key(&current.version) == *submitted || version_key(&base) == *submitted;
        match self.recorded(conn)? {
            Some(Recorded::Result(Some(version))) => {
                let saved = read(&version)?;
                if version_key(&saved.version) != *submitted {
                    return Err(has_result());
                }
                Ok(Some((ArtifactSaveStatus::Saved, saved)))
            }
            Some(Recorded::Result(None)) if held => {
                Ok(Some((ArtifactSaveStatus::Unchanged, current.clone())))
            }
            Some(Recorded::Draft(draft)) => {
                let kept = read(&draft)?;
                if version_key(&kept.version) != *submitted {
                    return Err(has_result());
                }
                Ok(Some((ArtifactSaveStatus::Conflict, kept)))
            }
            Some(Recorded::Result(None)) => Err(has_result()),
            None => {
                self.may_save(expected)?;
                if !held {
                    return Ok(None);
                }
                self.unchanged(conn)?;
                Ok(Some((ArtifactSaveStatus::Unchanged, current.clone())))
            }
        }
    }

    /// An attempt has no draft to keep aside once current moved on.
    pub(crate) fn needs_revise(&self) -> Error {
        not_verified(&format!(
            "current moved on. Save the result with `ticketd artifact revise {} --expect {}` \
             so it is kept for the person to decide; nothing was saved",
            self.artifact_id, self.base
        ))
    }

    /// Restoring is the lead's answer too, once, from the version asked for.
    pub(crate) fn may_restore(&self, conn: &Connection, expected: &str) -> Result<(), Error> {
        if self.recorded(conn)?.is_some() {
            return Err(not_verified(
                "this request already has its result; ask the person before saving another \
                 version",
            ));
        }
        self.may_save(expected)
    }

    fn link(&self, conn: &Connection, version_id: Option<&str>) -> Result<(), Error> {
        record(
            conn,
            &self.request_id,
            &self.discussion_id,
            &self.artifact_id,
            version_id,
            Some(&self.agent),
        )
    }

    /// The version this turn saved is the request's result.
    pub(crate) fn saved(&self, conn: &Connection, version_id: &str) -> Result<(), Error> {
        self.link(conn, Some(version_id))
    }

    /// The submitted Files are what is saved already: the request ends with no version.
    pub(crate) fn unchanged(&self, conn: &Connection) -> Result<(), Error> {
        self.link(conn, None)
    }

    /// Current moved on: the save waits for the person.
    pub(crate) fn kept_aside(&self, conn: &Connection, version_id: &str) -> Result<(), Error> {
        conn.execute(
            "UPDATE discussion_change_requests SET draft_version_id = ?2 WHERE request_id = ?1",
            params![self.request_id, version_id],
        )?;
        touch(conn, &self.discussion_id)
    }
}

pub(crate) fn record(
    conn: &Connection,
    request_id: &str,
    discussion_id: &str,
    artifact_id: &str,
    version_id: Option<&str>,
    agent: Option<&str>,
) -> Result<(), Error> {
    let discussion = find(conn, discussion_id)?;
    outcomes::record(
        conn,
        request_id,
        &discussion,
        DiscussionOutcomeKind::Artifact,
        artifact_id,
        agent,
    )?;
    conn.execute(
        "UPDATE discussion_outcomes SET revision = ?2 WHERE id = ?1",
        params![request_id, version_id],
    )?;
    touch(conn, discussion_id)
}

/// The person settled a kept draft, by applying it to current or keeping it as a
/// separate Artifact: that version is the request's result. Call it in the transaction
/// that saved it, for the person's own saves only.
pub(crate) fn decided(
    conn: &Connection,
    draft_version_id: &str,
    artifact_id: &str,
    version_id: &str,
) -> Result<(), Error> {
    if writing_turn(conn)?.is_some() {
        return Ok(());
    }
    let waiting: Option<(String, String)> = conn
        .query_row(
            "SELECT r.id, r.discussion_id FROM agent_requests r
             JOIN discussion_change_requests c ON c.request_id = r.id
             WHERE c.draft_version_id = ?1
               AND NOT EXISTS(SELECT 1 FROM discussion_outcomes o WHERE o.id = r.id)",
            [draft_version_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((request_id, discussion_id)) = waiting {
        record(
            conn,
            &request_id,
            &discussion_id,
            artifact_id,
            Some(version_id),
            None,
        )?;
    }
    Ok(())
}

impl Workspace {
    /// What became of an Artifact request made on this computer.
    pub(crate) fn artifact_request_check(&self, request_id: &str) -> Result<ChangeCheck, Error> {
        let outcome: Option<(String, Option<String>, Option<u32>)> = self
            .connection
            .query_row(
                "SELECT o.target_id, o.revision, v.number FROM discussion_outcomes o
                 LEFT JOIN artifact_versions v ON v.id = o.revision WHERE o.id = ?1",
                [request_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((artifact_id, version, number)) = outcome {
            return Ok(match version {
                None => ChangeCheck::ArtifactUnchanged,
                Some(version_id) => ChangeCheck::ArtifactSaved {
                    artifact_id,
                    version_id,
                    number: number.unwrap_or_default(),
                },
            });
        }
        let waiting: Option<(String, u32)> = self
            .connection
            .query_row(
                "SELECT a.id, a.number FROM discussion_change_requests c
                 JOIN artifact_attempts a ON a.id = c.draft_attempt_id
                 WHERE c.request_id = ?1 AND a.state <> 'finished'",
                [request_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((attempt_id, number)) = waiting {
            return Ok(ChangeCheck::ArtifactWaiting { attempt_id, number });
        }
        let draft: Option<String> = self.connection.query_row(
            "SELECT draft_version_id FROM discussion_change_requests WHERE request_id = ?1",
            [request_id],
            |row| row.get(0),
        )?;
        Ok(match draft {
            Some(draft_version_id) => ChangeCheck::ArtifactStale { draft_version_id },
            None => ChangeCheck::Unchanged,
        })
    }
}
