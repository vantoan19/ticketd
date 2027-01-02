//! The status definitions owned by a named Workflow live beside Workspace and Project statuses.

use super::*;
use crate::{Status, statuses};

pub(crate) const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";

pub(super) const MIGRATION: Migration = Migration {
    id: "workflows.status-ownership",
    requires: &["ticket-types", "statuses.project-status-source"],
    apply: migrate,
    tables: &[
        Table::exported(
            "ticket_types",
            "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, workflow_id",
            Moves,
        ),
        Table::exported(
            "workflows",
            "id, name, about, project_id, copy_of, position, trashed",
            Moves,
        ),
        Table::exported("workflow_steps", "status_id, start", Moves),
    ],
};

fn migrate(transaction: &Transaction<'_>) -> Result<(), Error> {
    transaction.execute_batch(
        "CREATE TABLE workflows (
             id TEXT NOT NULL PRIMARY KEY, name TEXT NOT NULL, about TEXT NOT NULL DEFAULT '',
             project_id TEXT, copy_of TEXT, position INTEGER NOT NULL DEFAULT 0,
             trashed INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE workflow_steps (
             status_id TEXT NOT NULL PRIMARY KEY, start INTEGER NOT NULL DEFAULT 0);
         ALTER TABLE ticket_types ADD COLUMN workflow_id TEXT;
         CREATE INDEX tickets_place ON tickets(trashed, project_id, type_id, status, project_status_id);",
    )?;
    statuses::migrate_typed_ticket_rules(transaction)?;
    crate::sync::capture::migrate_workflow_setup_capture(transaction)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub about: String,
    pub project_id: Option<String>,
    pub copy_of: Option<String>,
    pub steps: Vec<WorkflowStep>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStep {
    pub id: String,
    pub name: String,
    pub kind: Status,
    pub color: TicketTagColor,
    pub default: bool,
    pub start: bool,
    /// What happens here, in one line.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<StepWho>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub says: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<WorkflowOutcome>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "is_false")]
    pub only_outcomes: bool,
    /// A review that asks you also in a Plan that is reviewed once.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "is_false")]
    pub always_asks: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StepWho {
    You,
    Holder,
    Nobody,
    Agent {
        agent: String,
        starts: StepStarts,
        access: StepAccess,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asks_for: Option<StepAccess>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStarts {
    ByHand,
    ByItself,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepAccess {
    Read,
    Check,
    Edit,
}

pub(super) fn read_who(value: Option<String>) -> Result<Option<StepWho>, Error> {
    value
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(Into::into)
}

impl WorkflowStep {
    pub(crate) fn person_reviews(&self) -> bool {
        self.kind == Status::InReview && matches!(self.who, None | Some(StepWho::You))
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepEntries {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub name: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub kind: Option<Status>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub color: Option<TicketTagColor>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub default: Option<bool>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub start: Option<bool>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub about: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub who: Option<StepWho>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub says: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub outcomes: Option<Vec<WorkflowOutcome>>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub only_outcomes: Option<bool>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub always_asks: Option<bool>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusChoice {
    pub id: String,
    pub name: String,
    pub kind: Status,
    pub color: TicketTagColor,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappingGroup {
    pub key: String,
    pub source: StatusChoice,
    pub workflow_id: String,
    pub count: u32,
    pub suggested: StatusChoice,
    pub choices: Vec<StatusChoice>,
}

impl From<&WorkflowStep> for StatusChoice {
    fn from(step: &WorkflowStep) -> Self {
        Self {
            id: step.id.clone(),
            name: step.name.clone(),
            kind: step.kind,
            color: step.color,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct StoredWorkflow {
    pub(super) workflow: Workflow,
    pub(super) position: i64,
    pub(super) trashed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct WorkflowWrite {
    pub(super) before: Option<StoredWorkflow>,
    pub(super) after: StoredWorkflow,
}

pub(super) fn read(connection: &Connection) -> Result<BTreeMap<String, StoredWorkflow>, Error> {
    let mut workflows = connection
        .prepare_cached(
            "SELECT id, name, about, project_id, copy_of, position, trashed FROM workflows",
        )?
        .query_map([], |row| {
            let id: String = row.get(0)?;
            Ok((
                id.clone(),
                StoredWorkflow {
                    workflow: Workflow {
                        id,
                        name: row.get(1)?,
                        about: row.get(2)?,
                        project_id: row.get(3)?,
                        copy_of: row.get(4)?,
                        steps: Vec::new(),
                    },
                    position: row.get(5)?,
                    trashed: row.get(6)?,
                },
            ))
        })?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    workflows
        .entry(EVERYDAY.into())
        .or_insert_with(|| StoredWorkflow {
            workflow: Workflow {
                id: EVERYDAY.into(),
                name: "Everyday".into(),
                about: String::new(),
                project_id: None,
                copy_of: None,
                steps: Vec::new(),
            },
            position: 0,
            trashed: false,
        });
    let mut stmt = connection.prepare_cached(
        "SELECT s.project_id, s.id, s.name, s.kind, s.color, s.is_default, COALESCE(m.start, 0),
                o.outcomes, COALESCE(o.only_outcomes, 0), m.who, COALESCE(m.says, ''),
                COALESCE(m.always_asks, 0), COALESCE(m.about, '')
         FROM project_statuses s LEFT JOIN workflow_steps m ON m.status_id = s.id
         LEFT JOIN workflow_outcomes o ON o.status_id = s.id
         WHERE s.trashed = 0 AND (s.project_id IS NULL OR s.project_id IN (SELECT id FROM workflows)
                                  OR s.project_id IN (SELECT id FROM projects))
         ORDER BY s.position, s.id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let owner: Option<String> = row.get(0)?;
        let owner = owner.as_deref().unwrap_or(EVERYDAY);
        let stored = workflows
            .entry(owner.into())
            .or_insert_with(|| StoredWorkflow {
                workflow: Workflow {
                    id: owner.into(),
                    name: "Project statuses".into(),
                    about: String::new(),
                    project_id: Some(owner.into()),
                    copy_of: None,
                    steps: Vec::new(),
                },
                trashed: false,
                position: 0,
            });
        stored.workflow.steps.push(WorkflowStep {
            id: row.get(1)?,
            name: row.get(2)?,
            kind: row.get::<_, String>(3)?.parse()?,
            color: row.get(4)?,
            default: row.get(5)?,
            start: row.get(6)?,
            outcomes: outcomes::deserialize(row.get(7)?)?,
            only_outcomes: row.get(8)?,
            who: read_who(row.get(9)?)?,
            says: row.get(10)?,
            always_asks: row.get(11)?,
            about: row.get(12)?,
        });
    }
    Ok(workflows)
}

pub(super) fn ordered_live(values: BTreeMap<String, StoredWorkflow>) -> Vec<Workflow> {
    let mut live: Vec<_> = values
        .into_values()
        .filter(|stored| !stored.trashed && !private_statuses(&stored.workflow))
        .collect();
    live.sort_by(|left, right| {
        (left.position, &left.workflow.id).cmp(&(right.position, &right.workflow.id))
    });
    live.into_iter()
        .map(|stored| {
            let mut workflow = stored.workflow;
            if workflow.id == EVERYDAY && workflow.steps.is_empty() {
                workflow.steps = virtual_steps();
            }
            display_defaults(&mut workflow.steps);
            workflow
        })
        .collect()
}

pub(super) fn display_defaults(steps: &mut [WorkflowStep]) {
    let has_start = steps.iter().any(|step| step.start);
    for kind in Status::ALL {
        let first = steps
            .iter()
            .position(|step| step.kind == kind && step.default)
            .or_else(|| steps.iter().position(|step| step.kind == kind));
        for (index, step) in steps
            .iter_mut()
            .enumerate()
            .filter(|(_, step)| step.kind == kind)
        {
            step.default = Some(index) == first;
        }
    }
    if !has_start {
        let todo = steps
            .iter()
            .position(|step| step.kind == Status::Todo && step.default);
        let open = steps.iter().position(|step| is_open(step.kind));
        if let Some(index) = todo.or(open) {
            steps[index].start = true;
        }
    }
}

pub(super) fn virtual_steps() -> Vec<WorkflowStep> {
    statuses::builtin_steps()
        .map(|(kind, color)| WorkflowStep {
            id: builtin_id(kind),
            name: kind.to_string(),
            kind,
            color,
            default: true,
            outcomes: Vec::new(),
            only_outcomes: false,
            always_asks: false,
            about: String::new(),
            who: None,
            says: String::new(),
            start: kind == Status::Todo,
        })
        .collect()
}

pub(super) fn is_open(kind: Status) -> bool {
    kind.is_local_progress()
}

pub(crate) fn builtin_id(kind: Status) -> String {
    format!("builtin-{}", kind.workflow_rank())
}

pub(super) fn name(value: &str, what: &str) -> Result<String, Error> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 80 || value.chars().any(char::is_control) {
        Err(validation(format!(
            "give the {what} a name of 1 to 80 characters on one line"
        )))
    } else {
        Ok(value.into())
    }
}

pub(super) fn id_for(
    requested: Option<&str>,
    seed: &str,
    index: usize,
    namespace: &str,
) -> Result<String, Error> {
    match requested {
        Some(id) => Uuid::parse_str(id)
            .map(|id| id.to_string())
            .map_err(|_| validation("give this Workflow or status a valid ID")),
        None => Ok(Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("{namespace}:{seed}:{index}").as_bytes(),
        )
        .to_string()),
    }
}

pub(super) fn live<'a>(
    workflows: &'a BTreeMap<String, StoredWorkflow>,
    id: &str,
) -> Result<&'a StoredWorkflow, Error> {
    workflows
        .get(id)
        .filter(|stored| !stored.trashed && !private_statuses(&stored.workflow))
        .ok_or_else(|| validation("that Workflow is no longer available"))
}

pub(crate) fn copy_step_id(workflow: &str, source: &str) -> String {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("workflow-step:{workflow}:{source}").as_bytes(),
    )
    .to_string()
}

fn copy_steps(steps: &mut [WorkflowStep], workflow: &str) {
    let step_ids = steps
        .iter()
        .map(|step| (step.id.clone(), copy_step_id(workflow, &step.id)))
        .collect::<BTreeMap<_, _>>();
    for step in steps {
        step.id = copy_step_id(workflow, &step.id);
        outcomes::copy_outcomes(step, &step_ids);
    }
}

pub(super) fn project_copy(
    workflows: &mut BTreeMap<String, StoredWorkflow>,
    project: &str,
    source: &str,
) -> Result<String, Error> {
    let original = live(workflows, source)?;
    if original.workflow.project_id.is_some()
        || source == EVERYDAY
        || original.workflow.steps.is_empty()
    {
        return Err(validation(
            "choose an available named Workspace Workflow to copy",
        ));
    }
    let id = project::copy_id(project, source);
    if workflows.get(&id).is_some_and(|stored| !stored.trashed) {
        return Err(validation(
            "this Project already has its own copy of this Workflow",
        ));
    }
    let mut copy = original.clone();
    copy.workflow.id.clone_from(&id);
    copy.workflow.project_id = Some(project.into());
    copy.workflow.copy_of = Some(source.into());
    copy_steps(&mut copy.workflow.steps, &id);
    workflows.insert(id.clone(), copy);
    Ok(id)
}

pub(super) fn save(
    workflows: &mut BTreeMap<String, StoredWorkflow>,
    id: Option<&str>,
    from: Option<&str>,
    next_name: Option<&str>,
    about: Option<&str>,
    seed: &str,
    index: usize,
) -> Result<String, Error> {
    save_scoped(workflows, (id, None), from, next_name, about, seed, index)
}

pub(super) fn save_scoped(
    workflows: &mut BTreeMap<String, StoredWorkflow>,
    (id, project): (Option<&str>, Option<&str>),
    from: Option<&str>,
    next_name: Option<&str>,
    about: Option<&str>,
    seed: &str,
    index: usize,
) -> Result<String, Error> {
    let id = id_for(id, seed, index, "workflow")?;
    let existing = workflows.get(&id);
    if existing.is_some_and(|stored| stored.trashed) {
        return Err(validation("that Workflow was deleted"));
    }
    if existing.is_some() && (from.is_some() || project.is_some()) {
        return Err(validation("choose a new Workflow for the copy"));
    }
    let requested_name = next_name
        .or_else(|| existing.map(|stored| stored.workflow.name.as_str()))
        .ok_or_else(|| validation("give the Workflow a name"))?;
    let name = name(requested_name, "Workflow")?;
    if workflows.values().any(|stored| {
        !stored.trashed
            && stored.workflow.id != id
            && stored.workflow.project_id.as_deref()
                == existing
                    .and_then(|item| item.workflow.project_id.as_deref())
                    .or(project)
            && name_key(&stored.workflow.name) == name_key(&name)
    }) {
        return Err(validation(format!(
            "a Workflow named {name:?} already exists"
        )));
    }
    let mut next = match existing {
        Some(stored) => stored.clone(),
        None => {
            let mut steps = match from {
                Some(source) => {
                    let stored = live(workflows, source)?;
                    if source == EVERYDAY && stored.workflow.steps.is_empty() {
                        virtual_steps()
                    } else {
                        stored.workflow.steps.clone()
                    }
                }
                None => Vec::new(),
            };
            copy_steps(&mut steps, &id);
            StoredWorkflow {
                workflow: Workflow {
                    id: id.clone(),
                    name: name.clone(),
                    about: String::new(),
                    project_id: project.map(str::to_owned),
                    copy_of: from.map(str::to_owned),
                    steps,
                },
                position: workflows
                    .values()
                    .map(|stored| stored.position)
                    .max()
                    .unwrap_or_default()
                    .saturating_add(1),
                trashed: false,
            }
        }
    };
    next.workflow.name = name;
    if let Some(about) = about {
        if about.len() > 64 * 1024 {
            return Err(validation("Workflow description must be at most 64 KiB"));
        }
        next.workflow.about = about.into();
    }
    workflows.insert(id.clone(), next);
    Ok(id)
}

pub(super) fn private_statuses(workflow: &Workflow) -> bool {
    workflow.project_id.as_ref() == Some(&workflow.id)
}

pub(super) fn save_step(
    workflows: &mut BTreeMap<String, StoredWorkflow>,
    workflow: &str,
    id: Option<&str>,
    entries: &StepEntries,
    seed: &str,
    index: usize,
) -> Result<(), Error> {
    let id = id_for(id, seed, index, "step")?;
    if workflows.values().any(|stored| {
        stored.workflow.id != workflow && stored.workflow.steps.iter().any(|step| step.id == id)
    }) {
        return Err(validation("that status belongs to another Workflow"));
    }
    let legacy_owner = workflow == EVERYDAY
        || workflows
            .get(workflow)
            .is_some_and(|stored| private_statuses(&stored.workflow));
    if legacy_owner {
        if entries.name.is_some()
            || entries.kind.is_some()
            || entries.color.is_some()
            || entries.default.is_some()
            || entries.start.is_some()
        {
            return Err(validation(
                "edit Everyday statuses through the Workspace status editor",
            ));
        }
        let step = workflows
            .get_mut(workflow)
            .and_then(|stored| stored.workflow.steps.iter_mut().find(|step| step.id == id))
            .ok_or_else(|| validation("choose an existing Workspace status"))?;
        if let Some(values) = &entries.outcomes {
            step.outcomes = outcomes::clean(values, &step.id)?;
        }
        if let Some(only_outcomes) = entries.only_outcomes {
            step.only_outcomes = only_outcomes;
        }
        apply_step_owner(step, entries)?;
        return Ok(());
    }
    let workflow = named_mut(workflows, workflow)?;
    let position = workflow.steps.iter().position(|step| step.id == id);
    let current = position.map(|position| &workflow.steps[position]);
    let status_name = entries
        .name
        .as_deref()
        .or_else(|| current.map(|step| step.name.as_str()))
        .ok_or_else(|| validation("give the status a name"))?;
    let status_name = name(status_name, "status")?;
    if workflow
        .steps
        .iter()
        .any(|step| step.id != id && name_key(&step.name) == name_key(&status_name))
    {
        return Err(validation(format!(
            "a status named {status_name:?} already exists"
        )));
    }
    let kind = entries
        .kind
        .or_else(|| current.map(|step| step.kind))
        .ok_or_else(|| validation("choose what the status counts as"))?;
    if kind == Status::Duplicate {
        return Err(validation("Duplicate is available in every Workflow"));
    }
    let start = entries
        .start
        .or_else(|| current.map(|step| step.start))
        .unwrap_or(kind == Status::Todo && !workflow.steps.iter().any(|step| step.start));
    if start && !is_open(kind) {
        return Err(validation("the start must be an open status"));
    }
    let result_choices = match &entries.outcomes {
        Some(values) => outcomes::clean(values, &id)?,
        None => current
            .map(|step| step.outcomes.clone())
            .unwrap_or_default(),
    };
    let about = entries
        .about
        .clone()
        .unwrap_or_else(|| current.map(|step| step.about.clone()).unwrap_or_default());
    if about.len() > 64 * 1024 {
        return Err(validation("a step description is at most 64 KB"));
    }
    let mut next = WorkflowStep {
        id,
        about,
        who: current.and_then(|step| step.who.clone()),
        says: current.map(|step| step.says.clone()).unwrap_or_default(),
        always_asks: entries
            .always_asks
            .unwrap_or_else(|| current.is_some_and(|step| step.always_asks)),
        outcomes: result_choices,
        only_outcomes: entries
            .only_outcomes
            .unwrap_or_else(|| current.is_some_and(|step| step.only_outcomes)),
        name: status_name,
        kind,
        color: entries
            .color
            .or_else(|| current.map(|step| step.color))
            .unwrap_or(TicketTagColor::Neutral),
        default: entries
            .default
            .or_else(|| current.map(|step| step.default))
            .unwrap_or_else(|| !workflow.steps.iter().any(|step| step.kind == kind)),
        start,
    };
    apply_step_owner(&mut next, entries)?;
    for step in &mut workflow.steps {
        if next.start {
            step.start = false;
        }
        if next.default && step.kind == next.kind {
            step.default = false;
        }
    }
    match position {
        Some(position) => workflow.steps[position] = next,
        None => workflow.steps.push(next),
    }
    Ok(())
}

fn named_mut<'a>(
    workflows: &'a mut BTreeMap<String, StoredWorkflow>,
    id: &str,
) -> Result<&'a mut Workflow, Error> {
    if id == EVERYDAY {
        return Err(validation(
            "edit Everyday statuses through the Workspace status editor",
        ));
    }
    workflows
        .get_mut(id)
        .filter(|stored| !stored.trashed && !private_statuses(&stored.workflow))
        .map(|stored| &mut stored.workflow)
        .ok_or_else(|| validation("that Workflow is no longer available"))
}

pub(super) fn delete_step(
    workflows: &mut BTreeMap<String, StoredWorkflow>,
    id: &str,
) -> Result<String, Error> {
    let owner = workflows
        .values()
        .find(|stored| !stored.trashed && stored.workflow.steps.iter().any(|step| step.id == id))
        .ok_or_else(|| validation("that status is no longer available"))?
        .workflow
        .id
        .clone();
    named_mut(workflows, &owner)?
        .steps
        .retain(|step| step.id != id);
    Ok(owner)
}

pub(super) fn order_steps(
    workflows: &mut BTreeMap<String, StoredWorkflow>,
    id: &str,
    steps: &[String],
) -> Result<(), Error> {
    let workflow = named_mut(workflows, id)?;
    let ordered: Option<Vec<_>> = steps
        .iter()
        .map(|id| workflow.steps.iter().find(|step| step.id == *id).cloned())
        .collect();
    let Some(ordered) = ordered.filter(|order| {
        order.len() == workflow.steps.len()
            && steps.iter().collect::<HashSet<_>>().len() == order.len()
    }) else {
        return Err(validation("order every status in this Workflow once"));
    };
    workflow.steps = ordered;
    Ok(())
}

fn apply_step_owner(step: &mut WorkflowStep, entries: &StepEntries) -> Result<(), Error> {
    if let Some(who) = &entries.who {
        if let StepWho::Agent { agent, .. } = who
            && Uuid::parse_str(agent).is_err()
        {
            return Err(validation("choose a saved Agent"));
        }
        if matches!(who, StepWho::Agent { .. })
            && !matches!(step.who, Some(StepWho::Agent { .. }))
            && entries.outcomes.is_none()
            && !step.outcomes.iter().any(|outcome| {
                outcome.to == WorkflowOutcomeTarget::NeedsInfo
                    || name_key(&outcome.name) == "needs info"
            })
        {
            step.outcomes.push(WorkflowOutcome {
                id: Uuid::new_v5(
                    &Uuid::NAMESPACE_OID,
                    format!("needs-info:{}", step.id).as_bytes(),
                )
                .to_string(),
                name: "Needs info".into(),
                to: WorkflowOutcomeTarget::NeedsInfo,
            });
            step.outcomes = outcomes::clean(&step.outcomes, &step.id)?;
        }
        step.who = Some(who.clone());
    }
    if let Some(says) = &entries.says {
        step.says.clone_from(says);
    }
    Ok(())
}

pub(super) fn store(
    connection: &Connection,
    before: Option<&StoredWorkflow>,
    after: &StoredWorkflow,
) -> Result<(), Error> {
    let workflow = &after.workflow;
    let legacy_owner = workflow.id == EVERYDAY || private_statuses(workflow);
    if !private_statuses(workflow)
        && before.is_none_or(|stored| {
            stored.workflow.name != workflow.name
                || stored.workflow.about != workflow.about
                || stored.trashed != after.trashed
                || stored.position != after.position
        })
    {
        connection.execute(
            "INSERT INTO workflows (id, name, about, project_id, copy_of, position, trashed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, about=excluded.about,
                position=excluded.position, trashed=excluded.trashed",
            params![
                workflow.id,
                workflow.name,
                workflow.about,
                workflow.project_id,
                workflow.copy_of,
                after.position,
                after.trashed
            ],
        )?;
    }
    let previous = before.map_or(&[][..], |stored| stored.workflow.steps.as_slice());
    if legacy_owner {
        for step in &workflow.steps {
            store_step_entries(connection, step, previous)?;
        }
        return Ok(());
    }
    for step in previous {
        if after.trashed || !workflow.steps.iter().any(|next| next.id == step.id) {
            connection.execute(
                "UPDATE project_statuses SET trashed = 1 WHERE id = ?1",
                [&step.id],
            )?;
        }
    }
    if !after.trashed {
        for (index, step) in workflow.steps.iter().enumerate() {
            let position = i64::try_from(index).unwrap_or(i64::MAX);
            if before.is_some_and(|stored| !stored.trashed) && previous.get(index) == Some(step) {
                continue;
            }
            let written = connection.execute(
                "INSERT INTO project_statuses (id, project_id, name, kind, color, position, is_default, trashed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name, kind=excluded.kind,
                    color=excluded.color, position=excluded.position, is_default=excluded.is_default, trashed=0
                    WHERE project_statuses.project_id IS excluded.project_id",
                params![step.id, workflow.id, step.name, step.kind.to_string(), step.color.as_str(), position, step.default],
            )?;
            if written != 1 {
                return Err(validation("that status belongs to another Workflow"));
            }
            if !previous.iter().any(|old| old.id == step.id) {
                // A step that was here before left its entries behind.
                for table in ["workflow_steps", "workflow_outcomes"] {
                    connection.execute(
                        &format!("DELETE FROM {table} WHERE status_id = ?1"),
                        [&step.id],
                    )?;
                }
            }
            store_step_entries(connection, step, previous)?;
            let old_start = previous
                .iter()
                .find(|old| old.id == step.id)
                .is_some_and(|old| old.start);
            if step.start != old_start {
                connection.execute(
                    "INSERT INTO workflow_steps (status_id, start) VALUES (?1, ?2)
                     ON CONFLICT(status_id) DO UPDATE SET start=excluded.start",
                    params![step.id, step.start],
                )?;
            }
        }
    }
    Ok(())
}

fn store_step_entries(
    connection: &Connection,
    step: &WorkflowStep,
    previous: &[WorkflowStep],
) -> Result<(), Error> {
    let old = previous.iter().find(|old| old.id == step.id);
    if old.map_or(!step.outcomes.is_empty() || step.only_outcomes, |old| {
        old.outcomes != step.outcomes || old.only_outcomes != step.only_outcomes
    }) {
        outcomes::store(connection, &step.id, &step.outcomes, step.only_outcomes)?;
    }
    if old.map_or(!step.about.is_empty(), |old| old.about != step.about) {
        super::step_about::store(connection, &step.id, &step.about)?;
    }
    let set = step.who.is_some() || !step.says.is_empty() || step.always_asks;
    if old.map_or(set, |old| {
        old.who != step.who || old.says != step.says || old.always_asks != step.always_asks
    }) {
        store_owner_fields(
            connection,
            &step.id,
            step.who.as_ref(),
            &step.says,
            step.always_asks,
        )?;
    }
    Ok(())
}

pub(crate) fn store_owner_fields(
    connection: &Connection,
    step: &str,
    who: Option<&StepWho>,
    says: &str,
    always_asks: bool,
) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO workflow_steps (status_id, who, says, always_asks) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(status_id) DO UPDATE SET who=excluded.who, says=excluded.says,
             always_asks=excluded.always_asks",
        params![
            step,
            who.map(serde_json::to_string).transpose()?,
            says,
            always_asks
        ],
    )?;
    Ok(())
}

/// The file field keeps an Agent and their access together as one merge value.
pub(crate) fn owner_to_wire(owner: &StepWho) -> Result<String, Error> {
    let value = match owner {
        StepWho::You => serde_json::json!("you"),
        StepWho::Holder => serde_json::json!("holder"),
        StepWho::Nobody => serde_json::json!("nobody"),
        StepWho::Agent {
            agent,
            starts,
            access,
            asks_for,
        } => {
            let wire_access = |value| match value {
                StepAccess::Read => "read_only",
                StepAccess::Check => "run_checks",
                StepAccess::Edit => "edit_files",
            };
            let mut value = serde_json::json!({
                "agent": agent, "starts": starts, "access": wire_access(*access),
            });
            if let Some(asks_for) = asks_for {
                value["asks_for"] = serde_json::json!(wire_access(*asks_for));
            }
            value
        }
    };
    Ok(serde_json::to_string(&value)?)
}

pub(crate) fn owner_from_wire(value: &str) -> Result<StepWho, Error> {
    let mut value: serde_json::Value = serde_json::from_str(value)?;
    if let Some(kind) = value.as_str() {
        return Ok(serde_json::from_value(serde_json::json!({ "kind": kind }))?);
    }
    if let Some(fields) = value.as_object_mut() {
        fields.insert("kind".into(), serde_json::json!("agent"));
        for key in ["access", "asks_for"] {
            if let Some(original) = fields.get_mut(key)
                && let Some(access) = match original.as_str() {
                    Some("read_only") => Some("read"),
                    Some("run_checks") => Some("check"),
                    Some("edit_files") => Some("edit"),
                    _ => None,
                }
            {
                *original = serde_json::json!(access);
            }
        }
    }
    Ok(serde_json::from_value(value)?)
}
