//! Resolve status moves once per affected source status and destination Workflow.

use super::*;
use crate::{Status, statuses};
use definitions::StoredWorkflow;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Position {
    pub(super) project: Option<String>,
    pub(super) type_id: Option<String>,
    pub(super) kind: Status,
    pub(super) step: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Move {
    pub(super) before: Assignment,
    pub(super) chosen: Option<String>,
    pub(super) destination: Position,
    pub(super) source_status: Option<String>,
    pub(super) group: Option<String>,
    #[serde(default)]
    pub(super) copied: bool,
    #[serde(default)]
    pub(super) derived_alias: bool,
}

pub(super) struct Moves {
    pub(super) tickets: Vec<Move>,
    pub(super) groups: Vec<MappingGroup>,
}

pub(super) fn step_for_kind(steps: &[WorkflowStep], kind: Status) -> Option<&WorkflowStep> {
    steps
        .iter()
        .filter(|step| step.kind == kind)
        .min_by_key(|step| !step.default)
}

pub(super) fn start(steps: &[WorkflowStep]) -> Option<&WorkflowStep> {
    steps
        .iter()
        .find(|step| step.start)
        .or_else(|| step_for_kind(steps, Status::Todo))
        .or_else(|| steps.iter().find(|step| definitions::is_open(step.kind)))
}

pub(super) fn virtual_choice(kind: Status) -> StatusChoice {
    StatusChoice {
        id: definitions::builtin_id(kind),
        name: kind.to_string(),
        kind,
        color: statuses::builtin_steps()
            .find_map(|(entry, color)| (entry == kind).then_some(color))
            .unwrap_or(TicketTagColor::Neutral),
    }
}

fn shown(steps: &[WorkflowStep], position: &Position) -> StatusChoice {
    if position.step.as_deref() == Some(statuses::NEEDS_INFO_STATUS_ID) {
        return StatusChoice::from(&outcomes::needs_info());
    }
    position
        .step
        .as_ref()
        .and_then(|id| {
            steps
                .iter()
                .find(|step| step.id == *id && step.kind == position.kind)
        })
        .or_else(|| step_for_kind(steps, position.kind))
        .map_or_else(|| virtual_choice(position.kind), StatusChoice::from)
}

fn stored(choice: &StatusChoice) -> Option<String> {
    (!choice.id.starts_with("builtin-")).then(|| choice.id.clone())
}

fn exact(steps: &[WorkflowStep], source: &StatusChoice) -> Option<StatusChoice> {
    steps
        .iter()
        .find(|step| step.id == source.id)
        .or_else(|| {
            steps.iter().find(|step| {
                step.kind == source.kind && name_key(&step.name) == name_key(&source.name)
            })
        })
        .map(StatusChoice::from)
}

pub(super) fn closest(
    before: &[WorkflowStep],
    after: &[WorkflowStep],
    source: &StatusChoice,
) -> (StatusChoice, bool) {
    if let Some(choice) = exact(after, source) {
        return (choice, true);
    }
    if source.kind == Status::Duplicate {
        return (virtual_choice(Status::Duplicate), true);
    }
    if start(before).is_some_and(|start| start.id == source.id)
        || (before.is_empty() && source.kind == Status::Todo)
    {
        let choice = start(after).map_or_else(|| virtual_choice(Status::Todo), StatusChoice::from);
        return (choice, true);
    }
    let same_kind = step_for_kind(after, source.kind).map(StatusChoice::from);
    if !definitions::is_open(source.kind) {
        return (
            same_kind.unwrap_or_else(|| virtual_choice(source.kind)),
            true,
        );
    }
    let choice = same_kind
        .or_else(|| {
            if source.kind == Status::InReview {
                after
                    .iter()
                    .rev()
                    .find(|step| step.kind == Status::InProgress)
                    .map(StatusChoice::from)
            } else {
                None
            }
        })
        .or_else(|| after.first().map(StatusChoice::from))
        .unwrap_or_else(|| virtual_choice(source.kind));
    (choice, false)
}

fn steps_for<'a>(
    owners: &'a BTreeMap<String, StoredWorkflow>,
    id: Option<&str>,
) -> &'a [WorkflowStep] {
    owners
        .get(id.unwrap_or(EVERYDAY))
        .filter(|owner| !owner.trashed)
        .map_or(&[], |owner| owner.workflow.steps.as_slice())
}

fn choices(steps: &[WorkflowStep], proposed: &StatusChoice) -> Vec<StatusChoice> {
    let mut choices: Vec<_> = if steps.is_empty() {
        definitions::virtual_steps()
            .iter()
            .map(StatusChoice::from)
            .collect()
    } else {
        steps.iter().map(StatusChoice::from).collect()
    };
    if !choices.iter().any(|choice| choice.id == proposed.id) {
        choices.push(proposed.clone());
    }
    choices
}

fn mapping(
    groups: &mut BTreeMap<String, MappingGroup>,
    source: StatusChoice,
    owner: Option<&str>,
    proposed: &StatusChoice,
    targets: &[WorkflowStep],
) -> String {
    let owner = owner.unwrap_or(EVERYDAY);
    let key = format!("{owner}:{}", source.id);
    let group = groups.entry(key.clone()).or_insert_with(|| MappingGroup {
        key: key.clone(),
        source,
        workflow_id: owner.into(),
        count: 0,
        suggested: proposed.clone(),
        choices: choices(targets, proposed),
    });
    group.count += 1;
    key
}

fn status_changes(before: &[WorkflowStep], after: &[WorkflowStep]) -> bool {
    if before.len() != after.len() {
        return true;
    }
    before.iter().any(|old| {
        after
            .iter()
            .find(|next| next.id == old.id)
            .is_none_or(|next| {
                old.kind != next.kind || old.default != next.default || old.start != next.start
            })
    }) || Status::ALL.into_iter().any(|kind| {
        step_for_kind(before, kind).map(|step| &step.id)
            != step_for_kind(after, kind).map(|step| &step.id)
    })
}

pub(super) fn plan_setup(
    connection: &Connection,
    old_owners: &BTreeMap<String, StoredWorkflow>,
    new_owners: &BTreeMap<String, StoredWorkflow>,
    old_types: &BTreeMap<String, StoredType>,
    new_types: &BTreeMap<String, StoredType>,
    old_projects: &BTreeMap<String, project::Policy>,
    new_projects: &BTreeMap<String, project::Policy>,
) -> Result<Moves, Error> {
    let types_changed = new_types.iter().any(|(id, next)| {
        old_types.get(id).is_none_or(|old| {
            old.trashed != next.trashed
                || old.projects != next.projects
                || old.ticket_type.workflow_id != next.ticket_type.workflow_id
        })
    });
    let statuses_changed = new_owners.iter().any(|(id, next)| {
        old_owners.get(id).is_none_or(|old| {
            old.trashed != next.trashed || status_changes(&old.workflow.steps, &next.workflow.steps)
        })
    });
    if !types_changed && !statuses_changed && old_projects == new_projects {
        return Ok(Moves {
            tickets: Vec::new(),
            groups: Vec::new(),
        });
    }
    let mut owners = BTreeMap::new();
    let mut steps = BTreeMap::new();
    let mut pairs = connection.prepare_cached(
        "SELECT DISTINCT project_id, chosen_type, type_id, type_tag IS NOT NULL FROM tickets",
    )?;
    let pairs = pairs.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, bool>(3)?,
        ))
    })?;
    for pair in pairs {
        let (project, chosen, previous_type, has_alias) = pair?;
        let is_live = |id: &String| new_types.get(id).is_some_and(|kind| !kind.trashed);
        let live_type = chosen
            .as_ref()
            .filter(|id| is_live(id))
            .or_else(|| previous_type.as_ref().filter(|id| is_live(id)))
            .cloned();
        let derived_alias = has_alias
            && chosen
                .as_ref()
                .is_none_or(|id| old_types.get(id).is_none_or(|kind| kind.trashed))
            && previous_type
                .as_ref()
                .is_some_and(|id| new_types.get(id).is_some_and(|kind| kind.trashed));
        let next_chosen = chosen
            .as_ref()
            .filter(|id| derived_alias || new_types.get(*id).is_none_or(|kind| !kind.trashed))
            .cloned();
        let policy = |projects: &BTreeMap<String, project::Policy>| {
            project.as_ref().and_then(|id| projects.get(id)).cloned()
        };
        let old = project::owner(
            old_owners,
            project.as_deref(),
            policy(old_projects).as_ref(),
            previous_type.as_ref().and_then(|id| old_types.get(id)),
        )
        .map(str::to_owned);
        let new = project::owner(
            new_owners,
            project.as_deref(),
            policy(new_projects).as_ref(),
            live_type.as_ref().and_then(|id| new_types.get(id)),
        )
        .map(str::to_owned);
        let definitions_changed = status_changes(
            steps_for(old_owners, old.as_deref()),
            steps_for(new_owners, new.as_deref()),
        );
        if old == new && !definitions_changed && previous_type == live_type && chosen == next_chosen
        {
            continue;
        }
        for owner in [&old, &new].into_iter().flatten() {
            if !old_owners.contains_key(owner)
                && !new_owners.contains_key(owner)
                && !steps.contains_key(owner)
            {
                steps.insert(owner.clone(), owner_steps(connection, Some(owner))?);
            }
        }
        owners.insert(
            (project, chosen, previous_type, has_alias),
            (old, new, live_type, next_chosen, derived_alias),
        );
    }
    if owners.is_empty() {
        return Ok(Moves {
            tickets: Vec::new(),
            groups: Vec::new(),
        });
    }
    let filters = serde_json::to_string(&owners.keys().collect::<Vec<_>>())?;
    let mut stmt = connection.prepare_cached(&format!(
        "SELECT {ASSIGNMENT_COLUMNS} FROM json_each(?1) f
         JOIN tickets t ON t.project_id IS json_extract(f.value, '$[0]')
                       AND t.chosen_type IS json_extract(f.value, '$[1]')
                       AND t.type_id IS json_extract(f.value, '$[2]')
                       AND (t.type_tag IS NOT NULL) = json_extract(f.value, '$[3]')
         ORDER BY t.id",
    ))?;
    let mut groups = BTreeMap::new();
    let mut tickets = Vec::new();
    for before in stmt.query_map([filters], assignment)? {
        let before = before?;
        let Some(position) = before.position.as_ref() else {
            continue;
        };
        let key = (
            position.project.clone(),
            before.chosen.clone(),
            position.type_id.clone(),
            before.type_tag.is_some(),
        );
        let Some((old, new, live_type, chosen, derived_alias)) = owners.get(&key) else {
            continue;
        };
        let mut destination = position.clone();
        destination.type_id.clone_from(live_type);
        let source_status;
        let mut group = None;
        let mut copied = false;
        if position.step.as_deref() != Some(statuses::NEEDS_INFO_STATUS_ID) {
            let old_steps = old
                .as_ref()
                .and_then(|owner| steps.get(owner))
                .map_or_else(|| steps_for(old_owners, old.as_deref()), Vec::as_slice);
            let new_steps = new
                .as_ref()
                .and_then(|owner| steps.get(owner))
                .map_or_else(|| steps_for(new_owners, new.as_deref()), Vec::as_slice);
            let source = shown(old_steps, position);
            source_status = stored(&source);
            let copied_step = new
                .as_ref()
                .and_then(|id| new_owners.get(id))
                .filter(|stored| {
                    old.is_some()
                        && stored.workflow.project_id == position.project
                        && &stored.workflow.copy_of == old
                })
                .and_then(|stored| {
                    let id = definitions::copy_step_id(&stored.workflow.id, &source.id);
                    new_steps.iter().find(|step| step.id == id)
                });
            if let Some(step) = copied_step.filter(|step| step.kind == source.kind) {
                destination.step = Some(step.id.clone());
                copied = true;
            } else if old != new
                && new
                    .as_ref()
                    .and_then(|id| new_owners.get(id))
                    .is_some_and(|stored| {
                        old.is_some()
                            && stored.workflow.project_id == position.project
                            && &stored.workflow.copy_of == old
                            && source_status.is_none()
                            && step_for_kind(new_steps, source.kind).is_none()
                    })
            {
                copied = true;
            } else if old != new {
                let restored_step = old
                    .as_ref()
                    .and_then(|id| old_owners.get(id))
                    .filter(|stored| {
                        stored.workflow.project_id == position.project
                            && stored.workflow.copy_of.is_some()
                            && &stored.workflow.copy_of == new
                    })
                    .and_then(|stored| {
                        new_steps.iter().find(|step| {
                            definitions::copy_step_id(&stored.workflow.id, &step.id) == source.id
                        })
                    });
                let proposed = restored_step
                    .map(StatusChoice::from)
                    .unwrap_or_else(|| closest(old_steps, new_steps, &source).0);
                destination.kind = proposed.kind;
                destination.step = stored(&proposed);
                group = Some(mapping(
                    &mut groups,
                    source,
                    new.as_deref(),
                    &proposed,
                    new_steps,
                ));
            } else if let Some(retained) = new_steps.iter().find(|step| step.id == source.id) {
                destination.kind = retained.kind;
                if position.kind != retained.kind {
                    destination.step = Some(retained.id.clone());
                    group = Some(mapping(
                        &mut groups,
                        source,
                        new.as_deref(),
                        &retained.into(),
                        std::slice::from_ref(retained),
                    ));
                } else if shown(new_steps, position).id != source.id {
                    // An implicit old default stays where it showed before the edit.
                    destination.step = Some(retained.id.clone());
                }
            } else if source_status.is_some() {
                let (proposed, _) = closest(old_steps, new_steps, &source);
                destination.kind = proposed.kind;
                destination.step = stored(&proposed);
                group = Some(mapping(
                    &mut groups,
                    source,
                    new.as_deref(),
                    &proposed,
                    new_steps,
                ));
            }
        } else {
            source_status = position.step.clone();
        }
        if &destination != position || chosen != &before.chosen || group.is_some() {
            tickets.push(Move {
                before,
                chosen: chosen.clone(),
                destination,
                source_status,
                group,
                copied,
                derived_alias: *derived_alias,
            });
        }
    }
    Ok(Moves {
        tickets,
        groups: groups.into_values().collect(),
    })
}

pub(super) fn plan_tag_conversion(
    connection: &Connection,
    replacements: &BTreeMap<String, String>,
    owners: &BTreeMap<String, StoredWorkflow>,
    types: &BTreeMap<String, StoredType>,
    projects: &BTreeMap<String, project::Policy>,
) -> Result<Moves, Error> {
    let mut groups = BTreeMap::new();
    let mut tickets = Vec::new();
    for (id, next) in replacements {
        let before = ticket_assignment(connection, id)?;
        let Some(position) = before.position.as_ref() else {
            continue;
        };
        if position.step.as_deref() == Some(statuses::NEEDS_INFO_STATUS_ID) {
            continue;
        }
        let project_id = position.project.as_deref();
        let policy = project_id.and_then(|id| projects.get(id));
        let old_owner = project::owner(
            owners,
            project_id,
            policy,
            position.type_id.as_ref().and_then(|id| types.get(id)),
        );
        let new_owner = project::owner(owners, project_id, policy, types.get(next));
        if old_owner == new_owner {
            continue;
        }
        let owned_steps = |owner: Option<&str>| {
            if owner.is_some_and(|id| !owners.contains_key(id)) {
                owner_steps(connection, owner)
            } else {
                Ok(steps_for(owners, owner).to_vec())
            }
        };
        let old_steps = owned_steps(old_owner)?;
        let new_steps = owned_steps(new_owner)?;
        let source = shown(&old_steps, position);
        let source_status = stored(&source);
        let default = || {
            step_for_kind(&new_steps, position.kind)
                .map(StatusChoice::from)
                .unwrap_or_else(|| virtual_choice(position.kind))
        };
        let proposed = match position.step.as_ref() {
            Some(_) => exact(&new_steps, &source)
                .filter(|step| step.kind == position.kind)
                .unwrap_or_else(default),
            None => default(),
        };
        let group = mapping(&mut groups, source, new_owner, &proposed, &new_steps);
        let destination = Position {
            project: position.project.clone(),
            type_id: Some(next.clone()),
            kind: position.kind,
            step: stored(&proposed),
        };
        tickets.push(Move {
            chosen: before.chosen.clone(),
            before,
            destination,
            source_status,
            group: Some(group),
            copied: false,
            derived_alias: true,
        });
    }
    Ok(Moves {
        tickets,
        groups: groups.into_values().collect(),
    })
}

pub(super) fn owner_steps(
    connection: &Connection,
    owner: Option<&str>,
) -> Result<Vec<WorkflowStep>, Error> {
    let mut stmt = connection.prepare_cached(
        "SELECT s.id, s.name, s.kind, s.color, s.is_default, COALESCE(m.start, 0),
                o.outcomes, COALESCE(o.only_outcomes, 0), m.who, COALESCE(m.says, ''),
                COALESCE(m.always_asks, 0), COALESCE(m.about, '')
           FROM project_statuses s LEFT JOIN workflow_steps m ON m.status_id = s.id
           LEFT JOIN workflow_outcomes o ON o.status_id = s.id
          WHERE s.project_id IS ?1 AND s.trashed = 0
          ORDER BY s.position, s.id",
    )?;
    let mut rows = stmt.query([owner])?;
    let mut steps = Vec::new();
    while let Some(row) = rows.next()? {
        steps.push(WorkflowStep {
            id: row.get(0)?,
            name: row.get(1)?,
            kind: row.get::<_, String>(2)?.parse()?,
            color: row.get(3)?,
            default: row.get(4)?,
            start: row.get(5)?,
            outcomes: outcomes::deserialize(row.get(6)?)?,
            only_outcomes: row.get(7)?,
            who: definitions::read_who(row.get(8)?)?,
            says: row.get(9)?,
            always_asks: row.get(10)?,
            about: row.get(11)?,
        });
    }
    Ok(steps)
}

pub(super) fn plan_home(
    connection: &Connection,
    before: Assignment,
    project: Option<String>,
    chosen: Option<String>,
    type_id: Option<String>,
    explicit: Option<(Status, Option<&str>)>,
    mut review: Option<&mut BTreeMap<String, MappingGroup>>,
) -> Result<Option<Move>, Error> {
    let Some(position) = before.position.as_ref() else {
        return Err(validation("that ticket has no status"));
    };
    if position.project == project && before.chosen == chosen && position.type_id == type_id {
        return Ok(None);
    }
    let old_owner = statuses::owner_for_type(
        connection,
        position.project.as_deref(),
        position.type_id.as_deref(),
    )?;
    let new_owner = statuses::owner_for_type(connection, project.as_deref(), type_id.as_deref())?;
    let old_steps = owner_steps(connection, old_owner.as_deref())?;
    let source = shown(&old_steps, position);
    let mut destination = position.clone();
    destination.project = project;
    destination.type_id = type_id;
    let mut group = None;
    let waiting = position.step.as_deref() == Some(statuses::NEEDS_INFO_STATUS_ID);
    if (old_owner != new_owner && !waiting) || explicit.is_some() {
        let new_steps = owner_steps(connection, new_owner.as_deref())?;
        let (target, obvious) = if let Some((kind, id)) = explicit {
            let requested = match id {
                Some(id) => new_steps
                    .iter()
                    .find(|step| step.id == id && step.kind == kind),
                None if kind == Status::Todo => {
                    step_for_kind(&new_steps, kind).or_else(|| start(&new_steps))
                }
                None => step_for_kind(&new_steps, kind),
            };
            (
                requested.map_or_else(|| virtual_choice(kind), StatusChoice::from),
                true,
            )
        } else {
            closest(&old_steps, &new_steps, &source)
        };
        destination.step = stored(&target);
        destination.kind = target.kind;
        if !obvious && let Some(ref mut groups) = review {
            group = Some(mapping(
                groups,
                source.clone(),
                new_owner.as_deref(),
                &target,
                &new_steps,
            ));
        }
    }
    Ok(Some(Move {
        before,
        chosen,
        destination,
        source_status: stored(&source),
        group,
        copied: false,
        derived_alias: false,
    }))
}

/// A removed start follows the reviewed move when its target can start work.
pub(super) fn transfer_deleted_start(
    change: &mut WorkflowWrite,
    groups: &[MappingGroup],
    selections: &BTreeMap<String, String>,
) {
    let steps = &mut change.after.workflow.steps;
    let Some(removed) = change
        .before
        .as_ref()
        .and_then(|before| start(&before.workflow.steps))
        .filter(|old| !steps.iter().any(|next| next.id == old.id))
    else {
        return;
    };
    if change.after.trashed || steps.iter().any(|step| step.start) {
        return;
    }
    let proposed = groups
        .iter()
        .find(|group| {
            group.workflow_id == change.after.workflow.id && group.source.id == removed.id
        })
        .map(|group| selections.get(&group.key).unwrap_or(&group.suggested.id))
        .filter(|id| {
            steps
                .iter()
                .any(|step| &step.id == *id && definitions::is_open(step.kind))
        })
        .cloned();
    let next = proposed.or_else(|| start(steps).map(|step| step.id.clone()));
    if let Some(next) = next
        && let Some(step) = steps.iter_mut().find(|step| step.id == next)
    {
        step.start = true;
    }
}

pub(super) fn transfer_deleted_outcomes(
    change: &mut super::definitions::WorkflowWrite,
    groups: &[MappingGroup],
    choices: &BTreeMap<String, String>,
) {
    let Some(before) = &change.before else {
        return;
    };
    let old = &before.workflow.steps;
    let new = change.after.workflow.steps.clone();
    for step in &mut change.after.workflow.steps {
        step.outcomes.retain_mut(|outcome| {
            let super::WorkflowOutcomeTarget::Step { id } = &mut outcome.to else {
                return true;
            };
            if new.iter().any(|step| &step.id == id) {
                return true;
            }
            let Some(deleted) = old.iter().find(|step| &step.id == id) else {
                // The step may have been deleted on another computer. Keep the saved
                // route visible with its fallback until someone chooses a target.
                return true;
            };
            let target = groups
                .iter()
                .find(|group| {
                    group.source.id == *id && group.workflow_id == change.after.workflow.id
                })
                .map(|group| {
                    choices
                        .get(&group.key)
                        .and_then(|chosen| group.choices.iter().find(|choice| &choice.id == chosen))
                        .unwrap_or(&group.suggested)
                        .clone()
                })
                .unwrap_or_else(|| closest(old, &new, &deleted.into()).0);
            if target.id == step.id || target.id.starts_with("builtin-") {
                return false;
            }
            *id = target.id;
            true
        });
    }
}

pub(super) fn apply_choice(
    moved: &mut Move,
    groups: &[MappingGroup],
    selections: &BTreeMap<String, String>,
) -> Result<(), Error> {
    if let Some(key) = &moved.group
        && let Some(target) = selections.get(key)
    {
        let choice = groups
            .iter()
            .find(|group| &group.key == key)
            .and_then(|group| group.choices.iter().find(|choice| &choice.id == target))
            .ok_or_else(|| validation("choose a status offered in this review"))?;
        moved.destination.kind = choice.kind;
        moved.destination.step = stored(choice);
    }
    Ok(())
}

/// Whether the move gives the ticket a new status, and so a new visit.
pub(super) fn changes_status(
    previous: &Position,
    kind: Status,
    step: Option<&str>,
    source_status: Option<&str>,
) -> bool {
    previous.kind != kind || (previous.step.as_deref() != step && source_status != step)
}

pub(super) fn write(
    connection: &Connection,
    before: &Assignment,
    chosen: Option<&str>,
    type_tag: Option<&str>,
    destination: &Position,
    source_status: Option<&str>,
    agent: Option<&str>,
) -> Result<(), Error> {
    let Some(previous) = before.position.as_ref() else {
        return Err(validation("the ticket's previous status was not recorded"));
    };
    crate::dispatch::before_ticket_change(connection, &before.id)?;
    connection
        .prepare_cached(
            "UPDATE tickets SET project_id = ?1, chosen_type = ?2, type_id = ?3,
             status = ?4, project_status_id = ?5, type_tag = ?7 WHERE id = ?6",
        )?
        .execute(params![
            destination.project,
            chosen,
            destination.type_id,
            destination.kind.to_string(),
            destination.step,
            before.id,
            type_tag,
        ])?;
    if before.chosen.as_deref() != chosen || before.type_tag.as_deref() != type_tag {
        record_type_change(
            connection,
            &before.id,
            previous.type_id.as_deref().or(before.chosen.as_deref()),
            destination.type_id.as_deref().or(chosen),
            agent,
        )?;
    }
    if previous.project != destination.project {
        history::record(
            connection,
            &before.id,
            "project",
            previous.project.as_deref().unwrap_or_default(),
            destination.project.as_deref().unwrap_or_default(),
            agent,
        )?;
    }
    if changes_status(
        previous,
        destination.kind,
        destination.step.as_deref(),
        source_status,
    ) {
        let number = history::record_status_at(
            connection,
            &before.id,
            &previous.kind.to_string(),
            &destination.kind.to_string(),
            agent,
            None,
            (source_status, destination.step.as_deref()),
        )?;
        if !matches!(
            events::actor(connection)?,
            Some(events::Acting::StatusSetup)
        ) {
            let came_with = if previous.project != destination.project {
                "project"
            } else {
                "type"
            };
            connection.execute(
                "INSERT INTO workflow_visit_details(number, came_with) VALUES (?1, ?2)",
                params![number, came_with],
            )?;
        }
    }
    Ok(())
}
