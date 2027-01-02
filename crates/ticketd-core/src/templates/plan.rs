use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    EffectiveGuideSource, Error, ProjectTypeChoice, SetupChange, SetupRequest, StepEntries,
    StepWho, TagCollection, TypeEntries, WorkflowOutcome, WorkflowOutcomeTarget, WorkflowSetup,
    Workspace, tags, ticket_tag_groups,
    workflows::{self, MappingGroup, name_key},
};

use super::{
    TAG_SYNC_NOTICE, Template, TemplateChoice, TemplateEntry, TemplatePart, TemplatePreview,
    agents,
    file::{
        TemplateExample, TemplateField, TemplateInstruction, TemplatePerson, TemplateTag,
        TemplateWho,
    },
    refusal, topics,
};

pub(super) struct Plan {
    pub preview: TemplatePreview,
    pub setup: Option<workflows::SetupPlan>,
    pub moves: BTreeMap<String, String>,
    pub fields: Vec<Field>,
    pub placements: Vec<Placement>,
    pub tags: Vec<Tag>,
    pub instructions: Vec<Instruction>,
    pub topics: Vec<topics::Fill>,
    pub new_types: Vec<String>,
    pub new_workflows: Vec<String>,
    pub new_agents: Vec<agents::NewAgent>,
}

#[derive(Clone, Serialize)]
pub(super) struct Field {
    pub named: TemplateField,
    pub name: String,
    pub types: Vec<String>,
}

/// A field already here, now asked for by types that take a template's setup.
pub(super) struct Placement {
    pub field: String,
    pub types: Vec<String>,
}

#[derive(Clone, Serialize)]
pub(super) struct Tag {
    pub named: TemplateTag,
    pub name: String,
    pub group: Option<Group>,
}

#[derive(Clone, Serialize)]
pub(super) enum Group {
    Existing(String),
    New(String),
}

#[derive(Clone, Serialize)]
pub(super) struct Instruction {
    pub named: TemplateInstruction,
    pub use_guide: bool,
}

struct Planner<'a> {
    template: &'a Template,
    choice: &'a TemplateChoice,
    workspace: &'a Workspace,
    scope: Option<&'a str>,
    seed: Uuid,
    changes: Vec<SetupChange>,
    added: Vec<TemplateEntry>,
    existing: Vec<TemplateEntry>,
    unavailable: Vec<TemplateEntry>,
    conflicts: Vec<TemplateEntry>,
    new_types: Vec<String>,
    new_workflows: Vec<String>,
    placements: Vec<Placement>,
    topics: Vec<topics::Fill>,
    /// The Agents of yours and of the template, by name.
    agents: BTreeMap<String, String>,
    new_agents: Vec<agents::NewAgent>,
}

fn note(list: &mut Vec<TemplateEntry>, part: TemplatePart, name: &str, detail: impl Into<Value>) {
    list.push(TemplateEntry {
        part,
        name: name.into(),
        detail: detail.into(),
    });
}

fn example_view(examples: &[TemplateExample]) -> Result<Vec<Value>, Error> {
    examples
        .iter()
        .map(|example| Ok(serde_json::to_value(example)?))
        .collect()
}

fn item_id(seed: Uuid, kind: &str, name: &str) -> String {
    Uuid::new_v5(&seed, format!("{kind}:{}", name_key(name)).as_bytes()).to_string()
}

fn exact<'a, T>(
    entries: impl Iterator<Item = &'a T>,
    name: &str,
    get_name: impl Fn(&T) -> &str,
) -> Result<Option<&'a T>, Error> {
    let key = name_key(name);
    let mut found = entries.filter(|entry| name_key(get_name(entry)) == key);
    let first = found.next();
    if found.next().is_some() {
        return Err(refusal(format!(
            "More than one part is named {name:?}. Rename one in Settings first."
        )));
    }
    Ok(first)
}

impl Planner<'_> {
    fn has(&self, part: TemplatePart) -> bool {
        !self.choice.without.contains(&part)
    }

    /// An Agent of yours with the name is the one the template means, and stays as it is.
    fn agents(&mut self) -> Result<(), Error> {
        if !self.has(TemplatePart::Agents) {
            return Ok(());
        }
        let yours = self.workspace.agents()?;
        let names = self
            .template
            .agents
            .iter()
            .map(|agent| agent.name.as_str())
            .chain(
                self.template
                    .types
                    .iter()
                    .filter_map(|kind| kind.agent.as_deref()),
            )
            .chain(
                self.template
                    .workflows
                    .iter()
                    .flat_map(|workflow| &workflow.steps)
                    .filter_map(|step| match &step.who {
                        Some(TemplateWho::Agent(who)) => Some(who.agent.as_str()),
                        _ => None,
                    }),
            );
        for name in names {
            let key = name_key(name);
            if self.agents.contains_key(&key) {
                continue;
            }
            if let Some(existing) = exact(yours.iter(), name, |agent| &agent.name)? {
                note(
                    &mut self.existing,
                    TemplatePart::Agents,
                    &existing.name,
                    serde_json::to_value(existing)?,
                );
                self.agents.insert(key, existing.id.clone());
                continue;
            }
            let Some(named) = self
                .template
                .agents
                .iter()
                .find(|agent| name_key(&agent.name) == key)
            else {
                note(
                    &mut self.unavailable,
                    TemplatePart::Agents,
                    name,
                    "The template names this Agent but does not hold it",
                );
                continue;
            };
            let id = item_id(self.seed, "agent", &named.name);
            note(
                &mut self.added,
                TemplatePart::Agents,
                &named.name,
                serde_json::to_value(named)?,
            );
            self.agents.insert(key, id.clone());
            self.new_agents.push(agents::NewAgent {
                id,
                named: named.clone(),
            });
        }
        Ok(())
    }

    fn workflows(&mut self, setup: &WorkflowSetup) -> Result<BTreeMap<String, String>, Error> {
        let mut ids = BTreeMap::new();
        if !self.has(TemplatePart::Workflows) {
            return Ok(ids);
        }
        for workflow in &self.template.workflows {
            let existing = exact(
                setup
                    .workflows
                    .iter()
                    .filter(|existing| existing.project_id.as_deref() == self.scope),
                &workflow.name,
                |existing| &existing.name,
            )?;
            let key = name_key(&workflow.name);
            if let Some(existing) = existing {
                ids.insert(key, existing.id.clone());
                note(
                    &mut self.existing,
                    TemplatePart::Workflows,
                    &workflow.name,
                    serde_json::to_value(existing)?,
                );
                continue;
            }
            let id = item_id(self.seed, "workflow", &workflow.name);
            ids.insert(key, id.clone());
            self.new_workflows.push(id.clone());
            self.changes.push(SetupChange::SaveWorkflow {
                id: Some(id.clone()),
                from: None,
                name: Some(workflow.name.clone()),
                about: workflow.about.clone(),
            });
            let step_ids: BTreeMap<_, _> = workflow
                .steps
                .iter()
                .map(|step| (name_key(&step.name), item_id(self.seed, &id, &step.name)))
                .collect();
            for step in &workflow.steps {
                let step_id = &step_ids[&name_key(&step.name)];
                let mut outcomes = Vec::new();
                for (_, group) in step.outcome_groups() {
                    for (name, target) in group {
                        let to = match name_key(target).as_str() {
                            "needs info" => WorkflowOutcomeTarget::NeedsInfo,
                            "duplicate" => WorkflowOutcomeTarget::Duplicate,
                            key => WorkflowOutcomeTarget::Step {
                                id: step_ids
                                    .get(key)
                                    .ok_or_else(|| refusal(format!("No step named {target:?}")))?
                                    .clone(),
                            },
                        };
                        outcomes.push(WorkflowOutcome {
                            id: item_id(self.seed, step_id, name),
                            name: name.clone(),
                            to,
                        });
                    }
                }
                let who = match &step.who {
                    Some(TemplateWho::Person(person)) => Some(match person {
                        TemplatePerson::You => StepWho::You,
                        TemplatePerson::Holder => StepWho::Holder,
                        TemplatePerson::Nobody => StepWho::Nobody,
                    }),
                    Some(TemplateWho::Agent(who)) => {
                        self.agents.get(&name_key(&who.agent)).map(|agent| {
                            let by_itself = self.has(TemplatePart::Automations);
                            agents::arriving(agent, who, by_itself)
                        })
                    }
                    None => None,
                };
                self.changes.push(SetupChange::SaveStep {
                    workflow: id.clone(),
                    id: Some(step_id.clone()),
                    entries: StepEntries {
                        name: Some(step.name.clone()),
                        kind: Some(step.kind),
                        color: step.color,
                        default: Some(step.default),
                        start: Some(step.start),
                        about: step.about.clone(),
                        outcomes: Some(outcomes),
                        only_outcomes: Some(step.only_outcomes),
                        always_asks: step.always_asks,
                        who,
                        says: match &step.who {
                            Some(TemplateWho::Agent(who)) => who.says.clone(),
                            _ => None,
                        },
                    },
                });
            }
            note(
                &mut self.added,
                TemplatePart::Workflows,
                &workflow.name,
                serde_json::to_value(workflow)?,
            );
        }
        Ok(ids)
    }

    fn types(
        &mut self,
        setup: &WorkflowSetup,
        workflow_ids: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, bool>, Error> {
        let mut active = BTreeMap::new();
        if !self.has(TemplatePart::Types) {
            return Ok(active);
        }
        let mut unhandled: BTreeSet<_> =
            self.choice.take.iter().map(|name| name_key(name)).collect();
        for kind in &self.template.types {
            let key = name_key(&kind.name);
            let existing = exact(setup.ticket_types.iter(), &kind.name, |existing| {
                &existing.name
            })?;
            let taking = unhandled.remove(&key);
            let target = kind
                .workflow
                .as_deref()
                .and_then(|name| workflow_ids.get(&name_key(name)));
            if taking && (existing.is_none() || target.is_none()) {
                note(
                    &mut self.conflicts,
                    TemplatePart::Types,
                    &kind.name,
                    "Choose an existing type and include its Workflow to take it",
                );
            }
            if let Some(existing) = existing {
                note(
                    &mut self.existing,
                    TemplatePart::Types,
                    &kind.name,
                    serde_json::to_value(existing)?,
                );
                if !taking {
                    active.insert(key, false);
                    continue;
                }
            } else {
                let instructions = self
                    .has(TemplatePart::Instructions)
                    .then(|| {
                        let own = self.template.instructions.iter().filter(|item| {
                            item.read_for
                                .as_deref()
                                .is_some_and(|name| name_key(name) == key)
                        });
                        Ok::<_, Error>(
                            own.chain(self.for_new_types()?)
                                .map(|item| item.body.as_str())
                                .collect::<Vec<_>>()
                                .join("\n\n"),
                        )
                    })
                    .transpose()?
                    .filter(|value| !value.is_empty());
                self.changes.push(SetupChange::SaveType {
                    id: None,
                    entries: TypeEntries {
                        name: Some(kind.name.clone()),
                        icon: kind.icon.clone(),
                        color: kind.color,
                        about: kind.about.clone(),
                        description: kind.starting_description.clone(),
                        instructions,
                        instructions_in: self.scope.map(str::to_owned),
                        agent_id: kind
                            .agent
                            .as_deref()
                            .and_then(|name| self.agents.get(&name_key(name)))
                            .map(|id| Some(id.clone())),
                    },
                });
                self.new_types.push(kind.name.trim().to_owned());
                note(
                    &mut self.added,
                    TemplatePart::Types,
                    &kind.name,
                    serde_json::to_value(kind)?,
                );
            }
            if let Some(workflow) = target {
                let already_follows = existing.is_some_and(|existing| {
                    if let Some(project) = self.scope {
                        setup.follows.iter().any(|follow| {
                            follow.project_id.as_deref() == Some(project)
                                && follow.ticket_type_id.as_deref() == Some(existing.id.as_str())
                                && matches!(&follow.choice, Some(ProjectTypeChoice::Workflow { id }) if id == workflow)
                        })
                    } else {
                        existing.workflow_id.as_deref().unwrap_or(workflows::EVERYDAY_ID) == workflow
                    }
                });
                if !already_follows {
                    self.changes.push(match self.scope {
                        Some(project) => SetupChange::FollowInProject {
                            project: project.into(),
                            ticket_type: kind.name.clone(),
                            choice: Some(ProjectTypeChoice::Workflow {
                                id: workflow.clone(),
                            }),
                        },
                        None => SetupChange::Follow {
                            ticket_type: kind.name.clone(),
                            workflow: Some(workflow.clone()),
                        },
                    });
                    if existing.is_some() {
                        note(
                            &mut self.added,
                            TemplatePart::Types,
                            &kind.name,
                            json!({"follows": kind.workflow}),
                        );
                    }
                }
            } else if let Some(name) = &kind.workflow {
                if let Some(project) = self.scope.filter(|_| existing.is_none()) {
                    self.changes.push(SetupChange::FollowInProject {
                        project: project.into(),
                        ticket_type: kind.name.clone(),
                        choice: Some(ProjectTypeChoice::Workflow {
                            id: workflows::EVERYDAY_ID.into(),
                        }),
                    });
                }
                note(
                    &mut self.unavailable,
                    TemplatePart::Types,
                    &kind.name,
                    format!("Workflow {name:?} is unavailable. The new type follows Everyday."),
                );
            }
            active.insert(key, true);
        }
        for missing in unhandled {
            note(
                &mut self.conflicts,
                TemplatePart::Types,
                &missing,
                "No type with this name is in the template",
            );
        }
        Ok(active)
    }

    fn fields(
        &mut self,
        active: &BTreeMap<String, bool>,
        setup: &WorkflowSetup,
    ) -> Result<Vec<Field>, Error> {
        if !self.has(TemplatePart::Fields) {
            return Ok(Vec::new());
        }
        let all_fields = match self.scope {
            Some(project) => self.workspace.project_fields(project)?,
            None => self.workspace.workspace_fields()?,
        };
        let mut names = BTreeSet::new();
        let mut renames: BTreeMap<_, _> = self
            .choice
            .rename_fields
            .iter()
            .map(|(from, to)| (name_key(from), to))
            .collect();
        let mut fields = Vec::new();
        for named in &self.template.fields {
            let key = name_key(&named.name);
            let rename = renames.remove(&key);
            let name = rename.map_or(named.name.as_str(), |name| name.trim());
            let requesting = self
                .template
                .types
                .iter()
                .filter(|kind| kind.fields.iter().any(|name| name_key(name) == key));
            let has_type = requesting.clone().next().is_some();
            let types = requesting
                .filter(|kind| active.get(&name_key(&kind.name)) == Some(&true))
                .map(|kind| kind.name.clone())
                .collect::<Vec<_>>();
            let kept_setup = has_type && types.is_empty() && self.has(TemplatePart::Types);
            let existing = exact(all_fields.iter(), name, |field| &field.name)?;
            if kept_setup && existing.is_none_or(|field| field.kind != named.kind) {
                note(
                    &mut self.unavailable,
                    TemplatePart::Fields,
                    name,
                    "The existing type kept its setup",
                );
                continue;
            }
            if !names.insert(name_key(name)) {
                note(
                    &mut self.conflicts,
                    TemplatePart::Fields,
                    name,
                    "Two included fields would have this name",
                );
                continue;
            }
            if let Some(field) = existing {
                if field.kind != named.kind {
                    note(
                        &mut self.conflicts,
                        TemplatePart::Fields,
                        name,
                        format!(
                            "The field already here is {}. Choose another name for the {} field.",
                            field.kind.as_str(),
                            named.kind.as_str(),
                        ),
                    );
                } else {
                    note(
                        &mut self.existing,
                        TemplatePart::Fields,
                        name,
                        serde_json::to_value(field)?,
                    );
                    if !field.types.is_empty() {
                        let mut placed = Vec::new();
                        for kind in &types {
                            let known = setup
                                .ticket_types
                                .iter()
                                .find(|existing| name_key(&existing.name) == name_key(kind));
                            if !known.is_some_and(|existing| {
                                field.types.contains(&existing.id)
                                    || existing
                                        .took_tags
                                        .iter()
                                        .any(|tag| field.types.contains(tag))
                            }) {
                                placed.push(kind.clone());
                            }
                        }
                        if !placed.is_empty() {
                            note(
                                &mut self.added,
                                TemplatePart::Fields,
                                name,
                                json!({ "also_asked_for": placed }),
                            );
                            self.placements.push(Placement {
                                field: field.id.clone(),
                                types: placed,
                            });
                        }
                    }
                }
                continue;
            }
            if let Err(error) =
                crate::fields::validate_template_field(&self.workspace.connection, self.scope, name)
            {
                note(
                    &mut self.conflicts,
                    TemplatePart::Fields,
                    name,
                    error.to_string(),
                );
                continue;
            }
            let field = Field {
                named: named.clone(),
                name: name.into(),
                types,
            };
            note(
                &mut self.added,
                TemplatePart::Fields,
                name,
                serde_json::to_value(&field)?,
            );
            fields.push(field);
        }
        for missing in renames.keys() {
            note(
                &mut self.conflicts,
                TemplatePart::Fields,
                missing,
                "No field with this name is in the template",
            );
        }
        Ok(fields)
    }

    fn tags(&mut self) -> Result<Vec<Tag>, Error> {
        if !self.has(TemplatePart::Tags) {
            return Ok(Vec::new());
        }
        let vocabulary = self.workspace.ticket_tag_vocabulary()?;
        let mut tags = Vec::new();
        for named in &self.template.tags {
            let name = tags::normalize_new(&named.name)?;
            if let Some(existing) = vocabulary.tags.iter().find(|tag| tag.name == name) {
                note(
                    &mut self.existing,
                    TemplatePart::Tags,
                    &name,
                    serde_json::to_value(existing)?,
                );
                continue;
            }
            let group = if let Some(name) = &named.one_of {
                let name = ticket_tag_groups::validate_group_name(name)?;
                match exact(vocabulary.groups.iter(), name, |group| &group.name)? {
                    Some(group) if !group.applies_to(TagCollection::Tickets) => {
                        note(
                            &mut self.conflicts,
                            TemplatePart::Tags,
                            &named.name,
                            format!("Group {name:?} does not apply to tickets"),
                        );
                        continue;
                    }
                    Some(group) => Some(Group::Existing(group.id.clone())),
                    None => Some(Group::New(name.into())),
                }
            } else {
                None
            };
            let tag = Tag {
                named: named.clone(),
                name,
                group,
            };
            note(
                &mut self.added,
                TemplatePart::Tags,
                &tag.name,
                serde_json::to_value(&tag)?,
            );
            tags.push(tag);
        }
        Ok(tags)
    }

    /// What is read for every ticket and is not a topic's: the template's Agent guide.
    fn for_every_ticket(&self) -> impl Iterator<Item = &TemplateInstruction> {
        self.template.instructions.iter().filter(|named| {
            named
                .read_for
                .as_deref()
                .is_none_or(|target| matches!(name_key(target).as_str(), "every ticket" | "all"))
                && topics::named(&named.name).is_none()
        })
    }

    /// Which of those becomes the guide. There is room for one, and none where a
    /// person chose a guide, or chose to have none.
    fn new_guide(&self) -> Result<Option<&TemplateInstruction>, Error> {
        let guide = self.workspace.effective_workflow_guide(self.scope)?;
        let has_trashed_guide: bool = match self.scope {
            Some(project) => self.workspace.connection.query_row(
                "SELECT trashed_workflow_guide_id IS NOT NULL FROM projects WHERE id = ?1",
                [project],
                |row| row.get(0),
            )?,
            None => self.workspace.connection.query_row(
                "SELECT trashed_guide_id IS NOT NULL FROM workspace_instructions",
                [],
                |row| row.get(0),
            )?,
        };
        if guide.guide.is_some()
            || has_trashed_guide
            || matches!(guide.source, EffectiveGuideSource::ProjectNone { .. })
        {
            return Ok(None);
        }
        let titles = instruction_titles(&self.workspace.connection)?;
        Ok(self
            .for_every_ticket()
            .find(|named| !titles.contains(&name_key(&named.name))))
    }

    /// The words for every ticket that won't be the guide, so that the template's
    /// new types carry them instead of nobody reading them.
    fn for_new_types(&self) -> Result<Vec<&TemplateInstruction>, Error> {
        if !self.has(TemplatePart::Instructions) {
            return Ok(Vec::new());
        }
        let read = self
            .workspace
            .effective_workflow_guide(self.scope)?
            .guide
            .map(|guide| guide.body.trim().to_owned());
        let new_guide = self.new_guide()?;
        Ok(self
            .for_every_ticket()
            .filter(|named| {
                !new_guide.is_some_and(|guide| std::ptr::eq(guide, *named))
                    && read.as_deref() != Some(named.body.trim())
            })
            .collect())
    }

    fn instructions(&mut self) -> Result<Vec<Instruction>, Error> {
        if !self.has(TemplatePart::Instructions) || self.template.instructions.is_empty() {
            return Ok(Vec::new());
        }
        let titles = instruction_titles(&self.workspace.connection)?;
        let new_guide = self.new_guide()?.map(|named| name_key(&named.name));
        let carried: BTreeSet<_> = if self.new_types.is_empty() {
            BTreeSet::new()
        } else {
            self.for_new_types()?
                .iter()
                .map(|named| name_key(&named.name))
                .collect()
        };
        let mut instructions = Vec::new();
        let mut of_topics = Vec::new();
        for named in &self.template.instructions {
            if let Some(target) = &named.read_for
                && !matches!(name_key(target).as_str(), "every ticket" | "all")
            {
                if self
                    .new_types
                    .iter()
                    .any(|name| name_key(name) == name_key(target))
                {
                    note(
                        &mut self.added,
                        TemplatePart::Instructions,
                        &named.name,
                        json!({"ticket_type": target, "body": named.body}),
                    );
                } else {
                    note(
                        &mut self.unavailable,
                        TemplatePart::Instructions,
                        &named.name,
                        format!("Type {target:?} is unavailable or kept its own instructions"),
                    );
                }
                continue;
            }
            if let Some(topic) = topics::named(&named.name) {
                of_topics.push((topic, named));
                continue;
            }
            if carried.contains(&name_key(&named.name)) {
                note(
                    &mut self.added,
                    TemplatePart::Instructions,
                    &named.name,
                    json!({"ticket_types": self.new_types, "body": named.body}),
                );
                // Saved as a Document too, unless one already has the name.
                if titles.contains(&name_key(&named.name)) {
                    continue;
                }
            }
            if titles.contains(&name_key(&named.name)) {
                note(
                    &mut self.existing,
                    TemplatePart::Instructions,
                    &named.name,
                    "The Document already exists",
                );
                continue;
            }
            let use_guide = new_guide.as_deref() == Some(name_key(&named.name).as_str());
            let instruction = Instruction {
                named: named.clone(),
                use_guide,
            };
            if !carried.contains(&name_key(&named.name)) {
                note(
                    &mut self.added,
                    TemplatePart::Instructions,
                    &named.name,
                    serde_json::to_value(&instruction)?,
                );
            }
            instructions.push(instruction);
        }
        let topics::Planned { fills, lines } =
            topics::plan(self.workspace, self.scope, &of_topics)?;
        self.topics = fills;
        for (name, line) in lines {
            let (list, detail) = match line {
                topics::Line::Added(detail) => (&mut self.added, detail),
                topics::Line::Existing(reason) => (&mut self.existing, reason.into()),
                topics::Line::Kept(detail) => (&mut self.unavailable, detail),
            };
            note(list, TemplatePart::Instructions, &name, detail);
        }
        Ok(instructions)
    }
}

fn instruction_titles(connection: &Connection) -> Result<BTreeSet<String>, Error> {
    let mut statement = connection
        .prepare_cached("SELECT title FROM documents WHERE trashed = 0 AND title IS NOT NULL")?;
    let titles = statement.query_map([], |row| row.get::<_, String>(0))?;
    titles.map(|title| Ok(name_key(&title?))).collect()
}

/// A new Workflow gets new IDs at each preview, so a preview names where tickets
/// can go: the key is "Workflow:status" and a choice is its Step's name. Returns
/// the chosen moves in the IDs of this plan; one it doesn't know stays as given.
fn name_mappings(
    mappings: &mut [MappingGroup],
    workflows: &BTreeMap<String, String>,
    chosen: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut moves = chosen.clone();
    for mapping in mappings {
        let Some((workflow, _)) = workflows.iter().find(|(_, id)| **id == mapping.workflow_id)
        else {
            continue;
        };
        let key = format!("{workflow}:{}", mapping.source.id);
        let real_key = std::mem::replace(&mut mapping.key, key.clone());
        let mut step = None;
        for choice in &mut mapping.choices {
            let real = std::mem::replace(&mut choice.id, choice.name.clone());
            if chosen.get(&key) == Some(&choice.id) {
                step = Some(real);
            }
        }
        mapping.suggested.id = mapping.suggested.name.clone();
        if let Some(value) = moves.remove(&key) {
            moves.insert(real_key, step.unwrap_or(value));
        }
    }
    moves
}

pub(super) fn build(
    workspace: &Workspace,
    template: &Template,
    choice: &TemplateChoice,
    seed: Option<Uuid>,
) -> Result<Plan, Error> {
    template
        .validate()
        .map_err(|error| refusal(error.to_string()))?;
    let scope = choice.project.as_deref();
    if let Some(scope) = scope {
        crate::projects::ensure_active_id(&workspace.connection, scope)?;
    }
    let seed = seed.unwrap_or_else(Uuid::new_v4);
    let mut planner = Planner {
        template,
        choice,
        workspace,
        scope,
        seed,
        changes: Vec::new(),
        added: Vec::new(),
        existing: Vec::new(),
        unavailable: Vec::new(),
        conflicts: Vec::new(),
        new_types: Vec::new(),
        new_workflows: Vec::new(),
        placements: Vec::new(),
        topics: Vec::new(),
        agents: BTreeMap::new(),
        new_agents: Vec::new(),
    };
    planner.agents()?;
    let configuration = workspace.workflow_setup()?;
    let workflow_ids = planner.workflows(&configuration)?;
    let types = planner.types(&configuration, &workflow_ids)?;
    let fields = planner.fields(&types, &configuration)?;
    let tags = planner.tags()?;
    let instructions = planner.instructions()?;
    let setup = if planner.changes.is_empty() || !planner.conflicts.is_empty() {
        None
    } else {
        let request = SetupRequest {
            changes: planner.changes,
            basis: Some(format!("{seed}.")),
            moves: BTreeMap::new(),
        };
        Some(workflows::plan_template_setup(
            &workspace.connection,
            &request,
            scope,
            &planner
                .new_agents
                .iter()
                .map(|agent| agent.id.clone())
                .collect(),
        )?)
    };
    // Only the shown copy is renamed: writing uses this plan's own IDs.
    let mut shown = setup.as_ref().map(|setup| setup.preview.clone());
    let moves = match &mut shown {
        Some(shown) => name_mappings(&mut shown.mappings, &workflow_ids, &choice.moves),
        None => choice.moves.clone(),
    };
    let notices = if tags.iter().any(|tag| {
        tag.group.is_some()
            || tag
                .named
                .color
                .is_some_and(|color| color != crate::TicketTagColor::Neutral)
    }) {
        vec![TAG_SYNC_NOTICE.into()]
    } else {
        Vec::new()
    };
    let mut preview = TemplatePreview {
        name: template.name.clone(),
        basis: String::new(),
        project: choice.project.clone(),
        added: planner.added,
        existing: planner.existing,
        unavailable: planner.unavailable,
        conflicts: planner.conflicts,
        omitted: choice.without.clone(),
        notices,
        setup: shown,
        needs: if choice.without.contains(&TemplatePart::Agents) {
            Vec::new()
        } else {
            agents::needs(template)
        },
        examples: if !choice.without.contains(&TemplatePart::Examples) {
            example_view(&template.examples)?
        } else {
            Vec::new()
        },
    };
    let workspace_id = crate::embedded_attachments::workspace_id(&workspace.connection)?;
    let reviewed = serde_json::to_vec(&(workspace_id, template, choice, &preview))?;
    preview.basis = format!("{seed}.{:x}", Sha256::digest(reviewed));
    Ok(Plan {
        preview,
        setup,
        moves,
        fields,
        placements: planner.placements,
        tags,
        instructions,
        topics: planner.topics,
        new_types: planner.new_types,
        new_workflows: planner.new_workflows,
        new_agents: planner.new_agents,
    })
}
