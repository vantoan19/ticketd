//! Agents that start by themselves. A step's switch belongs to this computer, and a
//! start is made where the move was made, once for each visit. Everything that keeps
//! an Agent from starting by itself is here; the rule about one start for each visit
//! is also a unique index.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::automation_endings::{Cause, end};
use crate::automation_runs::{DISMISSED, NOW};
use crate::events::{WorkspaceActor, WorkspaceEvent, WorkspaceEventType};
use crate::format::{ChangeToken::Moves, Table, named::Migration};
use crate::{
    Error, StepAccess, StepStarts, StepWho, Ticket, TicketWorkAction, Workspace, read_ticket,
    write_scope,
};

use super::check;
use super::computers;
use super::step::{Reason, definition, runs_unattended, step_agent};
use super::waiting;

/// Starts at one step without the person in between, after which the ticket waits.
const STARTS_WITHOUT_A_PERSON: i64 = 3;
/// A ticket this many Agents removed from a person's own waits for the person.
const AGENT_MADE_DEPTH: i64 = 2;
/// A plain move back within the time Undo is shown is an Undo.
const UNDO_SHOWN_SECONDS: i64 = 10;
/// How long a start waits, so that Undo still keeps it from happening.
pub(super) const UNDO_SECONDS: i64 = 5;

pub(crate) const STEP_STARTS: Migration = Migration {
    id: "workflows.step-starts",
    requires: &["workflows.agent-steps"],
    apply: migrate,
    tables: &[
        Table::omitted(
            "step_starts",
            "the steps whose Agent starts by itself on this computer",
            Moves,
        ),
        Table::omitted(
            "step_arrivals",
            "how far this computer has read its moves for Agent starts",
            Moves,
        ),
        Table::omitted(
            "step_born",
            "how many Agents stand between a ticket an Agent made and a person",
            Moves,
        ),
    ],
};

fn migrate(transaction: &Transaction<'_>) -> Result<(), Error> {
    // Tickets already at a step stay as they are: reading begins at the newest event.
    transaction.execute_batch(
        "CREATE TABLE step_starts (
            step_id TEXT PRIMARY KEY,
            agent_id TEXT NOT NULL,
            access TEXT NOT NULL,
            after_event INTEGER NOT NULL
        );
        CREATE TABLE step_arrivals (id INTEGER PRIMARY KEY CHECK (id = 1), cursor INTEGER NOT NULL);
        CREATE TABLE step_born (
            ticket_id TEXT PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
            depth INTEGER NOT NULL
        );
        -- Checks, results and starts ask for one ticket's records, a Board for hundreds.
        CREATE INDEX record_origins_by_ticket ON record_origins(ticket_id, created_at);",
    )?;
    let head = crate::events::head(transaction)?;
    transaction.execute(
        "INSERT INTO step_arrivals (id, cursor) VALUES (1, ?1)",
        [head],
    )?;
    crate::change_token::track(transaction, "step_starts")
}

/// A restored Workspace keeps this computer's switches, not the backup's, reads moves
/// from the newest one on, and starts nothing it had queued.
pub(crate) fn retain(restored: &Connection, current: &Connection) -> Result<(), Error> {
    if !crate::backup::table_exists(restored, "step_starts")? {
        return Ok(());
    }
    let head = crate::events::head(restored)?;
    restored.execute("DELETE FROM step_starts", [])?;
    restored.execute("UPDATE step_arrivals SET cursor = ?1", [head])?;
    restored.execute(
        "UPDATE automation_runs SET status = 'needs_attention', attention_cleared = ?1
          WHERE step_id IS NOT NULL AND status = 'queued'",
        [DISMISSED],
    )?;
    if !crate::backup::table_exists(current, "step_starts")? {
        return Ok(());
    }
    let mut statement = current.prepare("SELECT step_id, agent_id, access FROM step_starts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        restored.execute(
            "INSERT INTO step_starts (step_id, agent_id, access, after_event)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                head
            ],
        )?;
    }
    Ok(())
}

fn rank(access: StepAccess) -> u8 {
    match access {
        StepAccess::Read => 0,
        StepAccess::Check => 1,
        StepAccess::Edit => 2,
    }
}

/// The Agent and access of a step that is set to start by itself.
fn by_itself(who: Option<&StepWho>) -> Option<(&str, StepAccess)> {
    match who {
        Some(StepWho::Agent {
            agent,
            starts: StepStarts::ByItself,
            access,
            ..
        }) => Some((agent, *access)),
        _ => None,
    }
}

fn step_who(connection: &Connection, step: &str) -> Result<Option<StepWho>, Error> {
    let who: Option<String> = connection
        .prepare_cached("SELECT who FROM workflow_steps WHERE status_id = ?1")?
        .query_row([step], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(who.map(|who| serde_json::from_str(&who)).transpose()?)
}

/// Switched on here, for this Agent, with at least this access. Returns the event
/// after which moves count.
fn switched_on(
    connection: &Connection,
    step: &str,
    agent: &str,
    access: StepAccess,
) -> Result<Option<i64>, Error> {
    let found: Option<(String, i64)> = connection
        .prepare_cached(
            "SELECT access, after_event FROM step_starts WHERE step_id = ?1 AND agent_id = ?2",
        )?
        .query_row(params![step, agent], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((allowed, after)) = found else {
        return Ok(None);
    };
    let allowed: StepAccess = serde_json::from_str(&allowed)?;
    Ok((rank(access) <= rank(allowed)).then_some(after))
}

/// Whether the step starts its Agent by itself on this computer, as it is now.
pub(crate) fn on_here(connection: &Connection, step: &str) -> Result<bool, Error> {
    Ok(match by_itself(step_who(connection, step)?.as_ref()) {
        Some((agent, access)) => switched_on(connection, step, agent, access)?.is_some(),
        None => false,
    })
}

/// Whether the runner has still to read how the ticket reached a step that is on here.
/// Until it has, nothing can be said about who starts.
pub(super) fn arriving(connection: &Connection, ticket: &str, step: &str) -> Result<bool, Error> {
    let unread: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workspace_events
              WHERE id > (SELECT cursor FROM step_arrivals) AND ticket_id = ?1
                AND type IN ('ticket.created', 'ticket.status_changed'))",
        )?
        .query_row([ticket], |row| row.get(0))?;
    Ok(unread && on_here(connection, step)?)
}

/// Whether `who` only gives the Agent of a step that is off here less access: that
/// chooses no start.
pub(crate) fn lowers_while_off(
    connection: &Connection,
    step: &str,
    who: &StepWho,
) -> Result<bool, Error> {
    let now = step_who(connection, step)?;
    Ok(match (by_itself(now.as_ref()), by_itself(Some(who))) {
        (Some((agent, access)), Some((same, less))) => {
            agent == same
                && rank(less) < rank(access)
                && switched_on(connection, step, agent, less)?.is_none()
        }
        _ => false,
    })
}

/// Switches the step on for the Agent and access it has now. A step that does not
/// start by itself is switched off.
pub(crate) fn follow_choice(connection: &Connection, step: &str) -> Result<(), Error> {
    match by_itself(step_who(connection, step)?.as_ref()) {
        Some((agent, access)) => {
            connection.execute(
                "INSERT INTO step_starts (step_id, agent_id, access, after_event)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(step_id) DO UPDATE SET agent_id = excluded.agent_id,
                   access = excluded.access, after_event = excluded.after_event
                 WHERE agent_id <> excluded.agent_id OR access <> excluded.access",
                params![
                    step,
                    agent,
                    serde_json::to_string(&access)?,
                    crate::events::head(connection)?
                ],
            )?;
            end_returns_not_allowed(connection)?;
        }
        None => switch_off(connection, step)?,
    }
    Ok(())
}

/// Nobody else starts here: what is in line ends without a word, work goes on.
pub(crate) fn switch_off(connection: &Connection, step: &str) -> Result<(), Error> {
    connection.execute("DELETE FROM step_starts WHERE step_id = ?1", [step])?;
    let queued = connection
        .prepare_cached(
            "SELECT id FROM automation_runs
              WHERE step_id = ?1 AND status = 'queued' AND by_hand = 0",
        )?
        .query_map([step], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for run in queued {
        end(connection, &run, Cause::TurnedOff)?;
    }
    end_returns_not_allowed(connection)
}

/// Whether a step that began this Agent on the ticket is still switched on here, with
/// at least this access.
pub(super) fn return_allowed(
    connection: &Connection,
    ticket: &str,
    agent: &str,
    access: StepAccess,
) -> Result<bool, Error> {
    Ok(began(connection, ticket, agent)?
        .into_iter()
        .any(|(allowed, _)| rank(access) <= rank(allowed)))
}

/// A start in line for work that came back to whoever has the ticket carries the
/// holder step's ID, so a switch that no longer allows it is found by its Agent.
fn end_returns_not_allowed(connection: &Connection) -> Result<(), Error> {
    let returns = connection
        .prepare_cached(
            "SELECT r.id, r.ticket_id, s.agent_id, s.access
               FROM automation_runs r
               JOIN workflow_step_runs s ON s.run_id = r.id
               JOIN workflow_steps w ON w.status_id = r.step_id
              WHERE r.status = 'queued' AND r.by_hand = 0 AND w.who = ?1",
        )?
        .query_map([serde_json::to_string(&StepWho::Holder)?], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (run, ticket, agent, access) in returns {
        if !return_allowed(connection, &ticket, &agent, serde_json::from_str(&access)?)? {
            end(connection, &run, Cause::TurnedOff)?;
        }
    }
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
// A step set to start its Agent by itself, as Settings → Automations lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepAutomation {
    pub step_id: String,
    pub step: String,
    pub workflow_id: String,
    pub workflow: String,
    pub agent: String,
    pub access: StepAccess,
    // Switched on for this computer, for this Agent with this access.
    pub on: bool,
    // The ordinary Automations that react to a ticket reaching this step.
    pub others: Vec<StepOtherAutomation>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepOtherAutomation {
    pub id: String,
    pub name: String,
}

impl Workspace {
    /// The steps set to start their Agent by itself, and whether they do so here.
    pub fn step_automations(&self) -> Result<Vec<StepAutomation>, Error> {
        self.read(|_| {
            let automations = self.automations()?;
            let mut found = Vec::new();
            for (workflow_id, workflow, step) in crate::workflows::every_step(&self.connection)? {
                let Some((agent, access)) = by_itself(step.who.as_ref()) else {
                    continue;
                };
                let on = switched_on(&self.connection, &step.id, agent, access)?.is_some();
                let kind = step.kind.to_string();
                let others = automations
                    .iter()
                    .filter(|automation| {
                        matches!(
                            &automation.definition.trigger,
                            Some(crate::Trigger::StatusChanged { to, to_project_status, .. })
                                if match to_project_status {
                                    Some(id) => *id == step.id,
                                    None => to.is_some_and(|to| to.to_string() == kind),
                                }
                        )
                    })
                    .map(|automation| StepOtherAutomation {
                        id: automation.id.clone(),
                        name: automation.definition.name.clone(),
                    })
                    .collect();
                found.push(StepAutomation {
                    agent: agent.to_owned(),
                    access,
                    on,
                    others,
                    step_id: step.id,
                    step: step.name,
                    workflow_id: workflow_id.clone(),
                    workflow,
                });
            }
            Ok(found)
        })
    }

    /// On or off on this computer, for the Agent and the access each step has now.
    /// Only the app switches: a switch is what an Agent is allowed to do here.
    pub fn switch_steps(&mut self, steps: &[String], on: bool) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            if !crate::workflows::outcomes::by_the_app(scope)? {
                return Err(Error::ProjectStatus(
                    "Only a person switches a step's Agent on or off, in the ticketd app.".into(),
                ));
            }
            for step in steps {
                if !on {
                    switch_off(scope, step)?;
                    continue;
                }
                if by_itself(step_who(scope, step)?.as_ref()).is_none() {
                    return Err(Error::ProjectStatus(
                        "This step does not start an Agent by itself.".into(),
                    ));
                }
                follow_choice(scope, step)?;
            }
            Ok(())
        })
    }

    /// Reads the moves made on this computer since it last looked, and puts the
    /// Agents of the steps they reached in line. Returns how many runs it made.
    pub fn queue_step_arrivals(&mut self) -> Result<usize, Error> {
        // The runner asks every few seconds, and finds nothing nearly always.
        let waiting: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspace_events
              WHERE id > (SELECT cursor FROM step_arrivals))",
            [],
            |row| row.get(0),
        )?;
        if !waiting && super::report::stale(&self.connection)?.is_empty() {
            return Ok(0);
        }
        write_scope::run(&self.connection, |scope| {
            let mut cursor: i64 =
                scope.query_row("SELECT cursor FROM step_arrivals", [], |row| row.get(0))?;
            // What sync brought may close or open a blocker of a ticket that waits.
            waiting::from_sync(scope, cursor)?;
            // The latest move of each ticket decides: an earlier one is history.
            let mut latest = std::collections::BTreeMap::<String, WorkspaceEvent>::new();
            let mut taken_out = Vec::new();
            loop {
                let events = crate::events::after(scope, cursor, 500)?;
                let Some(last) = events.last() else { break };
                cursor = last.id;
                for event in events {
                    if matches!(
                        event.kind,
                        WorkspaceEventType::TicketCreated | WorkspaceEventType::TicketStatusChanged
                    ) {
                        latest.insert(event.ticket_id.clone(), event);
                    } else if matches!(event.actor, WorkspaceActor::Person | WorkspaceActor::Sync)
                        && let Some(plan) = event
                            .previous
                            .as_ref()
                            .and_then(|previous| previous.get("plan_id")?.as_str())
                    {
                        // Only `ticket.updated` names the Plan a ticket was taken out of.
                        taken_out.push((plan.to_owned(), event));
                    }
                }
            }
            let mut moves: Vec<_> = latest.into_values().collect();
            moves.sort_by_key(|event| event.id);
            let mut made = 0;
            for event in &moves {
                if arrive(scope, event)? {
                    made += 1;
                }
                // Another computer's closing reaches here by Workspace sync, and starts there.
                if matches!(event.actor, WorkspaceActor::Person | WorkspaceActor::Sync)
                    && super::report::arrive(scope, event)?
                {
                    made += 1;
                }
            }
            for (plan, event) in &taken_out {
                if super::report::changed(scope, plan, event.id, &event.at)? {
                    made += 1;
                }
            }
            super::report::stop_stale(scope)?;
            scope.execute("UPDATE step_arrivals SET cursor = ?1", [cursor])?;
            Ok(made)
        })
    }
}

/// The reference of a ticket that starts somebody: not in Trash, its Project not
/// archived.
pub(super) fn live(connection: &Connection, ticket: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT t.reference FROM tickets t LEFT JOIN projects p ON p.id = t.project_id
             WHERE t.id = ?1 AND t.trashed = 0 AND COALESCE(p.archived, 0) = 0",
        )?
        .query_row([ticket], |row| row.get(0))
        .optional()?)
}

/// The Agent a move to whoever has the ticket starts again: one that an Agent's step,
/// still switched on here, began on this ticket and that is still assigned.
fn returning(
    connection: &Connection,
    ticket: &Ticket,
) -> Result<Option<(String, StepAccess, i64)>, Error> {
    let Some(assigned) = ticket.assigned_agent.as_ref().map(|agent| &agent.id) else {
        return Ok(None);
    };
    Ok(began(connection, &ticket.id, assigned)?
        .into_iter()
        .next()
        .map(|(access, after)| (assigned.clone(), access, after)))
}

/// The steps still switched on here that began this Agent on the ticket, latest start
/// first: the access of each, and the event after which its moves count.
fn began(
    connection: &Connection,
    ticket: &str,
    agent: &str,
) -> Result<Vec<(StepAccess, i64)>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT r.step_id FROM automation_runs r
           JOIN workflow_step_runs s ON s.run_id = r.id
          WHERE r.ticket_id = ?1 AND s.agent_id = ?2 AND r.started_at IS NOT NULL
          ORDER BY r.rowid DESC",
    )?;
    let steps = statement
        .query_map(params![ticket, agent], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = Vec::new();
    for step in steps {
        if let Some((own, access)) = by_itself(step_who(connection, &step)?.as_ref())
            && own == agent
            && let Some(after) = switched_on(connection, &step, own, access)?
        {
            found.push((access, after));
        }
    }
    Ok(found)
}

/// Who made the latest move of a ticket, or its creation.
fn by_a_person(connection: &Connection, ticket: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT o.agent_id IS NULL AND COALESCE(o.channel, '') <> 'automation'
                    AND COALESCE(o.actor, 'person') COLLATE NOCASE IN ('local-person', 'person')
               FROM ticket_history h LEFT JOIN record_origins o ON o.id = h.origin_id
              WHERE h.ticket_id = ?1 AND h.kind = 'status'
              ORDER BY h.number DESC LIMIT 1",
        )?
        .query_row([ticket], |row| row.get(0))
        .optional()?
        .unwrap_or(true))
}

/// Whether the latest move only takes back the one before it, within the time Undo
/// is shown. Results and decisions are not plain moves.
fn undone(connection: &Connection, ticket: &str) -> Result<bool, Error> {
    let moves = connection
        .prepare_cached(
            "SELECT h.from_status_id, h.to_status_id, h.from_value, h.to_value,
                    julianday(COALESCE(o.created_at, h.timestamp)),
                    o.workflow_outcome IS NULL,
                    v.visit_id IS NOT NULL
               FROM ticket_history h
               LEFT JOIN record_origins o ON o.id = h.origin_id
               LEFT JOIN workflow_visit_details v ON v.number = h.number
              WHERE h.ticket_id = ?1 AND h.kind = 'status'
              ORDER BY h.number DESC LIMIT 2",
        )?
        .query_map([ticket], |row| {
            Ok((
                (row.get::<_, Option<String>>(0)?, row.get::<_, String>(2)?),
                (row.get::<_, Option<String>>(1)?, row.get::<_, String>(3)?),
                row.get::<_, f64>(4)?,
                row.get::<_, bool>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let [last, before] = moves.as_slice() else {
        return Ok(false);
    };
    let soon = (last.2 - before.2) * 86_400.0 <= UNDO_SHOWN_SECONDS as f64;
    Ok(soon && last.3 && before.3 && last.0 == before.1 && last.1 == before.0)
}

/// Starts at this step on this computer since the person last did something here.
fn starts_since_a_person(connection: &Connection, ticket: &str, step: &str) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached(
            "WITH acted(at) AS (
                 SELECT created_at FROM record_origins
                  WHERE ticket_id = ?1 AND agent_id IS NULL
                    AND COALESCE(channel, '') <> 'automation'
                    AND COALESCE(actor, 'person') COLLATE NOCASE IN ('local-person', 'person')
                 UNION ALL
                 SELECT created_at FROM automation_runs WHERE ticket_id = ?1 AND by_hand = 1
                 UNION ALL
                 SELECT ended_at FROM automation_runs
                  WHERE ticket_id = ?1 AND status = 'taken_over')
             SELECT COUNT(*) FROM automation_runs
              WHERE ticket_id = ?1 AND step_id = ?2 AND by_hand = 0 AND started_at IS NOT NULL
                AND julianday(created_at) > COALESCE((SELECT MAX(julianday(at)) FROM acted), 0)",
        )?
        .query_row(params![ticket, step], |row| row.get(0))?)
}

/// One arrival: put the step's Agent in line, say why not, or do nothing.
fn arrive(connection: &Connection, event: &WorkspaceEvent) -> Result<bool, Error> {
    // Settings and templates, Automations and Workspace sync start nobody.
    let settings = match event.actor {
        WorkspaceActor::Person | WorkspaceActor::Sync => false,
        WorkspaceActor::Automation | WorkspaceActor::StatusSetup => true,
        WorkspaceActor::WorkspaceSync => return Ok(false),
    };
    let Some(reference) = live(connection, &event.ticket_id)? else {
        return Ok(false);
    };
    let ticket = read_ticket(connection, &reference)?;
    let Some((place, visit)) = ticket
        .place
        .as_ref()
        .and_then(|place| Some((place, place.visit.as_ref()?)))
    else {
        return Ok(false);
    };
    // Another type or Project moved it here: Settings, not a move. A ticket that
    // stopped waiting because of one of them says that its Agent didn't start.
    if visit.came_with.is_some() || (settings && waiting::waited(connection, &ticket.id)?.is_none())
    {
        return Ok(false);
    }
    let step = &place.step.id;
    let (agent, access, after) = match &place.step.who {
        Some(StepWho::Holder) => match returning(connection, &ticket)? {
            Some(found) => found,
            None => return Ok(false),
        },
        who => {
            let Some((agent, access)) = by_itself(who.as_ref()) else {
                return Ok(false);
            };
            let after = switched_on(connection, step, agent, access)?;
            (agent.to_owned(), access, after.unwrap_or(-1))
        }
    };
    // A ticket already here when the step was switched on stays as it is.
    if after >= 0 && event.id <= after {
        return Ok(false);
    }
    // One start for each visit. An Agent already on this step follows the ticket.
    let known: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM automation_runs
              WHERE ticket_id = ?1 AND plan_id IS NULL AND step_id IS NOT NULL
                AND (visit = ?2 OR began_visit = ?2
                     OR (status IN ('queued', 'running') AND step_id = ?3)
                     OR (status = 'running' AND ?4)))",
        )?
        .query_row(
            params![
                ticket.id,
                visit.id,
                step,
                matches!(place.step.who, Some(StepWho::Holder))
            ],
            |row| row.get(0),
        )?;
    if known
        || undone(connection, &ticket.id)?
        || computers::started_elsewhere(connection, &ticket.id, &visit.since)?
    {
        return Ok(false);
    }
    let by_you = by_a_person(connection, &ticket.id)?;
    let refused = match step_agent(connection, &agent) {
        Err(Error::AutomationAgentNotFound(_)) => Some((
            Reason::AgentGone,
            "The Agent of this step was deleted. Choose another Agent.".to_owned(),
        )),
        Err(error) => return Err(error),
        // An app the person drives never starts alone.
        Ok(agent) if !runs_unattended(&agent) => return Ok(false),
        Ok(found) => {
            let name = &found.settings.name;
            let depth: i64 = connection
                .prepare_cached("SELECT depth FROM step_born WHERE ticket_id = ?1")?
                .query_row([&ticket.id], |row| row.get(0))
                .optional()?
                .unwrap_or(0);
            if settings {
                Some((
                    Reason::YouStart,
                    format!("{name} waits for you to start it."),
                ))
            } else if after < 0 {
                Some((
                    Reason::OffHere,
                    format!("{name} is switched off on this computer."),
                ))
            } else if check::is_check(connection, &ticket, step, place.step.who.as_ref())?
                && check::authors(connection, &ticket.id)?.contains(&agent)
            {
                Some((
                    Reason::OwnWork,
                    check::own_work(name, &ticket.reference).to_string(),
                ))
            } else if depth >= AGENT_MADE_DEPTH {
                Some((
                    Reason::MadeByAgent,
                    "An Agent made this ticket. Start it yourself.".to_owned(),
                ))
            } else if starts_since_a_person(connection, &ticket.id, step)?
                >= STARTS_WITHOUT_A_PERSON
            {
                Some((
                    Reason::TooOften,
                    format!("Three times at {} without you.", place.step.name),
                ))
            } else {
                None
            }
        }
    };
    let name = crate::automation_agents::read_one(connection, &agent)
        .map(|agent| agent.settings.name)
        .unwrap_or_else(|_| "Agent".to_owned());
    let run = Uuid::new_v4().to_string();
    let inserted = connection.execute(
        &format!(
            "INSERT OR IGNORE INTO automation_runs
               (id, step_id, owner_name, event_id, event, ticket_id, definition, status,
                reason, by_hand, began_visit, visit, not_before, ended_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?10,
               strftime('%Y-%m-%dT%H:%M:%fZ', ?11, '+{UNDO_SECONDS} seconds'),
               CASE WHEN ?9 IS NOT NULL THEN {NOW} END)"
        ),
        params![
            run,
            step,
            name,
            event.id,
            serde_json::to_string(event)?,
            ticket.id,
            serde_json::to_string(&definition(&name, &agent, None))?,
            match refused {
                Some(_) => "needs_attention",
                None => "queued",
            },
            refused.as_ref().map(|(_, words)| words),
            visit.id,
            event.at,
        ],
    )?;
    if inserted == 0 {
        return Ok(false);
    }
    connection.execute(
        "INSERT INTO workflow_step_runs (run_id, agent_id, access, reason)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            run,
            agent,
            serde_json::to_string(&access)?,
            refused
                .as_ref()
                .map(|(reason, _)| serde_json::to_string(reason))
                .transpose()?
        ],
    )?;
    // What you moved yourself says so on the ticket, and asks for nothing more.
    if refused.is_some() {
        if by_you {
            connection.execute(
                "UPDATE automation_runs SET attention_cleared = ?2 WHERE id = ?1",
                params![run, DISMISSED],
            )?;
        } else {
            crate::automation_runs::announce_runs(connection, std::slice::from_ref(&run))?;
        }
    }
    Ok(true)
}

/// What keeps a queued run `r` of a step from taking a place: open blockers for one
/// that starts by itself, and an Agent already at work on its ticket. Automation runs
/// only wait for an Agent at a step.
pub(crate) fn blocked_sql() -> String {
    format!(
        "(r.step_id IS NOT NULL AND r.by_hand = 0 AND ({blockers} OR {contested})) OR {at_work}",
        blockers = open_blockers_sql(),
        contested = computers::contested_sql("r.ticket_id"),
        at_work = at_work_sql(),
    )
}

fn open_blockers_sql() -> String {
    format!(
        "EXISTS(SELECT 1 FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
                 WHERE d.dependent_id = r.ticket_id AND b.trashed = 0 AND {})",
        crate::readiness::unresolved_sql("b.status")
    )
}

/// A Chat the person drives counts. A command of a named Agent in the last 12 hours
/// counts only when written after the current visit began, and nothing a run wrote.
fn at_work_sql() -> String {
    "(EXISTS(SELECT 1 FROM automation_runs o
               WHERE o.ticket_id = r.ticket_id AND o.status = 'running' AND o.id <> r.id
                 AND (r.step_id IS NOT NULL OR o.step_id IS NOT NULL))
      OR (r.step_id IS NOT NULL AND (
        EXISTS(SELECT 1 FROM chat_links l
                 JOIN chats c ON c.id = l.chat_id AND c.trashed = 0
                 JOIN chat_turns turn ON turn.chat_id = c.id AND turn.state = 'active'
                WHERE l.kind = 'ticket' AND l.target_id = r.ticket_id
                  -- A step's Chat works on its own ticket, not on those it makes.
                  AND NOT EXISTS(SELECT 1 FROM workflow_chat_work own
                                  WHERE own.chat_id = c.id AND own.ticket_id <> r.ticket_id))
        OR EXISTS(SELECT 1 FROM ticket_work_attempts w
                    LEFT JOIN chat_turns turn ON turn.id = w.turn_id AND turn.state = 'active'
                    LEFT JOIN chat_sub_agent_runs sub
                      ON sub.id = w.sub_agent_run_id AND sub.state = 'running'
                   WHERE w.ticket_id = r.ticket_id AND w.state = 'working'
                     AND (sub.id IS NOT NULL
                          OR (w.sub_agent_run_id IS NULL AND turn.id IS NOT NULL)))
        OR EXISTS(SELECT 1 FROM record_origins o JOIN tickets t ON t.id = o.ticket_id
                   WHERE o.ticket_id = r.ticket_id AND t.status = 'In progress'
                     AND o.channel = 'command_line' AND o.actor IS NOT NULL
                     AND o.actor COLLATE NOCASE NOT IN ('local-person', 'person')
                     AND o.agent_id IS NULL AND o.workflow_outcome IS NULL
                     -- The move that began the visit hands the ticket on; it is no work.
                     AND o.id IS NOT (SELECT h.origin_id FROM ticket_history h
                                       WHERE h.ticket_id = r.ticket_id AND h.kind = 'status'
                                       ORDER BY h.number DESC LIMIT 1)
                     AND julianday(o.created_at) > julianday('now', '-12 hours')
                     AND julianday(o.created_at) > COALESCE(
                           (SELECT julianday(h.timestamp) FROM ticket_history h
                             WHERE h.ticket_id = r.ticket_id AND h.kind = 'status'
                             ORDER BY h.number DESC LIMIT 1), 0)))))"
        .to_owned()
}

/// Whether the queued run of this ID waits for open blockers, and for an Agent.
pub(super) fn waits_for(connection: &Connection, run: &str) -> Result<(bool, bool), Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT r.by_hand = 0 AND {}, {} FROM automation_runs r WHERE r.id = ?1",
            open_blockers_sql(),
            at_work_sql()
        ))?
        .query_row([run], |row| Ok((row.get(0)?, row.get(1)?)))?)
}

/// Who is at work on the ticket of this run: the Agents of other runs, else the
/// Chats in a turn. A command of a named Agent names nobody here.
pub(super) fn at_work_on(connection: &Connection, run: &str) -> Result<Vec<String>, Error> {
    let running = connection
        .prepare_cached(
            "SELECT COALESCE(o.owner_name, 'Agent') FROM automation_runs r
               JOIN automation_runs o ON o.ticket_id = r.ticket_id AND o.id <> r.id
              WHERE r.id = ?1 AND o.status = 'running'",
        )?
        .query_map([run], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    if !running.is_empty() {
        return Ok(running);
    }
    Ok(connection
        .prepare_cached(
            "SELECT DISTINCT c.title FROM automation_runs r
               JOIN chat_links l ON l.kind = 'ticket' AND l.target_id = r.ticket_id
               JOIN chats c ON c.id = l.chat_id AND c.trashed = 0
               JOIN chat_turns turn ON turn.chat_id = c.id AND turn.state = 'active'
              WHERE r.id = ?1",
        )?
        .query_map([run], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?)
}

/// The Agents at work on this computer, at a step or in an Automation: what fills the
/// places.
pub(super) fn at_work_here(connection: &Connection) -> Result<Vec<String>, Error> {
    // Named twice so that SQLite takes the index of the open runs.
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(owner_name, 'Agent') FROM automation_runs
              WHERE status IN ('queued', 'running') AND status = 'running'
              ORDER BY started_at, rowid",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?)
}

/// Ends the start that this visit has in line, without a word.
pub(super) fn leave_line(connection: &Connection, ticket: &str, visit: &str) -> Result<(), Error> {
    let queued: Option<String> = connection
        .prepare_cached(
            "SELECT id FROM automation_runs
              WHERE ticket_id = ?1 AND began_visit = ?2 AND step_id IS NOT NULL
                AND status = 'queued' AND by_hand = 0",
        )?
        .query_row([ticket, visit], |row| row.get(0))
        .optional()?;
    if let Some(run) = queued {
        end(connection, &run, Cause::TurnedOff)?;
    }
    Ok(())
}

/// The Chats that work in this folder, by name.
fn chats_in(connection: &Connection, folder: &str) -> Result<Vec<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT title FROM chats
              WHERE execution_folder = ?1 AND trashed = 0 AND archived = 0 ORDER BY rowid DESC",
        )?
        .query_map([folder], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The entry other computers read: where an Agent works, and that it is over.
pub(crate) fn note_work(
    connection: &Connection,
    ticket: &str,
    (agent_id, agent): (Option<&str>, &str),
    action: TicketWorkAction,
    words: &str,
) -> Result<(), Error> {
    crate::activities::add_with_work_action(
        connection,
        ticket,
        words,
        Some(agent),
        Some(action),
        agent_id,
    )?;
    Ok(())
}

/// Says that the runs of steps among these stopped without a result.
pub(crate) fn note_stopped(connection: &Connection, runs: &[&str]) -> Result<(), Error> {
    let stopped = connection
        .prepare_cached(
            "SELECT r.ticket_id, COALESCE(r.owner_name, 'Agent'),
                    json_extract(r.definition, '$.steps[0].agent_id')
               FROM automation_runs r
               CROSS JOIN tickets t ON t.id = r.ticket_id AND t.trashed = 0
              WHERE r.step_id IS NOT NULL AND r.status = 'needs_attention'
                AND r.outcome IS NULL AND r.started_at IS NOT NULL
                AND r.id IN (SELECT value FROM json_each(?1))",
        )?
        .query_map([serde_json::to_string(runs)?], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (ticket, agent, agent_id) in stopped {
        note_work(
            connection,
            &ticket,
            (agent_id.as_deref(), &agent),
            TicketWorkAction::Finish,
            "Stopped without a result.",
        )?;
    }
    Ok(())
}

/// Records how far the tickets created since `head` are from a person's own, when
/// the Chat that wrote them works on a ticket as an Agent.
pub(crate) fn note_born(connection: &Connection, head: i64) -> Result<(), Error> {
    let Some(chat) = crate::chats::writer_chat(connection)? else {
        return Ok(());
    };
    connection
        .prepare_cached(
            "INSERT OR IGNORE INTO step_born (ticket_id, depth)
             SELECT e.ticket_id,
                    1 + COALESCE((SELECT depth FROM step_born b WHERE b.ticket_id = w.ticket_id), 0)
               FROM workspace_events e JOIN workflow_chat_work w ON w.chat_id = ?2
              WHERE e.id > ?1 AND e.type = 'ticket.created' AND e.ticket_id <> w.ticket_id",
        )?
        .execute(params![head, chat])?;
    Ok(())
}

/// Who holds a ticket's folder: the Chats in it, else a terminal.
pub(super) fn holders(connection: &Connection, folder: &Path) -> Result<Vec<String>, Error> {
    let chats = chats_in(connection, &folder.to_string_lossy())?;
    Ok(match chats.is_empty() {
        true => vec!["A terminal".to_owned()],
        false => chats,
    })
}
