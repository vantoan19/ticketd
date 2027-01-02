//! A step that belongs to nobody: its ticket waits for the tickets that block it, goes
//! on when the last of them is Done, and comes back if one of them opens again.
//!
//! The move is made in the write that closes or reopens the blocker, so it also happens
//! when a command does that and the app is closed. Workspace sync brings changes that no
//! write here saw; for those [`from_sync`] asks the same questions, and only the computer
//! that closed or reopened the blocker moves. Everything two computers could both decide
//! is in this file.

use rusqlite::{Connection, OptionalExtension, params};

use crate::events::{WorkspaceActor, WorkspaceEvent, WorkspaceEventType};
use crate::ticket_change::{Mode, edit};
use crate::workflows::{OutcomeWay, TicketPlace};
use crate::write_scope::{self, WriteScope};
use crate::{
    Error, Status, StepWho, TakeWorkflowOutcome, Ticket, TicketPatch, WaitedFor, WorkflowWay,
    read_ticket,
};

use super::step::Reason;

/// Follows the blockers that this write closed or reopened. Called as a write ends.
pub(crate) fn follow_blockers(connection: &Connection, head: i64) -> Result<(), Error> {
    let moved = connection
        .prepare_cached(
            "SELECT ticket_id, json_extract(previous, '$.status') = 'Done' FROM workspace_events e
              WHERE id > ?1 AND type = 'ticket.status_changed' AND actor <> 'workspace_sync'
                AND (json_extract(previous, '$.status') = 'Done')
                    <> (json_extract(current, '$.status') = 'Done')
                AND EXISTS(SELECT 1 FROM dependencies d WHERE d.blocker_id = e.ticket_id)
              ORDER BY id",
        )?
        .query_map([head], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(String, bool)>, _>>()?;
    for (blocker, reopened) in moved {
        let closer = moved_by(connection, &blocker)?.and_then(|moved| moved.agent);
        for ticket in dependents(connection, &blocker)? {
            if reopened {
                apart(connection, |scope| come_back(scope, &ticket, &blocker))?;
            } else {
                apart(connection, |scope| go_on(scope, &ticket, closer.as_deref()))?;
            }
        }
    }
    Ok(())
}

/// The same for what Workspace sync brought after `cursor`: a blocker closed or reopened
/// here, whose ticket reached its step on another computer that had not heard of it.
pub(super) fn from_sync(scope: &WriteScope<'_>, cursor: i64) -> Result<(), Error> {
    let mut tickets = std::collections::BTreeSet::new();
    let mut after = cursor;
    loop {
        let events: Vec<WorkspaceEvent> = crate::events::after(scope, after, 500)?;
        let Some(last) = events.last() else { break };
        after = last.id;
        for event in events {
            // The entry for a changed list of blockers, which changes no status.
            if event.actor == WorkspaceActor::WorkspaceSync
                && event.kind == WorkspaceEventType::TicketUpdated
            {
                tickets.insert(event.ticket_id);
            } else if event.actor == WorkspaceActor::WorkspaceSync
                && matches!(
                    event.kind,
                    WorkspaceEventType::TicketCreated | WorkspaceEventType::TicketStatusChanged
                )
            {
                tickets.extend(dependents(scope, &event.ticket_id)?);
                tickets.insert(event.ticket_id);
            }
        }
    }
    let Some(here) = crate::sync::known_desktop_name(scope)? else {
        return Ok(());
    };
    for ticket in tickets {
        // Nothing moves a ticket while the person still has to choose where it is.
        if super::computers::contested(scope, &ticket)? {
            continue;
        }
        if let Some(waited) = waited(scope, &ticket)? {
            for blocker in &waited.tickets {
                let open = status_of(scope, blocker)?.is_some_and(|status| status != Status::Done);
                if open && moved_by(scope, blocker)?.is_some_and(|moved| moved.on(&here)) {
                    apart(scope, |scope| come_back(scope, &ticket, blocker))?;
                }
            }
        }
        if closed_here(scope, &ticket, &here)? {
            apart(scope, |scope| go_on(scope, &ticket, None))?;
        }
    }
    Ok(())
}

/// Whether the last blocker of this ticket was closed on this computer, later than the
/// person put the ticket where it is. An Agent could only send it while one was open.
fn closed_here(connection: &Connection, ticket: &str, here: &str) -> Result<bool, Error> {
    let blockers = connection
        .prepare_cached(
            "SELECT b.id FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
              WHERE d.dependent_id = ?1 AND b.trashed = 0",
        )?
        .query_map([ticket], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut last: Option<Moved> = None;
    for blocker in blockers {
        let Some(moved) = moved_by(connection, &blocker)? else {
            return Ok(false);
        };
        if last.as_ref().is_none_or(|last| moved.at > last.at) {
            last = Some(moved);
        }
    }
    let (Some(last), Some(arrived)) = (last, moved_by(connection, ticket)?) else {
        return Ok(false);
    };
    Ok(last.on(here) && (arrived.agent.is_some() || last.at > arrived.at))
}

/// Makes one move on its own. A move that a rule refuses is left out and noted: it
/// never takes back the change to the blocker. A database that fails does.
fn apart(
    connection: &Connection,
    change: impl FnOnce(&WriteScope<'_>) -> Result<(), Error>,
) -> Result<(), Error> {
    match write_scope::run(connection, change) {
        Err(error @ Error::Database(_)) => Err(error),
        Err(error) => {
            tracing::warn!(%error, "a waiting ticket stayed where it was");
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

fn dependents(connection: &Connection, blocker: &str) -> Result<Vec<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT dependent_id FROM dependencies WHERE blocker_id = ?1")?
        .query_map([blocker], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn status_of(connection: &Connection, ticket: &str) -> Result<Option<Status>, Error> {
    let status: Option<String> = connection
        .prepare_cached("SELECT status FROM tickets WHERE id = ?1 AND trashed = 0")?
        .query_row([ticket], |row| row.get(0))
        .optional()?;
    Ok(status.map(|status| status.parse()).transpose()?)
}

/// The latest move of a ticket: when, from which computer, and by which Agent.
struct Moved {
    at: String,
    computer: Option<String>,
    agent: Option<String>,
}

impl Moved {
    fn on(&self, computer: &str) -> bool {
        self.computer.as_deref() == Some(computer)
    }
}

fn moved_by(connection: &Connection, ticket: &str) -> Result<Option<Moved>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(o.created_at, h.timestamp), o.device_label, h.editing_agent
               FROM ticket_history h LEFT JOIN record_origins o ON o.id = h.origin_id
              WHERE h.ticket_id = ?1 AND h.kind = 'status'
              ORDER BY h.number DESC LIMIT 1",
        )?
        .query_row([ticket], |row| {
            Ok(Moved {
                at: row.get(0)?,
                computer: row.get(1)?,
                agent: row
                    .get::<_, Option<String>>(2)?
                    .filter(|agent| agent != "local-person"),
            })
        })
        .optional()?)
}

/// The ticket, if it can move: not in Trash, its Project not archived.
fn live(connection: &Connection, ticket: &str) -> Result<Option<Ticket>, Error> {
    match super::start::live(connection, ticket)? {
        Some(reference) => Ok(Some(read_ticket(connection, &reference)?)),
        None => Ok(None),
    }
}

/// A closed step has no holder either, but nothing waits there.
fn nobody(place: &TicketPlace) -> bool {
    matches!(place.step.who, Some(StepWho::Nobody))
        && matches!(
            place.step.kind,
            Status::Todo | Status::InProgress | Status::InReview
        )
}

/// The one way on of a step that belongs to nobody.
fn way_on(ways: &[WorkflowWay]) -> Option<&WorkflowWay> {
    let mut on = ways.iter().filter(|way| {
        matches!(way.way, OutcomeWay::On | OutcomeWay::End)
            && !matches!(way.to.kind, Status::Canceled | Status::Duplicate)
    });
    match (on.next(), on.next()) {
        (Some(way), None) => Some(way),
        // Its only outcome, wherever that stands among the steps.
        (None, _) => match ways {
            [way] if way.way == OutcomeWay::Back => Some(way),
            _ => None,
        },
        _ => None,
    }
}

/// Moves a waiting ticket on once every ticket that blocks it is Done. It moves as if
/// whoever closed the last of them had moved it.
fn go_on(scope: &WriteScope<'_>, ticket: &str, closer: Option<&str>) -> Result<(), Error> {
    let Some(ticket) = live(scope, ticket)? else {
        return Ok(());
    };
    let Some((place, visit)) = ticket
        .place
        .as_ref()
        .filter(|place| nobody(place))
        .and_then(|place| Some((place, place.visit.as_ref()?)))
    else {
        return Ok(());
    };
    let blockers: Vec<_> = ticket
        .prerequisites
        .iter()
        .filter(|blocker| !blocker.trashed)
        .collect();
    if blockers.is_empty() || blockers.iter().any(|blocker| blocker.unresolved) {
        return Ok(());
    }
    let Some(way) = way_on(&place.ways) else {
        return Ok(());
    };
    let mut tickets = Vec::with_capacity(blockers.len());
    for blocker in &blockers {
        tickets.push(crate::relationships::id(scope, &blocker.reference)?);
    }
    edit(
        scope,
        &ticket.reference,
        &TicketPatch {
            editing_agent: closer.map(str::to_owned),
            outcome: Some(TakeWorkflowOutcome {
                visit: Some(visit.id.clone()),
                outcome: Some(way.outcome.clone()),
                words: None,
                basis: None,
            }),
            ..Default::default()
        },
        Mode::FinishWorkflowWork { check_counts: None },
    )?;
    mark(
        scope,
        &ticket.id,
        &WaitedFor {
            at: place.step.id.clone(),
            tickets,
        },
    )
}

/// Brings a ticket back to where it waited when one of those tickets opens again,
/// unless it has moved further. Its Agent stops as for any move away.
fn come_back(scope: &WriteScope<'_>, ticket: &str, blocker: &str) -> Result<(), Error> {
    let Some(waited) = waited(scope, ticket)? else {
        return Ok(());
    };
    if !waited.tickets.iter().any(|waited| waited == blocker) {
        return Ok(());
    }
    let Some(ticket) = live(scope, ticket)? else {
        return Ok(());
    };
    if ticket
        .place
        .as_ref()
        .is_none_or(|place| place.step.id == waited.at)
    {
        return Ok(());
    }
    edit(
        scope,
        &ticket.reference,
        &TicketPatch {
            project_status: Some(waited.at),
            ..Default::default()
        },
        // A move back that is no result of the step it leaves.
        Mode::CheckAgain,
    )?;
    Ok(())
}

/// What the ticket waited for, when its latest move is the one that let it go on.
pub(super) fn waited(connection: &Connection, ticket: &str) -> Result<Option<WaitedFor>, Error> {
    let waited: Option<String> = connection
        .prepare_cached(
            "SELECT json_extract(o.workflow_outcome, '$.waited')
               FROM ticket_history h LEFT JOIN record_origins o ON o.id = h.origin_id
              WHERE h.ticket_id = ?1 AND h.kind = 'status'
              ORDER BY h.number DESC LIMIT 1",
        )?
        .query_row([ticket], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(waited
        .map(|waited| serde_json::from_str(&waited))
        .transpose()?)
}

/// Writes on the latest move, which syncs, what the ticket waited for.
pub(super) fn mark(connection: &Connection, ticket: &str, waited: &WaitedFor) -> Result<(), Error> {
    connection.execute(
        "UPDATE record_origins SET workflow_outcome = json_set(workflow_outcome, '$.waited', json(?2))
          WHERE id = (SELECT origin_id FROM ticket_history
                       WHERE ticket_id = ?1 AND kind = 'status' ORDER BY number DESC LIMIT 1)
            AND workflow_outcome IS NOT NULL",
        params![ticket, serde_json::to_string(waited)?],
    )?;
    Ok(())
}

/// What the Agent that the ticket went on to is told first.
pub(super) fn gone_on_words(
    connection: &Connection,
    ticket: &Ticket,
    check: bool,
) -> Result<Option<String>, Error> {
    let Some(waited) = waited(connection, &ticket.id)? else {
        return Ok(None);
    };
    let references: Vec<&str> = ticket
        .prerequisites
        .iter()
        .filter(|blocker| !blocker.trashed && !blocker.unresolved)
        .map(|blocker| blocker.reference.as_str())
        .collect();
    if references.is_empty() || waited.tickets.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "{} {} done, so this {} goes on.",
        references.join(" and "),
        if references.len() == 1 { "is" } else { "are" },
        if check { "check" } else { "ticket" },
    )))
}

/// Why a ticket at a step of nobody needs the person, if it does. While open tickets
/// block it there is nothing to say.
pub(super) fn why_held(ticket: &Ticket) -> Option<Reason> {
    let place = ticket.place.as_ref().filter(|place| nobody(place))?;
    let blockers = || {
        ticket
            .prerequisites
            .iter()
            .filter(|blocker| !blocker.trashed)
    };
    let ended: Vec<String> = blockers()
        .filter(|blocker| matches!(blocker.status, Status::Canceled | Status::Duplicate))
        .map(|blocker| blocker.reference.clone())
        .collect();
    if !ended.is_empty() {
        Some(Reason::BlockerEnded { tickets: ended })
    } else if !blockers().any(|blocker| blocker.unresolved) {
        Some(Reason::NothingBlocks)
    } else if way_on(&place.ways).is_none() {
        Some(Reason::NoWayOn)
    } else {
        None
    }
}

/// An Agent sends a ticket to wait only for a ticket that can still be Done. A person's
/// own move there waits for the person.
pub(crate) fn guard_waiting(
    connection: &Connection,
    ticket: (&str, &str),
    step: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let (id, reference) = ticket;
    if crate::history::clean_agent(agent).is_none()
        && crate::chats::writer_chat(connection)?.is_none()
    {
        return Ok(());
    }
    let name: Option<String> = connection
        .prepare_cached(
            "SELECT s.name FROM project_statuses s JOIN workflow_steps w ON w.status_id = s.id
              WHERE s.id = ?2 AND json_extract(w.who, '$.kind') = 'nobody'
                AND s.kind IN ('Todo', 'In progress', 'In review')
                AND NOT EXISTS(SELECT 1 FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
                     WHERE d.dependent_id = ?1 AND b.trashed = 0
                       AND b.status NOT IN ('Done', 'Canceled', 'Duplicate'))",
        )?
        .query_row(params![id, step], |row| row.get(0))
        .optional()?;
    match name {
        None => Ok(()),
        Some(name) => Err(Error::ProjectStatus(format!(
            "{reference} can't wait at {name}: no open ticket blocks it. Link the ticket that has \
             to be Done first with ticketd add-dependency BLOCKER {reference}, then try again, or \
             choose another result."
        ))),
    }
}
