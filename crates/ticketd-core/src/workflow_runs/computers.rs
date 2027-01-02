//! One ticket, two computers. A step's Agent starts where the ticket was moved, so two
//! computers that act before they sync can each have one. Every rule about that is
//! here: what this computer hears of the others, and what it does about it.
//!
//! The others say where an Agent works with the entry "Started work" on the ticket,
//! and that it is over with a later one.

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, TicketWorkAction};

use super::step::StepRun;

/// Ends the entry of a start that takes a ticket over from the computer it names.
const TOOK_OVER: &str = " · took over from ";

/// The words of the entry a start writes. One the person pressed while another
/// computer had the ticket says so, and that computer stops when it reads it.
pub(super) fn start_words(
    connection: &Connection,
    ticket: &str,
    since: &str,
    step: &str,
    by_hand: bool,
) -> Result<String, Error> {
    let from = match by_hand {
        true => elsewhere(connection, ticket, since)?,
        false => None,
    };
    Ok(match from {
        Some((computer, _)) => format!("Started work · {step}{TOOK_OVER}{computer}"),
        None => format!("Started work · {step}"),
    })
}

/// The computer that says its Agent works on the ticket in this visit, and when it
/// last said so, when it is not this one.
pub(super) fn elsewhere(
    connection: &Connection,
    ticket: &str,
    since: &str,
) -> Result<Option<(String, String)>, Error> {
    let here = crate::sync::known_desktop_name(connection)?;
    let latest: Option<(String, Option<String>, String)> = connection
        .prepare_cached(
            "SELECT work_action, device_label, created_at FROM record_origins
              WHERE ticket_id = ?1 AND kind = 'activity' AND work_action IS NOT NULL
                AND julianday(created_at) >= julianday(?2)
                AND (device_label IS NOT ?3 OR work_action = ?4)
              ORDER BY julianday(created_at) DESC, rowid DESC LIMIT 1",
        )?
        .query_row(
            params![ticket, since, here, TicketWorkAction::Finish.key()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(match (latest, here) {
        (Some((action, Some(computer), at)), Some(here))
            if action != TicketWorkAction::Finish.key() && computer != here =>
        {
            Some((computer, at))
        }
        _ => None,
    })
}

/// Whether the news of another computer is older than the Agent's own time limit.
pub(super) fn silent(connection: &Connection, last: &str, minutes: u32) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached("SELECT COALESCE(julianday('now') - julianday(?1) > ?2 / 1440.0, 0)")?
        .query_row(params![last, minutes], |row| row.get(0))?)
}

/// Whether another computer has already started an Agent for this visit. Nothing
/// starts one a second time by itself, whether that work is over or not.
pub(super) fn started_elsewhere(
    connection: &Connection,
    ticket: &str,
    since: &str,
) -> Result<bool, Error> {
    let Some(here) = crate::sync::known_desktop_name(connection)? else {
        return Ok(false);
    };
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM record_origins
              WHERE ticket_id = ?1 AND kind = 'activity' AND work_action = ?2
                AND device_label <> ?3 AND julianday(created_at) >= julianday(?4))",
        )?
        .query_row(
            params![ticket, TicketWorkAction::Start.key(), here, since],
            |row| row.get(0),
        )?)
}

/// Whether the Agent at work here gives way to one on another computer, in the same
/// visit: the person started it there, or both computers started it by themselves, as
/// after a source moved the ticket on both, and the other one was first.
pub(super) fn gives_way(
    connection: &Connection,
    run: &StepRun,
    since: &str,
) -> Result<bool, Error> {
    let (Some(started), Some(here)) = (
        run.started_at.as_deref(),
        crate::sync::known_desktop_name(connection)?,
    ) else {
        return Ok(false);
    };
    let taken: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM record_origins o JOIN activities a ON a.id = o.record_id
              WHERE o.ticket_id = ?1 AND o.kind = 'activity' AND o.work_action = ?2
                AND o.device_label <> ?3 AND julianday(o.created_at) > julianday(?4)
                AND substr(a.brief, -length(?5)) = ?5)",
        )?
        .query_row(
            params![
                run.ticket,
                TicketWorkAction::Start.key(),
                here,
                started,
                format!("{TOOK_OVER}{here}")
            ],
            |row| row.get(0),
        )?;
    if taken || run.by_hand {
        return Ok(taken);
    }
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM record_origins o
              WHERE o.ticket_id = ?1 AND o.kind = 'activity' AND o.work_action = ?2
                AND o.device_label <> ?3 AND julianday(o.created_at) >= julianday(?5)
                AND (julianday(o.created_at) < julianday(?4)
                     OR (julianday(o.created_at) = julianday(?4) AND o.device_label < ?3))
                AND NOT EXISTS(SELECT 1 FROM record_origins over
                      WHERE over.ticket_id = ?1 AND over.kind = 'activity'
                        AND over.work_action = ?6 AND over.device_label = o.device_label
                        AND julianday(over.created_at) > julianday(o.created_at)))",
        )?
        .query_row(
            params![
                run.ticket,
                TicketWorkAction::Start.key(),
                here,
                started,
                since,
                TicketWorkAction::Finish.key()
            ],
            |row| row.get(0),
        )?)
}

/// Whether two computers moved the ticket and the person has not yet chosen, in Needs
/// review, which move counts.
pub(super) fn contested_sql(ticket: &str) -> String {
    format!(
        "EXISTS(SELECT 1 FROM sync_conflicts c WHERE c.kind = 'ticket' AND c.id = {ticket}
                  AND c.field IN ('status', 'project_status', 'status_visit'))"
    )
}

pub(super) fn contested(connection: &Connection, ticket: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(&format!("SELECT {}", contested_sql("?1")))?
        .query_row([ticket], |row| row.get(0))?)
}

/// Both computers moved the ticket to the same step, and an Agent here was started
/// for this computer's move, which has no result yet: the move that synced first
/// counts, and nobody is asked.
pub(crate) fn first_move_wins(
    connection: &Connection,
    ticket: &str,
    visit: &str,
) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM automation_runs r
               WHERE r.ticket_id = ?1 AND r.visit = ?2 AND r.step_id IS NOT NULL
                 AND r.status IN ('queued', 'running') AND r.outcome IS NULL)
             AND NOT EXISTS(SELECT 1 FROM record_origins o
               WHERE o.id = ?2 AND o.workflow_outcome IS NOT NULL)",
        )?
        .query_row(params![ticket, visit], |row| row.get(0))?)
}

/// The latest move of the ticket into this step, whichever computer made it: its
/// visit. `None` for a step that no recorded move names.
pub(crate) fn move_into(
    connection: &Connection,
    ticket: &str,
    status: &str,
    step: Option<&str>,
) -> Result<Option<String>, Error> {
    let Some(step) = step else {
        return Ok(None);
    };
    Ok(connection
        .prepare_cached(
            "SELECT o.id FROM record_origins o
              WHERE o.ticket_id = ?1 AND o.kind = 'status' AND o.to_status = ?2
                AND o.to_status_id = ?3
              ORDER BY julianday(o.created_at) DESC, o.rowid DESC LIMIT 1",
        )?
        .query_row(params![ticket, status, step], |row| row.get(0))
        .optional()?)
}
