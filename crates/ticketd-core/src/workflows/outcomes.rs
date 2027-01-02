//! Rules stored beside a status. WorkflowOutcome identity survives renaming and reordering.

use super::{
    WorkflowStep,
    definitions::{StoredWorkflow, name},
    name_key, validation,
};
use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::format::{ChangeToken::Moves, Table, named::Migration};
use crate::{Error, history};

pub(super) const MIGRATION: Migration = Migration {
    id: "workflows.outcomes",
    requires: &["workflows.project-overrides", "today.status_predecessors"],
    apply: migrate,
    tables: &[
        Table::exported("workflow_outcomes", "status_id, outcomes, only_outcomes", Moves),
        Table::omitted("workflow_visit_details", "device-local visit resumption and change context", Moves),
        Table::exported(
            "record_origins",
            "id, kind, record_id, ticket_id, created_at, actor, device_label, checkout_label, channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id, today_day, today_order, today_wall_day, today_predecessor, workflow_outcome",
            Moves,
        ).legacy_export_order(33),
    ],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE workflow_outcomes (
            status_id TEXT NOT NULL PRIMARY KEY,
            outcomes TEXT NOT NULL,
            only_outcomes INTEGER NOT NULL
        );
        CREATE TABLE workflow_visit_details (
            number INTEGER PRIMARY KEY,
            visit_id TEXT,
            since TEXT,
            came_with TEXT
        );
        ALTER TABLE record_origins ADD COLUMN workflow_outcome TEXT;",
    )?;
    crate::statuses::install_waiting_status(connection)?;
    crate::sync::capture::migrate_workflow_outcome_capture(connection)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowOutcome {
    pub id: String,
    pub name: String,
    pub to: WorkflowOutcomeTarget,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum WorkflowOutcomeTarget {
    Step { id: String },
    NeedsInfo,
    Duplicate,
}

pub(super) fn clean(
    values: &[WorkflowOutcome],
    step_id: &str,
) -> Result<Vec<WorkflowOutcome>, Error> {
    if values.len() > 20 {
        return Err(validation("a status can have at most 20 outcomes"));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    values
        .iter()
        .map(|value| {
            let id = Uuid::parse_str(&value.id)
                .map_err(|_| validation("give each outcome a valid ID"))?
                .to_string();
            let name = name(&value.name, "outcome")?;
            if !ids.insert(id.clone()) || !names.insert(name_key(&name)) {
                return Err(validation("give each outcome a different name and ID"));
            }
            if matches!(&value.to, WorkflowOutcomeTarget::Step { id } if id == step_id) {
                return Err(validation("an outcome needs to lead to another status"));
            }
            Ok(WorkflowOutcome {
                id,
                name,
                to: value.to.clone(),
            })
        })
        .collect()
}

pub(super) fn map_copy_outcome(
    outcome: &mut WorkflowOutcome,
    step: &str,
    step_ids: &BTreeMap<String, String>,
) -> bool {
    if let WorkflowOutcomeTarget::Step { id } = &mut outcome.to {
        let Some(mapped) = step_ids.get(id) else {
            return false;
        };
        id.clone_from(mapped);
    }
    outcome.id = Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("workflow-outcome:{step}:{}", outcome.id).as_bytes(),
    )
    .to_string();
    true
}

pub(crate) fn copy_outcomes(step: &mut WorkflowStep, step_ids: &BTreeMap<String, String>) {
    step.outcomes
        .retain_mut(|outcome| map_copy_outcome(outcome, &step.id, step_ids));
}

pub(crate) fn store(
    connection: &Connection,
    step_id: &str,
    outcomes: &[WorkflowOutcome],
    only_outcomes: bool,
) -> Result<(), Error> {
    let outcomes = outcomes
        .iter()
        .enumerate()
        .map(|(position, outcome)| StoredOutcome {
            outcome: outcome.clone(),
            position: position as i64,
        })
        .collect::<Vec<_>>();
    store_values(connection, step_id, &outcomes, only_outcomes)
}

#[derive(Serialize, Deserialize)]
struct StoredOutcome {
    outcome: WorkflowOutcome,
    position: i64,
}

fn store_values(
    connection: &Connection,
    step_id: &str,
    outcomes: &[StoredOutcome],
    only_outcomes: bool,
) -> Result<(), Error> {
    if outcomes.is_empty() && !only_outcomes {
        connection.execute(
            "DELETE FROM workflow_outcomes WHERE status_id = ?1",
            [step_id],
        )?;
    } else {
        connection.execute(
            "INSERT INTO workflow_outcomes (status_id, outcomes, only_outcomes) VALUES (?1, ?2, ?3)
             ON CONFLICT(status_id) DO UPDATE SET outcomes=excluded.outcomes,
                  only_outcomes=excluded.only_outcomes",
            params![step_id, serde_json::to_string(outcomes)?, only_outcomes],
        )?;
    }
    Ok(())
}

pub(super) fn deserialize(raw: Option<String>) -> Result<Vec<WorkflowOutcome>, Error> {
    let stored = raw
        .map(|raw| serde_json::from_str::<Vec<StoredOutcome>>(&raw))
        .transpose()?
        .unwrap_or_default();
    Ok(stored.into_iter().map(|value| value.outcome).collect())
}

pub(super) fn validate_targets(
    before: Option<&StoredWorkflow>,
    after: &StoredWorkflow,
) -> Result<(), Error> {
    for step in &after.workflow.steps {
        let old =
            before.and_then(|before| before.workflow.steps.iter().find(|old| old.id == step.id));
        for outcome in &step.outcomes {
            let Some(id) = (match &outcome.to {
                WorkflowOutcomeTarget::Step { id } => Some(id),
                _ => None,
            }) else {
                continue;
            };
            if after.workflow.steps.iter().any(|target| &target.id == id) {
                continue;
            }
            if old.is_some_and(|old| {
                old.outcomes
                    .iter()
                    .any(|existing| existing.id == outcome.id && existing.to == outcome.to)
            }) {
                continue;
            }
            return Err(validation(format!(
                "the outcome {:?} needs a status in the same Workflow",
                outcome.name
            )));
        }
    }
    Ok(())
}

pub(crate) fn person_decides(connection: &Connection, agent: Option<&str>) -> Result<bool, Error> {
    Ok(history::clean_agent(agent).is_none()
        && crate::events::actor(connection)? != Some(crate::events::Acting::Automation)
        && crate::chats::writer_chat(connection)?.is_none())
}

/// Whether this connection is the app in a person's hands: not the command line, which
/// an Agent reaches too, and nothing that writes for a Chat or a run.
pub(crate) fn by_the_app(connection: &Connection) -> Result<bool, Error> {
    Ok(person_decides(connection, None)? && !crate::provenance::from_command_line(connection)?)
}

/// Who works at a step and how far they may go is what an Agent is allowed to do, so
/// only the app changes it. A person at a command line may still hand a step to
/// themselves, its holder or nobody, as a template does.
pub(crate) fn guard_step_owner(
    connection: &Connection,
    step: &str,
    next: &crate::StepWho,
) -> Result<(), Error> {
    if by_the_app(connection)? {
        return Ok(());
    }
    let current: Option<String> = connection
        .prepare_cached("SELECT who FROM workflow_steps WHERE status_id = ?1")?
        .query_row([step], |row| row.get(0))
        .optional()?
        .flatten();
    let current = current
        .map(|who| serde_json::from_str::<crate::StepWho>(&who))
        .transpose()?;
    let gives_an_agent = matches!(next, crate::StepWho::Agent { .. });
    if current.as_ref() == Some(next) || (person_decides(connection, None)? && !gives_an_agent) {
        return Ok(());
    }
    Err(Error::ProjectStatus(
        "Only a person changes who works at a step and how far they may go, in the ticketd app."
            .into(),
    ))
}

pub(crate) fn guard_review(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    if person_decides(connection, agent)? {
        return Ok(());
    }
    let protected: bool = connection
        .prepare_cached(&format!(
            "SELECT EXISTS (SELECT 1 FROM tickets t
              WHERE t.id = ?1 AND t.status = 'In review'
                AND EXISTS (SELECT 1 FROM workflow_outcomes rules
                 WHERE rules.outcomes <> '[]' AND rules.status_id = {step})
                AND NOT EXISTS (SELECT 1 FROM workflow_steps st
                  WHERE st.status_id = {step}
                    AND json_extract(st.who, '$.kind') IN ('holder', 'agent', 'nobody')))",
            step = crate::statuses::shown_sql("t")
        ))?
        .query_row([ticket_id], |row| row.get(0))?;
    if protected {
        return Err(Error::ProjectStatus(format!(
            "{reference} waits for a person's review"
        )));
    }
    Ok(())
}

/// A change to the statuses may not alter where a person reviews, unless a person
/// makes it: editing, removing or replacing such a step would pass the review.
pub(crate) fn guard_review_steps(
    connection: &Connection,
    agent: Option<&str>,
    steps: &[&str],
) -> Result<(), Error> {
    if person_decides(connection, agent)? {
        return Ok(());
    }
    let review: Option<String> = connection
        .prepare_cached(
            "SELECT s.name FROM json_each(?1) j JOIN project_statuses s ON s.id = j.value
              WHERE s.kind = 'In review' AND s.trashed = 0
                AND EXISTS (SELECT 1 FROM workflow_outcomes rules
                 WHERE rules.status_id = s.id AND rules.outcomes <> '[]')
                AND NOT EXISTS (SELECT 1 FROM workflow_steps st WHERE st.status_id = s.id
                    AND json_extract(st.who, '$.kind') IN ('holder', 'agent', 'nobody'))
              LIMIT 1",
        )?
        .query_row([serde_json::to_string(steps)?], |row| row.get(0))
        .optional()?;
    match review {
        Some(name) => Err(Error::ProjectStatus(format!(
            "{name} is a person's review. A person decides what changes there, in ticketd."
        ))),
        None => Ok(()),
    }
}

fn stored(connection: &Connection, step: &str) -> Result<(Vec<WorkflowOutcome>, bool), Error> {
    let found = connection
        .prepare_cached(
            "SELECT outcomes, only_outcomes FROM workflow_outcomes WHERE status_id = ?1",
        )?
        .query_row([step], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
        })
        .optional()?;
    match found {
        Some((raw, only)) => Ok((deserialize(Some(raw))?, only)),
        None => Ok((Vec::new(), false)),
    }
}

/// `outcomes` of `step` once those that led to `from` lead to `to`. One that would
/// lead to its own step goes.
fn leading_to(
    step: &str,
    outcomes: &[WorkflowOutcome],
    from: &str,
    to: &str,
) -> Vec<WorkflowOutcome> {
    outcomes
        .iter()
        .cloned()
        .filter_map(|mut outcome| {
            if let WorkflowOutcomeTarget::Step { id } = &mut outcome.to
                && id == from
            {
                if step == to {
                    return None;
                }
                *id = to.to_owned();
            }
            Some(outcome)
        })
        .collect()
}

/// Send the outcomes of `steps` that led to `from` on to `to`. Returns what each
/// changed step had, for [`restore_targets`]. Only a person may let a review lose
/// an outcome this way: a review with none left would no longer be protected.
pub(crate) fn retarget(
    connection: &Connection,
    agent: Option<&str>,
    steps: &[&str],
    from: &str,
    to: &str,
) -> Result<Vec<(String, Vec<WorkflowOutcome>)>, Error> {
    let mut changed = Vec::new();
    for &step in steps {
        let (before, only_outcomes) = stored(connection, step)?;
        let after = leading_to(step, &before, from, to);
        if after.len() < before.len() {
            guard_review_steps(connection, agent, &[step])?;
        }
        if after != before {
            store(connection, step, &after, only_outcomes)?;
            changed.push((step.to_owned(), before));
        }
    }
    Ok(changed)
}

/// Undo [`retarget`] for each step whose outcomes nobody changed since.
pub(crate) fn restore_targets(
    connection: &Connection,
    changed: &[(String, Vec<WorkflowOutcome>)],
    from: &str,
    to: &str,
) -> Result<(), Error> {
    for (step, before) in changed {
        let (current, only_outcomes) = stored(connection, step)?;
        if current == leading_to(step, before, from, to) {
            store(connection, step, before, only_outcomes)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct WireOutcome {
    name: String,
    target: String,
    position: i64,
}

fn wire_target(target: &WorkflowOutcomeTarget) -> &str {
    match target {
        WorkflowOutcomeTarget::Step { id } => id,
        WorkflowOutcomeTarget::NeedsInfo => "needs_info",
        WorkflowOutcomeTarget::Duplicate => "duplicate",
    }
}

pub(crate) fn export_fields(
    connection: &Connection,
    step: &str,
    fields: &mut BTreeMap<String, crate::SyncValue>,
) -> Result<(), Error> {
    use crate::SyncValue;
    let stored = connection
        .prepare_cached(
            "SELECT outcomes, only_outcomes FROM workflow_outcomes WHERE status_id = ?1",
        )?
        .query_row([step], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
        })
        .optional()?;
    let Some((values, restricted)) = stored else {
        return Ok(());
    };
    if restricted {
        fields.insert("only_outcomes".into(), SyncValue::Flag(true));
    }
    let values: Vec<StoredOutcome> = serde_json::from_str(&values)?;
    for stored in values {
        fields.insert(
            format!("outcome_{}", stored.outcome.id),
            SyncValue::Text(
                serde_json::to_value(&WireOutcome {
                    name: stored.outcome.name,
                    target: wire_target(&stored.outcome.to).into(),
                    position: stored.position,
                })?
                .to_string(),
            ),
        );
    }
    Ok(())
}

pub(crate) fn apply_fields(
    connection: &Connection,
    step: &str,
    fields: &BTreeMap<String, crate::SyncValue>,
) -> Result<(), Error> {
    use crate::SyncValue;
    let mut values = Vec::new();
    for (name, value) in fields {
        let (Some(id), SyncValue::Text(text)) = (name.strip_prefix("outcome_"), value) else {
            continue;
        };
        let wire: WireOutcome = serde_json::from_str(text)
            .map_err(|error| Error::SyncFile(format!("invalid outcome: {error}")))?;
        let to = match wire.target.as_str() {
            "needs_info" => WorkflowOutcomeTarget::NeedsInfo,
            "duplicate" => WorkflowOutcomeTarget::Duplicate,
            id if Uuid::parse_str(id).is_ok() => WorkflowOutcomeTarget::Step { id: id.into() },
            _ => return Err(Error::SyncFile("outcome needs a valid target".into())),
        };
        if wire.name.trim().is_empty() || wire.name.chars().count() > crate::ordered_names::MAX_NAME
        {
            return Err(Error::SyncFile("outcome needs a valid name".into()));
        }
        values.push(StoredOutcome {
            outcome: WorkflowOutcome {
                id: id.to_owned(),
                name: wire.name,
                to,
            },
            position: wire.position,
        });
    }
    values.sort_by(|a, b| (a.position, &a.outcome.id).cmp(&(b.position, &b.outcome.id)));
    store_values(
        connection,
        step,
        &values,
        matches!(fields.get("only_outcomes"), Some(SyncValue::Flag(true))),
    )
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowVisit {
    pub id: String,
    pub since: String,
    pub came_with: Option<VisitChange>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisitChange {
    Type,
    Project,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeWay {
    On,
    Back,
    Pause,
    End,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowWay {
    pub outcome: String,
    pub name: String,
    pub to: super::StatusChoice,
    pub way: OutcomeWay,
    pub instead: bool,
    pub basis: String,
}

/// A setup outcome's effective destination, without a live ticket decision basis.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedWorkflowOutcome {
    pub outcome: String,
    pub name: String,
    pub to: super::StatusChoice,
    pub way: OutcomeWay,
    pub instead: bool,
}

pub(super) fn needs_info() -> WorkflowStep {
    WorkflowStep {
        id: crate::statuses::NEEDS_INFO_STATUS_ID.into(),
        name: "Needs info".into(),
        kind: crate::Status::Todo,
        color: crate::TicketTagColor::Yellow,
        default: false,
        start: false,
        outcomes: Vec::new(),
        only_outcomes: false,
        always_asks: false,
        about: String::new(),
        who: None,
        says: String::new(),
    }
}

pub(crate) fn ways(
    connection: &Connection,
    owner: Option<&str>,
    steps: &[WorkflowStep],
    from: &WorkflowStep,
) -> Result<Vec<WorkflowWay>, Error> {
    resolve_outcomes(connection, owner, steps, from)?
        .into_iter()
        .map(|(outcome, route)| {
            Ok(WorkflowWay {
                basis: decision_basis(&(owner, &from.id, outcome, &route.to.id, route.to.kind))?,
                outcome: route.outcome,
                name: route.name,
                to: route.to,
                way: route.way,
                instead: route.instead,
            })
        })
        .collect()
}

pub(super) fn setup_routes<'a>(
    connection: &Connection,
    workflows: impl IntoIterator<Item = &'a super::Workflow>,
) -> Result<BTreeMap<String, Vec<ResolvedWorkflowOutcome>>, Error> {
    let mut routes = BTreeMap::new();
    for workflow in workflows {
        let owner = (workflow.id != super::definitions::EVERYDAY).then_some(workflow.id.as_str());
        for from in workflow
            .steps
            .iter()
            .filter(|step| !step.outcomes.is_empty())
        {
            let ways = resolve_outcomes(connection, owner, &workflow.steps, from)?;
            routes.insert(
                from.id.clone(),
                ways.into_iter().map(|(_, route)| route).collect(),
            );
        }
    }
    Ok(routes)
}

fn resolve_outcomes<'a>(
    connection: &Connection,
    owner: Option<&str>,
    steps: &[WorkflowStep],
    from: &'a WorkflowStep,
) -> Result<Vec<(&'a WorkflowOutcome, ResolvedWorkflowOutcome)>, Error> {
    use super::{StatusChoice, definitions, placement};
    let from_index = steps.iter().position(|step| step.id == from.id);
    let mut result = Vec::with_capacity(from.outcomes.len());
    for outcome in &from.outcomes {
        let mut instead = false;
        let to = match &outcome.to {
            WorkflowOutcomeTarget::NeedsInfo => StatusChoice::from(&needs_info()),
            WorkflowOutcomeTarget::Duplicate => placement::virtual_choice(crate::Status::Duplicate),
            WorkflowOutcomeTarget::Step { id } => match steps.iter().find(|step| &step.id == id) {
                Some(step) => StatusChoice::from(step),
                None => {
                    // A deleted step still describes a useful fallback. A step that
                    // has not arrived cannot yet be offered as a decision.
                    let Some(deleted) = connection
                        .prepare_cached(
                            "SELECT id, name, kind, color FROM project_statuses
                              WHERE id = ?1 AND project_id IS ?2 AND trashed = 1",
                        )?
                        .query_row(params![id, owner], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, crate::TicketTagColor>(3)?,
                            ))
                        })
                        .optional()?
                    else {
                        continue;
                    };
                    instead = true;
                    let deleted = StatusChoice {
                        id: deleted.0,
                        name: deleted.1,
                        kind: deleted.2.parse()?,
                        color: deleted.3,
                    };
                    placement::closest(steps, steps, &deleted).0
                }
            },
        };
        if to.id == from.id {
            continue;
        }
        let to_index = steps.iter().position(|step| step.id == to.id);
        let way = if to.id == crate::statuses::NEEDS_INFO_STATUS_ID {
            OutcomeWay::Pause
        } else if !definitions::is_open(to.kind) {
            OutcomeWay::End
        } else if from_index.zip(to_index).is_some_and(|(from, to)| to < from) {
            OutcomeWay::Back
        } else {
            OutcomeWay::On
        };
        result.push((
            outcome,
            ResolvedWorkflowOutcome {
                outcome: outcome.id.clone(),
                name: outcome.name.clone(),
                to,
                way,
                instead,
            },
        ));
    }
    Ok(result)
}

pub(super) fn decision_basis<T: Serialize>(value: &T) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

pub(crate) fn visit(
    connection: &Connection,
    ticket: &crate::Ticket,
) -> Result<WorkflowVisit, Error> {
    let waiting = ticket
        .project_status
        .as_ref()
        .is_some_and(|step| step.id == crate::statuses::NEEDS_INFO_STATUS_ID);
    let latest = connection
        .prepare_cached(
            "SELECT CASE WHEN ?3 IS NULL OR h.to_status_id IS ?3
                         THEN COALESCE(v.visit_id, h.origin_id) END,
                    COALESCE(v.since, o.created_at, h.timestamp),
                    CASE WHEN v.visit_id IS NULL THEN v.came_with END
               FROM ticket_history h
               LEFT JOIN workflow_visit_details v ON v.number = h.number
               LEFT JOIN record_origins o ON o.id = h.origin_id
              WHERE h.ticket_id = ?1 AND h.kind = 'status' AND h.to_value = ?2
              ORDER BY h.number DESC LIMIT 1",
        )?
        .query_row(
            params![
                ticket.id,
                ticket.status.to_string(),
                waiting.then_some(crate::statuses::NEEDS_INFO_STATUS_ID)
            ],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    let (mut id, mut since, came_with) = latest.unwrap_or_default();
    if id.is_none()
        && waiting
        && let Some((recovered, began)) = connection
            .prepare_cached(&format!(
                "SELECT id, created_at FROM record_origins WHERE id = {}",
                waiting_origin_sql("?1"),
            ))?
            .query_row([&ticket.id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?
    {
        id = Some(recovered);
        since = began;
    }
    Ok(WorkflowVisit {
        id: id.unwrap_or_else(|| {
            Uuid::new_v5(
                &Uuid::NAMESPACE_OID,
                format!("ticket-visit:{}:{}", ticket.id, ticket.status).as_bytes(),
            )
            .to_string()
        }),
        since,
        came_with: match came_with.as_deref() {
            Some("type") => Some(VisitChange::Type),
            Some("project") => Some(VisitChange::Project),
            _ => None,
        },
    })
}

/// An older peer can preserve the exact waiting status while omitting its
/// status-origin header. An immutable move can recover that visit when only
/// one candidate is still open. Ambiguous or delayed origins leave it waiting.
pub(crate) fn waiting_origin_sql(ticket: &str) -> String {
    format!(
        "(SELECT MIN(pause.id) FROM record_origins pause
           WHERE pause.ticket_id = {ticket} AND pause.kind = 'status'
             AND pause.to_status = 'Todo' AND pause.to_status_id = '{waiting}'
             AND NOT EXISTS (
               SELECT 1 FROM record_origins departure
                WHERE departure.ticket_id = pause.ticket_id AND departure.kind = 'status'
                  AND departure.from_status_id = '{waiting}'
                  AND (
                      json_extract(departure.workflow_outcome, '$.source_visit') = pause.id
                      OR (json_extract(departure.workflow_outcome, '$.source_visit') IS NULL
                          AND julianday(departure.created_at) >= julianday(pause.created_at))
                  )
             )
             AND NOT EXISTS (
               SELECT 1 FROM ticket_history departure
                WHERE departure.ticket_id = pause.ticket_id AND departure.kind = 'status'
                  AND departure.from_status_id = '{waiting}' AND departure.to_status_id IS NOT '{waiting}'
                  AND departure.number > COALESCE((
                      SELECT MAX(arrival.number) FROM ticket_history arrival
                       WHERE arrival.ticket_id = pause.ticket_id AND arrival.origin_id = pause.id
                  ), 0)
             )
          HAVING COUNT(*) = 1)",
        waiting = crate::statuses::NEEDS_INFO_STATUS_ID,
    )
}

pub(super) fn waiting_return(
    connection: &Connection,
    ticket: &crate::Ticket,
    visit: &WorkflowVisit,
    workflow: &str,
    steps: &[WorkflowStep],
) -> Result<Option<(super::StatusChoice, bool)>, Error> {
    let asked_by = connection
        .prepare_cached(
            "SELECT from_status_id FROM record_origins
              WHERE id = ?1 AND ticket_id = ?2 AND kind = 'status' AND to_status_id = ?3",
        )?
        .query_row(
            params![visit.id, ticket.id, crate::statuses::NEEDS_INFO_STATUS_ID],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(asked_by) = asked_by else {
        return Ok(None);
    };
    let previous = if let Some(from) = asked_by.as_deref() {
        match steps.iter().find(|step| step.id == from) {
            Some(step) => Some(step),
            None => copied_question_step(connection, workflow, from, steps)?,
        }
    } else {
        None
    };
    let instead = previous.is_none();
    let target = previous
        .or_else(|| super::placement::start(steps))
        .map_or_else(
            || super::placement::virtual_choice(crate::Status::Todo),
            super::StatusChoice::from,
        );
    Ok(Some((target, instead)))
}

pub(super) fn has_outcomes(connection: &Connection, step: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workflow_outcomes WHERE status_id = ?1 AND outcomes <> '[]')",
        )?
        .query_row([step], |row| row.get(0))?)
}

fn copied_question_step<'a>(
    connection: &Connection,
    workflow: &str,
    step: &str,
    steps: &'a [WorkflowStep],
) -> Result<Option<&'a WorkflowStep>, Error> {
    let old_owner = connection
        .prepare_cached("SELECT COALESCE(project_id, ?2) FROM project_statuses WHERE id = ?1")?
        .query_row(params![step, super::EVERYDAY], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    let Some(old_owner) = old_owner else {
        return Ok(None);
    };
    let (is_copy, is_original): (bool, bool) = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workflows WHERE id = ?2 AND copy_of = ?1),
                EXISTS(SELECT 1 FROM workflows WHERE id = ?1 AND copy_of = ?2)",
        )?
        .query_row(params![old_owner, workflow], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    Ok(if is_copy {
        let id = super::definitions::copy_step_id(workflow, step);
        steps.iter().find(|candidate| candidate.id == id)
    } else if is_original {
        steps
            .iter()
            .find(|candidate| super::definitions::copy_step_id(&old_owner, &candidate.id) == step)
    } else {
        None
    })
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeWorkflowOutcome {
    /// A durable or displayed decision carries the visit it was based on.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub visit: Option<String>,
    /// The CLI can name an outcome. The desktop supplies its stable ID.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub outcome: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub words: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub basis: Option<String>,
}

pub(crate) struct SelectedOutcome {
    pub(crate) destination: super::StatusChoice,
    pub(crate) named: Option<WorkflowResultOrigin>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowResultOrigin {
    pub id: String,
    pub name: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<DecisionKind>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visit: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_visit: Option<String>,
    // Set on the move of a ticket that stopped waiting for its blockers.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waited: Option<WaitedFor>,
    // Set for a result given at a check step.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<crate::CheckRecord>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
// Where a ticket waited, and for which tickets: what brings it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitedFor {
    // The ID of the step of nobody.
    pub at: String,
    // The IDs of the blockers that were Done.
    pub tickets: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    ChangeRequested,
    Answered,
    Paused,
    Accepted,
    Outcome,
}

pub(crate) fn choose(
    connection: &Connection,
    ticket: &crate::Ticket,
    choice: &TakeWorkflowOutcome,
) -> Result<SelectedOutcome, Error> {
    let place = ticket.place.as_ref().ok_or_else(|| {
        Error::ProjectStatus(format!(
            "{} has no outcomes at its current status",
            ticket.reference
        ))
    })?;
    if choice.visit.as_ref().is_some_and(|expected| {
        place
            .visit
            .as_ref()
            .is_none_or(|visit| visit.id != *expected)
    }) {
        return Err(Error::ProjectStatus(format!(
            "{} has moved on. It is at {} now.",
            ticket.reference, place.step.name
        )));
    }
    let (destination, named, basis) = if place.step.id == crate::statuses::NEEDS_INFO_STATUS_ID
        && choice
            .outcome
            .as_ref()
            .is_none_or(|name| name.eq_ignore_ascii_case("answered"))
    {
        let destination = place.returns_to.clone().ok_or_else(|| {
            Error::ProjectStatus("The status that asked for an answer is still syncing.".into())
        })?;
        (
            destination,
            Some(special_result("Answered", DecisionKind::Answered)),
            place.decision_basis.clone(),
        )
    } else if let Some(requested) = &choice.outcome {
        let key = name_key(requested);
        let selected = if let Some(way) = place.ways.iter().find(|way| way.outcome == *requested) {
            way
        } else {
            let mut matches = place.ways.iter().filter(|way| name_key(&way.name) == key);
            let found = matches.next().filter(|_| matches.next().is_none());
            found.ok_or_else(|| refused(ticket, &place.ways))?
        };
        (
            selected.to.clone(),
            Some(WorkflowResultOrigin {
                id: selected.outcome.clone(),
                name: selected.name.clone(),
                kind: Some(decision_kind(&place.step, selected)),
                visit: None,
                activity_id: None,
                source_visit: None,
                check: None,
                waited: None,
            }),
            Some(selected.basis.clone()),
        )
    } else if place.step.person_reviews() && !place.step.outcomes.is_empty() {
        if let Some(way) = place.ways.iter().find(|way| way.way == OutcomeWay::Back) {
            (
                way.to.clone(),
                Some(WorkflowResultOrigin {
                    id: way.outcome.clone(),
                    name: way.name.clone(),
                    kind: Some(DecisionKind::ChangeRequested),
                    visit: None,
                    activity_id: None,
                    source_visit: None,
                    check: None,
                    waited: None,
                }),
                Some(way.basis.clone()),
            )
        } else {
            let owner = crate::statuses::owner_for_type(
                connection,
                ticket.project_id.as_deref(),
                ticket.ticket_type.as_ref().map(|kind| kind.id.as_str()),
            )?;
            let steps = super::placement::owner_steps(connection, owner.as_deref())?;
            (
                super::back_fallback(&steps),
                Some(special_result(
                    "Ask for a change",
                    DecisionKind::ChangeRequested,
                )),
                place.decision_basis.clone(),
            )
        }
    } else {
        return Err(refused(ticket, &place.ways));
    };
    if choice
        .basis
        .as_ref()
        .is_some_and(|expected| Some(expected) != basis.as_ref())
    {
        return Err(Error::ProjectStatus(format!(
            "The outcomes for {} changed. Review the current choices and try again.",
            ticket.reference
        )));
    }
    let named = named.map(|mut named| {
        named.source_visit = place.visit.as_ref().map(|visit| visit.id.clone());
        named
    });
    Ok(SelectedOutcome { destination, named })
}

fn special_result(name: &str, kind: DecisionKind) -> WorkflowResultOrigin {
    WorkflowResultOrigin {
        id: Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("workflow-result:{name}").as_bytes(),
        )
        .to_string(),
        name: name.into(),
        kind: Some(kind),
        visit: None,
        activity_id: None,
        source_visit: None,
        check: None,
        waited: None,
    }
}

fn decision_kind(step: &WorkflowStep, way: &WorkflowWay) -> DecisionKind {
    if way.way == OutcomeWay::Pause {
        DecisionKind::Paused
    } else if step.person_reviews() && way.way == OutcomeWay::Back {
        DecisionKind::ChangeRequested
    } else if step.person_reviews()
        && (way.way == OutcomeWay::On || way.to.kind == crate::Status::Done)
    {
        DecisionKind::Accepted
    } else {
        DecisionKind::Outcome
    }
}

pub(super) fn latest_decision(
    connection: &Connection,
    ticket: &str,
    visit: &WorkflowVisit,
) -> Result<Option<WorkflowResultOrigin>, Error> {
    let json: Option<String> = connection
        .prepare_cached("SELECT workflow_outcome FROM record_origins WHERE id = ?1 AND ticket_id = ?2 AND kind = 'status'")?
        .query_row(params![visit.id, ticket], |row| row.get(0))
        .optional()?.flatten();
    json.map(|json| serde_json::from_str(&json).map_err(Error::from))
        .transpose()
}

pub(crate) fn latest_decision_for_ticket(
    connection: &Connection,
    ticket: &crate::Ticket,
) -> Result<Option<WorkflowResultOrigin>, Error> {
    let Some(number) = ticket.status_history_number else {
        return Ok(None);
    };
    let json: Option<String> = connection
        .prepare_cached(
            "SELECT o.workflow_outcome FROM ticket_history h
             LEFT JOIN workflow_visit_details v ON v.number = h.number
             LEFT JOIN record_origins o ON o.id = COALESCE(v.visit_id,h.origin_id)
               WHERE h.number = ?1 AND h.ticket_id = ?2 AND h.to_value = ?3",
        )?
        .query_row(
            params![number, ticket.id, ticket.status.to_string()],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    json.map(|json| serde_json::from_str(&json).map_err(Error::from))
        .transpose()
}

pub(crate) fn refused(ticket: &crate::Ticket, ways: &[WorkflowWay]) -> Error {
    let names = ways
        .iter()
        .map(|way| way.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if names.is_empty() {
        Error::ProjectStatus(format!(
            "{} has no available outcomes here",
            ticket.reference
        ))
    } else {
        Error::ProjectStatus(format!(
            "{} can go by these outcomes: {names}",
            ticket.reference
        ))
    }
}

pub(crate) fn status_is_configured(
    connection: &Connection,
    ticket: &crate::Ticket,
    stored_status_id: Option<&str>,
    type_id: Option<&str>,
) -> Result<bool, Error> {
    if let Some(status) = stored_status_id {
        return Ok(
            status == crate::statuses::NEEDS_INFO_STATUS_ID || has_outcomes(connection, status)?
        );
    }
    let any: bool = connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM workflow_outcomes)")?
        .query_row([], |row| row.get(0))?;
    if !any {
        return Ok(false);
    }
    let step = crate::statuses::default_status_for_type(
        connection,
        ticket.project_id.as_deref(),
        type_id,
        ticket.status,
    )?;
    step.as_deref()
        .map(|id| has_outcomes(connection, id))
        .transpose()
        .map(Option::unwrap_or_default)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDuplicateDecision {
    pub canonical: String,
    pub expected_canonical: String,
    pub decisions: Vec<crate::DependencyDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowDecision {
    pub ticket: crate::Ticket,
    pub activity: Option<crate::Activity>,
    pub(crate) review_back: bool,
    pub(crate) previous_status_number: Option<i64>,
    pub(crate) status_history_number: Option<i64>,
    previous_status: crate::Status,
    previous_step: Option<String>,
    previous_visit: WorkflowVisit,
    duplicate: Option<WorkflowDuplicateDecision>,
    /// The duplicates of this ticket, which now name its original instead.
    #[serde(default)]
    moved_duplicates: Vec<String>,
}

pub(crate) fn decide_step(
    workspace: &mut crate::Workspace,
    reference: &str,
    decision: TakeWorkflowOutcome,
    duplicate: Option<WorkflowDuplicateDecision>,
) -> Result<WorkflowDecision, Error> {
    use crate::{TicketPatch, ticket_change as change};
    if decision.visit.is_none() || decision.basis.is_none() {
        return Err(Error::ProjectStatus(
            "Read the ticket's current outcomes before deciding.".into(),
        ));
    }
    workspace.in_write_scope(|workspace| {
        let before = workspace.show_ticket(reference)?;
        guard_review(&workspace.connection, &before.id, reference, None)?;
        let selected = choose(&workspace.connection, &before, &decision)?;
        let previous_visit = visit(&workspace.connection, &before)?;
        let review_back = before
            .place
            .as_ref()
            .is_some_and(|place| place.step.person_reviews())
            && (decision.outcome.is_none()
                || before.place.as_ref().is_some_and(|place| {
                    place.ways.iter().any(|way| {
                        selected
                            .named
                            .as_ref()
                            .is_some_and(|named| named.id == way.outcome)
                            && way.way == OutcomeWay::Back
                    })
                }));
        let previous_step = before
            .project_status
            .as_ref()
            .map(|status| status.id.clone());
        let previous_status_number = change::last_status_change(
            &crate::write_scope::WriteScope::of(&workspace.connection),
            &before.id,
        )?;
        let moved_duplicates = match &duplicate {
            Some(_) => workspace
                .connection
                .prepare_cached(
                    "SELECT t.reference FROM duplicate_tickets d
                       JOIN tickets t ON t.id = d.source_id WHERE d.canonical_id = ?1",
                )?
                .query_map([&before.id], |row| row.get(0))?
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        let activity = if let Some(duplicate) = &duplicate {
            if selected.destination.kind != crate::Status::Duplicate {
                return Err(Error::ProjectStatus(
                    "Choose an outcome that leads to Duplicate.".into(),
                ));
            }
            workspace.mark_duplicate_reviewed(
                reference,
                &duplicate.canonical,
                &duplicate.expected_canonical,
                duplicate.decisions.clone(),
                None,
            )?;
            let scope = crate::write_scope::WriteScope::of(&workspace.connection);
            let activity = decision
                .words
                .as_deref()
                .filter(|words| !words.trim().is_empty())
                .map(|words| change::post_update_by_id(&scope, &before.id, words, None))
                .transpose()?;
            if let Some(result) = &selected.named {
                crate::provenance::record_workflow_result(
                    &scope,
                    &before.id,
                    activity.as_ref(),
                    result,
                )?;
            }
            activity
                .map(|activity| crate::activities::get(&scope, &before.id, &activity.id))
                .transpose()?
        } else {
            let scope = crate::write_scope::WriteScope::of(&workspace.connection);
            let delta = change::edit(
                &scope,
                reference,
                &TicketPatch {
                    outcome: Some(decision),
                    ..TicketPatch::default()
                },
                change::Mode::Single,
            )?;
            delta.decision_activity
        };
        let ticket = workspace.show_ticket(reference)?;
        let status_history_number = change::last_status_change(
            &crate::write_scope::WriteScope::of(&workspace.connection),
            &ticket.id,
        )?;
        Ok(WorkflowDecision {
            ticket,
            activity,
            review_back,
            previous_status_number,
            status_history_number,
            previous_status: before.status,
            previous_step,
            previous_visit,
            duplicate,
            moved_duplicates,
        })
    })
}

pub(crate) fn saved_decision(
    connection: &Connection,
    reference: &str,
    id: &str,
) -> Result<WorkflowDecision, Error> {
    if let Some((request, outcome)) = crate::write_scope::request_outcome(connection, id)?
        && serde_json::from_str::<serde_json::Value>(&request)?["operation"] == "decide_step"
        && let crate::WriteResult::WorkflowDecision(saved) = serde_json::from_str(&outcome)?
        && saved.ticket.reference == reference
    {
        return Ok(saved);
    }
    Err(Error::TicketChanged(reference.into()))
}

fn dependency_exists(
    connection: &Connection,
    blocker: &str,
    dependent: &str,
) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS (
          SELECT 1 FROM dependencies d
           JOIN tickets b ON b.id = d.blocker_id JOIN tickets t ON t.id = d.dependent_id
           WHERE b.reference = ?1 AND t.reference = ?2)",
        )?
        .query_row(params![blocker, dependent], |row| row.get(0))?)
}

pub(crate) fn undo_decide_step(
    workspace: &mut crate::Workspace,
    reference: &str,
    id: &str,
) -> Result<crate::Ticket, Error> {
    use crate::{TicketPatch, ticket_change as change, write_scope::WriteScope};
    workspace.in_write_scope(|workspace| {
        let saved = saved_decision(&workspace.connection, reference, id)?;
        let current = workspace.show_ticket(reference)?;
        guard_review(&workspace.connection, &current.id, reference, None)?;
        let scope = WriteScope::of(&workspace.connection);
        if current.id != saved.ticket.id
            || current.project_id != saved.ticket.project_id
            || current.ticket_type != saved.ticket.ticket_type
            || current.plan_id != saved.ticket.plan_id
            || current.project_status.as_ref().map(|status| &status.id)
                != saved
                    .ticket
                    .project_status
                    .as_ref()
                    .map(|status| &status.id)
            || current.status != saved.ticket.status
            || change::last_status_change(&scope, &current.id)? != saved.status_history_number
            || current.duplicate_of != saved.ticket.duplicate_of
            || saved.activity.as_ref().is_some_and(|activity| {
                crate::activities::get(&scope, &current.id, &activity.id)
                    .as_ref()
                    .ok()
                    != Some(activity)
            })
        {
            return Err(Error::TicketChanged(reference.into()));
        }
        if let Some(review) = &saved.duplicate {
            for decision in &review.decisions {
                use crate::DependencyChoice::{Replace, Retain};
                let edge = &decision.edge;
                let original = dependency_exists(&scope, &edge.blocker, &edge.dependent)?;
                if original != (decision.choice == Retain)
                    || (decision.choice == Replace
                        && !dependency_exists(
                            &scope,
                            &edge.replacement_blocker,
                            &edge.replacement_dependent,
                        )?)
                {
                    return Err(Error::TicketChanged(reference.into()));
                }
            }
        }
        let previous_actor = crate::events::actor(&workspace.connection)?;
        crate::events::set_actor(
            &workspace.connection,
            Some(crate::events::Acting::StatusSetup),
        )?;
        if let Some(review) = saved.duplicate {
            for decision in &review.decisions {
                if decision.choice == crate::DependencyChoice::Replace {
                    workspace.remove_dependency(
                        &decision.edge.replacement_blocker,
                        &decision.edge.replacement_dependent,
                        None,
                    )?;
                }
            }
            for decision in &review.decisions {
                if decision.choice != crate::DependencyChoice::Retain {
                    workspace.add_dependency(
                        &decision.edge.blocker,
                        &decision.edge.dependent,
                        None,
                    )?;
                }
            }
        }
        let scope = WriteScope::of(&workspace.connection);
        change::edit(
            &scope,
            reference,
            &TicketPatch {
                status: Some(saved.previous_status),
                project_status: saved.previous_step,
                ..Default::default()
            },
            change::Mode::UndoDecision,
        )?;
        let scope = WriteScope::of(&workspace.connection);
        // Those that still name the original come back; one a person changed since stays.
        for duplicate in &saved.moved_duplicates {
            let original = saved.ticket.duplicate_of.as_deref().unwrap_or_default();
            let moved: Option<String> = scope
                .prepare_cached(
                    "UPDATE duplicate_tickets SET canonical_id = ?1
                      WHERE source_id = (SELECT id FROM tickets WHERE reference = ?2)
                        AND canonical_id = (SELECT id FROM tickets WHERE reference = ?3)
                      RETURNING source_id",
                )?
                .query_row(params![current.id, duplicate, original], |row| row.get(0))
                .optional()?;
            if let Some(id) = moved {
                history::record(
                    &scope,
                    &id,
                    "relationship:duplicate",
                    original,
                    reference,
                    None,
                )?;
            }
        }
        let latest = change::last_status_change(&scope, &current.id)?;
        if let Some(number) = latest {
            scope.execute(
                "INSERT INTO workflow_visit_details(number, visit_id, since) VALUES (?1, ?2, ?3)",
                params![number, saved.previous_visit.id, saved.previous_visit.since],
            )?;
            if saved.previous_status == crate::Status::InReview {
                scope.execute(
                    "INSERT OR REPLACE INTO inbox_review_resumptions(number, origin_id)
                     SELECT ?1, id FROM record_origins WHERE id = ?2",
                    params![number, saved.previous_visit.id],
                )?;
            }
        }
        if let Some(activity) = saved.activity {
            crate::chats::review_handoff::withdraw(&scope, &activity.id)?;
            crate::activities::delete(&scope, &current.id, &activity.id)?;
            crate::inbox::remove_activity_entries(&scope, &current.id, &activity.id)?;
        }
        crate::events::set_actor(&scope, previous_actor)?;
        crate::read_ticket(&scope, reference)
    })
}

impl WorkflowDecision {
    /// Whether the person answered a question at Needs info.
    pub(crate) fn answers(&self) -> bool {
        self.previous_step.as_deref() == Some(crate::statuses::NEEDS_INFO_STATUS_ID)
    }

    /// Whether the person's words go to the Chat of whoever handed the ticket over.
    pub fn hands_off_review(&self) -> bool {
        (self.review_back || self.answers())
            && self.activity.is_some()
            && self.previous_status_number.is_some()
    }
}

pub(crate) fn tracks_visit(
    connection: &Connection,
    fields: &BTreeMap<String, crate::SyncValue>,
) -> Result<bool, Error> {
    if fields.contains_key("source_provider") {
        return Ok(true);
    }
    let Some(step) = crate::sync_files::text(fields, "project_status") else {
        return Ok(false);
    };
    if step == crate::statuses::NEEDS_INFO_STATUS_ID {
        return Ok(true);
    }
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM project_statuses s
              WHERE s.id = ?1 AND (
                  EXISTS(SELECT 1 FROM workflows w WHERE w.id = s.project_id)
                  OR EXISTS(SELECT 1 FROM workflow_outcomes r WHERE r.status_id = s.id)
                  OR EXISTS(SELECT 1 FROM workflow_steps st
                      WHERE st.status_id = s.id AND st.who IS NOT NULL)
              ))",
        )?
        .query_row([step], |row| row.get(0))?)
}

pub(crate) fn current_portable_visit(
    connection: &Connection,
    ticket: &str,
    kind: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(v.visit_id, h.origin_id) FROM ticket_history h
               LEFT JOIN workflow_visit_details v ON v.number = h.number
              WHERE h.ticket_id = ?1 AND h.kind = 'status' AND h.to_value = ?2
              ORDER BY h.number DESC LIMIT 1",
        )?
        .query_row(params![ticket, kind], |row| row.get(0))
        .optional()?
        .flatten())
}

pub(crate) fn observe_visit(
    connection: &Connection,
    ticket: &str,
    kind: &str,
    presented_step: Option<&str>,
    origin: &str,
) -> Result<(), Error> {
    if current_portable_visit(connection, ticket, kind)?.as_deref() == Some(origin) {
        return Ok(());
    }
    connection.execute(
        "INSERT INTO ticket_history (
            ticket_id, kind, from_value, to_value, sync_snapshot, origin_id, to_status_id)
         SELECT t.id, 'status', COALESCE(o.from_status, t.status), t.status, 1, ?2, ?4
           FROM tickets t LEFT JOIN record_origins o ON o.id = ?2
          WHERE t.id = ?1 AND t.status = ?3 AND (
              o.id IS NULL OR (o.kind = 'status' AND o.ticket_id = t.id AND o.to_status = t.status
                              AND o.to_status_id IS ?4)
          )",
        params![ticket, origin, kind, presented_step],
    )?;
    Ok(())
}

pub(crate) fn record_external_visit(
    connection: &Connection,
    ticket: &str,
    status: crate::Status,
    occurred_at: &str,
) -> Result<(), Error> {
    let visit = Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("source-ticket-visit:{ticket}:{status}:{occurred_at}").as_bytes(),
    )
    .to_string();
    connection.execute(
        "INSERT INTO workflow_visit_details(number, visit_id, since)
         SELECT number, ?2, ?3 FROM ticket_history
          WHERE ticket_id = ?1 AND kind = 'status' ORDER BY number DESC LIMIT 1",
        params![ticket, visit, occurred_at],
    )?;
    Ok(())
}
