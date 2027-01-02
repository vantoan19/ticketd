//! How an Automation run ends. Every way a run can leave Queued or Running goes
//! through `end`, so the rules live once: from which statuses a cause may end a run,
//! what happens to the step it was on, whether it asks for the person or is already
//! answered, and which Chats had agents working. `end` writes in the caller's
//! transaction.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, params};

use crate::Error;
use crate::automation_run_machine::RunEnd;
use crate::automation_runs::{AutomationRunStatus, DISMISSED, NOW, announce_runs, named};

/// Why a run the person stopped did not finish.
pub(crate) const STOPPED: &str = "You stopped this run.";
/// Why the step a run was on did not finish when the person took its Chat over.
const TAKEN_OVER: &str = "You took this run over.";
/// Why a run ended when its Automation was switched off with "Stop it and turn off".
const TURNED_OFF: &str = "You stopped this run when you turned the Automation off.";
/// Why a start that still waited ended when the person started the step themselves.
const REPLACED: &str = "You started it yourself instead.";
/// Why a run ended when its Automation was deleted.
const DELETED: &str = "You deleted this Automation.";
/// Why a run of a Workflow step ended when its ticket left.
const MOVED_ON: &str = "The ticket moved on.";

/// Why a run ends.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Cause<'a> {
    /// The steps ran out of path: every step on it ran, or a step failed with no
    /// failure path. The step it was on is already recorded.
    Path(&'a RunEnd),
    /// The person stopped it.
    Stopped,
    /// The person switched its Automation off with "Stop it and turn off".
    TurnedOff,
    /// The person started its step themselves while it was still in line.
    Replaced,
    /// The person deleted its Automation.
    Deleted,
    /// Nothing is executing it, or its executor cannot go on, for this reason: a
    /// process that is gone, a restored backup, bookkeeping that failed, an agent
    /// ticketd closed.
    Abandoned(&'a str),
    /// The person replied in or stopped the Chat of one of its steps.
    TakenOver,
    /// The ticket of a Workflow step's run left the visit it works on.
    MovedOn,
}

/// What happens to the step a run was on.
enum StepFate {
    /// It is already recorded.
    Recorded,
    /// It failed, for this reason.
    Fails(String),
    /// It is done: its run gave a result.
    Completes,
}

/// Whether a run that ended asks for the person.
#[derive(Clone, Copy)]
enum Reaction {
    /// It needs them until they act on it, and its ticket's inbox says so.
    Announce,
    /// They asked for this: nothing is left for them to do.
    Answered,
    /// It asks for nothing.
    Quiet,
}

/// What a cause does to a run.
struct Ending {
    status: AutomationRunStatus,
    reason: Option<String>,
    step: StepFate,
    reaction: Reaction,
}

/// The ending of a run that is `status`, or `None` when the cause cannot end it.
/// A run of a step that `reported` its result completed, however it went on to end.
fn decide(status: AutomationRunStatus, reported: bool, cause: Cause) -> Option<Ending> {
    use AutomationRunStatus::{Completed, NeedsAttention, Queued, Running, TakenOver};
    if reported && status == Running && matches!(cause, Cause::Path(_) | Cause::Abandoned(_)) {
        return Some(Ending {
            status: Completed,
            reason: None,
            step: StepFate::Completes,
            reaction: Reaction::Quiet,
        });
    }
    // Ends as Needs attention; the step fails for the reason the run does.
    let needs_attention = |reason: &str, reaction| Ending {
        status: NeedsAttention,
        reason: Some(reason.to_owned()),
        step: StepFate::Fails(reason.to_owned()),
        reaction,
    };
    match (cause, status) {
        (Cause::Path(RunEnd::Completed), Running) => Some(Ending {
            status: Completed,
            reason: None,
            step: StepFate::Recorded,
            reaction: Reaction::Quiet,
        }),
        (Cause::Path(RunEnd::NeedsAttention { reason }), Running) => Some(Ending {
            step: StepFate::Recorded,
            ..needs_attention(reason, Reaction::Announce)
        }),
        (Cause::Stopped, Queued | Running) => Some(needs_attention(STOPPED, Reaction::Answered)),
        (Cause::TurnedOff, Queued | Running) => {
            Some(needs_attention(TURNED_OFF, Reaction::Answered))
        }
        (Cause::Replaced, Queued | Running) => {
            Some(needs_attention(REPLACED, Reaction::Answered))
        }
        (Cause::Deleted, Queued | Running) => Some(needs_attention(DELETED, Reaction::Answered)),
        (Cause::MovedOn, Queued | Running) => Some(needs_attention(MOVED_ON, Reaction::Answered)),
        (Cause::Abandoned(reason), Running) => Some(needs_attention(reason, Reaction::Announce)),
        // A Completed run stays Completed when the person replies in its Chat, and
        // the Chat of one already taken over is no longer the run's.
        (Cause::TakenOver, Running | NeedsAttention) => Some(Ending {
            status: TakenOver,
            reason: None,
            step: StepFate::Fails(TAKEN_OVER.to_owned()),
            reaction: Reaction::Answered,
        }),
        // Every other pair ends nothing. Listed, not a catch-all, so a new cause or
        // status must be decided here.
        (Cause::Path(_), Queued | Completed | NeedsAttention | TakenOver)
        | (
            Cause::Stopped
            | Cause::TurnedOff
            | Cause::Replaced
            | Cause::Deleted
            | Cause::MovedOn,
            Completed | NeedsAttention | TakenOver,
        )
        | (Cause::Abandoned(_), Queued | Completed | NeedsAttention | TakenOver)
        | (Cause::TakenOver, Queued | Completed | TakenOver) => None,
    }
}

/// What ending a run did.
pub(crate) struct Ended {
    /// The Chats of the agents that were working in it, for the host to interrupt.
    pub chats: Vec<String>,
}

/// What ending runs asks of the rest of the Workspace, gathered so that ending many
/// runs does it once: the inbox is scanned for every run that needs the person, not
/// once per run, and the answered runs are updated together.
#[derive(Default)]
struct Reactions {
    /// Runs that ended needing the person, so their ticket's inbox says so.
    announce: Vec<String>,
    /// Runs that ended already answered.
    answered: Vec<String>,
}

impl Reactions {
    fn add(&mut self, run_id: &str, reaction: Reaction) {
        match reaction {
            Reaction::Announce => self.announce.push(run_id.to_owned()),
            Reaction::Answered => self.answered.push(run_id.to_owned()),
            Reaction::Quiet => {}
        }
    }

    fn apply(self, connection: &Connection) -> Result<(), Error> {
        if !self.announce.is_empty() {
            announce_runs(connection, &self.announce)?;
        }
        if !self.answered.is_empty() {
            let ids = serde_json::to_string(&self.answered)?;
            connection
                .prepare_cached(
                    "UPDATE automation_runs SET attention_cleared = ?2
                     WHERE attention_cleared = 0 AND id IN (SELECT value FROM json_each(?1))",
                )?
                .execute(params![&ids, DISMISSED])?;
            connection
                .prepare_cached(
                    "UPDATE inbox_entries SET read = 1
                     WHERE kind = 'automation_run' AND read = 0 AND from_value IN (SELECT value FROM json_each(?1))",
                )?
                .execute([&ids])?;
        }
        Ok(())
    }
}

/// Stop and Turn off used to ask for attention. Keep the run and its history.
pub(crate) fn clear_deliberate_stops(connection: &Connection) -> Result<(), Error> {
    let mut statement = connection.prepare(
        "SELECT id FROM automation_runs WHERE status = 'needs_attention'
         AND attention_cleared = 0 AND reason IN (?1, ?2, ?3)",
    )?;
    let answered = statement
        .query_map(params![STOPPED, TURNED_OFF, DELETED], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    Reactions {
        announce: Vec::new(),
        answered,
    }
    .apply(connection)
}

fn complete_steps(connection: &Connection, run_id: &str) -> Result<(), Error> {
    connection.execute(
        &format!("UPDATE automation_run_steps SET status = 'completed', ended_at = {NOW} WHERE run_id = ?1 AND status = 'running'"),
        [run_id],
    )?;
    Ok(())
}

/// Workflow step Chats belong to a run only while it is active.
fn release_step_chats(connection: &Connection, run_ids: &[&str]) -> Result<(), Error> {
    let run_ids = serde_json::to_string(run_ids)?;
    let chats = connection
        .prepare_cached(
            "SELECT DISTINCT r.id, c.id FROM automation_runs r
             JOIN automation_run_steps s ON s.run_id = r.id
             JOIN chats c ON c.id = s.chat_id AND c.automation_run_id = r.id
             WHERE (r.step_id IS NOT NULL OR r.plan_id IS NOT NULL) AND r.id IN (SELECT value FROM json_each(?1))",
        )?
        .query_map([run_ids], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if !chats.is_empty() {
        crate::dispatch::before_authority_change(connection)?;
    }
    for (run_id, chat_id) in chats {
        crate::chats::set_aside_run_prompts(connection, &chat_id, &run_id, None)?;
        connection.execute(
            "UPDATE chats SET automation_run_id = NULL WHERE id = ?1",
            [&chat_id],
        )?;
        crate::chats::log(connection, &chat_id, "chat", &chat_id)?;
    }
    Ok(())
}

/// Ends the run `run_id` for `cause`, or returns `None` and changes nothing when the
/// cause cannot end a run in its status.
pub(crate) fn end(
    connection: &Connection,
    run_id: &str,
    cause: Cause,
) -> Result<Option<Ended>, Error> {
    let mut reactions = Reactions::default();
    let ended = end_without_reacting(connection, run_id, cause, &mut reactions)?;
    reactions.apply(connection)?;
    Ok(ended)
}

/// Ends the run, leaving what it asks of the rest of the Workspace in `reactions`.
fn end_without_reacting(
    connection: &Connection,
    run_id: &str,
    cause: Cause,
    reactions: &mut Reactions,
) -> Result<Option<Ended>, Error> {
    let (status, reported): (String, bool) = connection
        .query_row(
            "SELECT status, outcome IS NOT NULL FROM automation_runs WHERE id = ?1",
            [run_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Error::AutomationRunNotFound(run_id.to_owned()),
            error => error.into(),
        })?;
    let Some(ending) = decide(named(status)?, reported, cause) else {
        return Ok(None);
    };
    let chats = {
        let mut statement = connection.prepare(
            "SELECT chat_id FROM automation_run_steps WHERE run_id = ?1 AND status = 'running' AND chat_id IS NOT NULL",
        )?;
        statement
            .query_map([run_id], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?
    };
    if !chats.is_empty() {
        crate::dispatch::before_authority_change(connection)?;
    }
    match &ending.step {
        StepFate::Recorded => {}
        StepFate::Fails(reason) => {
            connection.execute(
                &format!("UPDATE automation_run_steps SET status = 'failed', reason = ?2, ended_at = {NOW} WHERE run_id = ?1 AND status = 'running'"),
                params![run_id, reason],
            )?;
        }
        StepFate::Completes => {
            complete_steps(connection, run_id)?;
        }
    }
    // A run the person took over from Needs attention keeps the time it ended.
    let ended_at = match cause {
        Cause::TakenOver => format!("COALESCE(ended_at, {NOW})"),
        Cause::Path(_)
        | Cause::Stopped
        | Cause::TurnedOff
        | Cause::Replaced
        | Cause::Deleted
        | Cause::MovedOn
        | Cause::Abandoned(_) => NOW.to_owned(),
    };
    connection.execute(
        &format!("UPDATE automation_runs SET status = ?2, reason = ?3, ended_at = {ended_at} WHERE id = ?1"),
        params![run_id, ending.status.as_str(), ending.reason],
    )?;
    release_step_chats(connection, &[run_id])?;
    // A ticket that moved on needs no word; anything else tells other computers.
    if !matches!(cause, Cause::MovedOn) {
        crate::workflow_runs::note_stopped(connection, &[run_id])?;
    }
    reactions.add(run_id, ending.reaction);
    Ok(Some(Ended { chats }))
}

/// Ends each of the runs `ids` for `cause` that it can end. Returns how many ended
/// and the Chats of the agents that were working in them. What the runs ask of the
/// rest of the Workspace (the inbox, the answered runs) is done once, after them all,
/// so ending many runs does not scan the Workspace for each one.
pub(crate) fn end_each(
    connection: &Connection,
    ids: &[String],
    cause: Cause,
) -> Result<(usize, Vec<String>), Error> {
    match ids {
        [] => return Ok((0, Vec::new())),
        [id] => {
            return Ok(end(connection, id, cause)?
                .map_or_else(|| (0, Vec::new()), |ended| (1, ended.chats)));
        }
        _ => {}
    }

    let ids_json = serde_json::to_string(ids)?;
    let mut statuses: HashMap<String, (String, bool)> = HashMap::with_capacity(ids.len());
    {
        let mut statement = connection.prepare_cached(
            "SELECT id, status, outcome IS NOT NULL FROM automation_runs
             WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&ids_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, String>(1)?, row.get::<_, bool>(2)?),
            ))
        })? {
            let (id, status) = row?;
            statuses.insert(id, status);
        }
    }

    let mut reactions = Reactions::default();
    let mut decided: Vec<(&str, Ending)> = Vec::new();
    for id in ids {
        let Some((status, reported)) = statuses.get(id.as_str()).cloned() else {
            return Err(Error::AutomationRunNotFound(id.clone()));
        };
        let Some(ending) = decide(named(status)?, reported, cause) else {
            continue;
        };
        statuses.insert(id.clone(), (ending.status.as_str().to_owned(), reported));
        reactions.add(id, ending.reaction);
        decided.push((id.as_str(), ending));
    }

    if decided.is_empty() {
        return Ok((0, Vec::new()));
    }

    let decided_ids: Vec<&str> = decided.iter().map(|(id, _)| *id).collect();
    let decided_json = serde_json::to_string(&decided_ids)?;
    let mut chats_by_run: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT run_id, chat_id FROM automation_run_steps
             WHERE run_id IN (SELECT value FROM json_each(?1))
               AND status = 'running' AND chat_id IS NOT NULL",
        )?;
        for row in statement.query_map([&decided_json], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (run_id, chat_id) = row?;
            chats_by_run.entry(run_id).or_default().push(chat_id);
        }
    }

    let mut chats = Vec::new();
    for &(run_id, _) in &decided {
        if let Some(run_chats) = chats_by_run.remove(run_id) {
            chats.extend(run_chats);
        }
    }

    let mut step_fails_by_reason: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut run_updates_by_outcome: BTreeMap<(&'static str, Option<String>), Vec<&str>> =
        BTreeMap::new();
    let count = decided.len();
    for (run_id, ending) in decided {
        match ending.step {
            StepFate::Recorded => {}
            StepFate::Fails(reason) => {
                step_fails_by_reason.entry(reason).or_default().push(run_id);
            }
            StepFate::Completes => complete_steps(connection, run_id)?,
        }
        run_updates_by_outcome
            .entry((ending.status.as_str(), ending.reason))
            .or_default()
            .push(run_id);
    }

    if !step_fails_by_reason.is_empty() {
        let sql = format!(
            "UPDATE automation_run_steps SET status = 'failed', reason = ?2, ended_at = {NOW}
             WHERE run_id IN (SELECT value FROM json_each(?1)) AND status = 'running'"
        );
        let mut statement = connection.prepare_cached(&sql)?;
        for (reason, run_ids) in step_fails_by_reason {
            let run_ids_json = serde_json::to_string(&run_ids)?;
            statement.execute(params![run_ids_json, reason])?;
        }
    }

    let run_sql = match cause {
        Cause::TakenOver => format!(
            "UPDATE automation_runs SET status = ?2, reason = ?3, ended_at = COALESCE(ended_at, {NOW})
             WHERE id IN (SELECT value FROM json_each(?1))"
        ),
        Cause::Path(_)
        | Cause::Stopped
        | Cause::TurnedOff
        | Cause::Replaced
        | Cause::Deleted
        | Cause::MovedOn
        | Cause::Abandoned(_) => format!(
            "UPDATE automation_runs SET status = ?2, reason = ?3, ended_at = {NOW}
             WHERE id IN (SELECT value FROM json_each(?1))"
        ),
    };
    {
        let mut statement = connection.prepare_cached(&run_sql)?;
        for ((status, reason), run_ids) in run_updates_by_outcome {
            let run_ids_json = serde_json::to_string(&run_ids)?;
            statement.execute(params![run_ids_json, status, reason])?;
        }
    }

    release_step_chats(connection, &decided_ids)?;
    // A ticket that moved on needs no word; anything else tells other computers.
    if !matches!(cause, Cause::MovedOn) {
        crate::workflow_runs::note_stopped(connection, &decided_ids)?;
    }
    reactions.apply(connection)?;
    Ok((count, chats))
}
