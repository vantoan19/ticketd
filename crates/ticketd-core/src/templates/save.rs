//! Makes a template from what a person has. It reads names, never IDs, and nothing that
//! the specification lists as never inside.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::LazyLock,
};

use regex::Regex;

use crate::{
    Agent, Error, FieldType, InstructionTopic, ProjectField, StepAccess, StepStarts, StepWho,
    TagCollection, TicketType, Workflow, WorkflowOutcomeTarget, WorkflowStep, Workspace,
    workflows::{self, name_key},
};

use super::{
    Template, agents,
    file::{
        NamedValues, TemplateAccess, TemplateAgent, TemplateField, TemplateInstruction,
        TemplatePerson, TemplateStart, TemplateStep, TemplateStepAgent, TemplateTag, TemplateType,
        TemplateWho, TemplateWorkflow,
    },
    refusal,
};

#[derive(Debug, Clone, Default)]
pub enum TemplateSource {
    /// Every ticket type and Workflow of the Workspace.
    #[default]
    Everything,
    /// One ticket type, by name.
    Type(String),
    /// What one Project's tickets go through, by Project ID.
    Project(String),
    /// A draft of the builder, by its ID: what it holds, under the given name.
    Draft(String),
}

#[derive(Debug, Clone)]
pub struct TemplateFrom {
    pub source: TemplateSource,
    pub name: String,
    pub audience: Option<String>,
    pub author: String,
}

/// A link to a record of this Workspace means nothing anywhere else. Its words stay.
fn portable_text(text: &str) -> String {
    static LINK: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"(?i)!?\[(?P<words>[^\]]*)\]\(\s*<?ticketd:[^)]*\)").ok());
    static ADDRESS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"(?i)<?ticketd:(?://)?[^\s<>()\[\]"'`]*>?"#).ok());
    let mut text = text.to_owned();
    if let Some(link) = LINK.as_ref() {
        text = link.replace_all(&text, "$words").into_owned();
    }
    if let Some(address) = ADDRESS.as_ref() {
        text = address.replace_all(&text, "").into_owned();
    }
    text
}

fn some(text: &str) -> Option<String> {
    let text = portable_text(text);
    (!text.trim().is_empty()).then_some(text)
}

/// Gives a name that no earlier one of `taken` has.
fn unused_name(taken: &mut HashSet<String>, name: &str) -> String {
    let mut candidate = name.to_owned();
    let mut number = 2;
    while !taken.insert(name_key(&candidate)) {
        candidate = format!("{name} {number}");
        number += 1;
    }
    candidate
}

fn access(access: StepAccess) -> TemplateAccess {
    match access {
        StepAccess::Read => TemplateAccess::Read,
        StepAccess::Check => TemplateAccess::Check,
        StepAccess::Edit => TemplateAccess::Edit,
    }
}

fn workflow(
    source: &Workflow,
    name: String,
    agents: &BTreeMap<&str, &Agent>,
    used_agents: &mut BTreeSet<String>,
) -> TemplateWorkflow {
    let steps: Vec<&WorkflowStep> = source
        .steps
        .iter()
        .filter(|step| step.kind != crate::Status::Duplicate)
        .filter(|step| !matches!(name_key(&step.name).as_str(), "needs info" | "duplicate"))
        .collect();
    // Statuses nobody set up have no marked start: new tickets begin at the first step.
    let start = steps
        .iter()
        .position(|step| step.start)
        .or_else(|| steps.iter().position(|step| step.kind.is_local_progress()));
    let steps = steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let who = match &step.who {
                Some(StepWho::You) => Some(TemplateWho::Person(TemplatePerson::You)),
                Some(StepWho::Holder) => Some(TemplateWho::Person(TemplatePerson::Holder)),
                Some(StepWho::Nobody) => Some(TemplateWho::Person(TemplatePerson::Nobody)),
                Some(StepWho::Agent {
                    agent,
                    starts,
                    access: granted,
                    asks_for,
                }) => agents.get(agent.as_str()).map(|agent| {
                    used_agents.insert(agent.id.clone());
                    TemplateWho::Agent(TemplateStepAgent {
                        agent: agent.name.clone(),
                        starts: Some(match starts {
                            StepStarts::ByHand => TemplateStart::Manual,
                            StepStarts::ByItself => TemplateStart::Automatic,
                        }),
                        // What the step asks for, also while a person allows less.
                        access: Some(access(asks_for.unwrap_or(*granted))),
                        says: some(&step.says),
                    })
                }),
                None => None,
            };
            let [mut on, mut back, mut pause, mut end] = <[Vec<(String, String)>; 4]>::default();
            for outcome in &step.outcomes {
                let (group, target) = match &outcome.to {
                    WorkflowOutcomeTarget::NeedsInfo => (&mut pause, "Needs info".to_owned()),
                    WorkflowOutcomeTarget::Duplicate => (&mut end, "Duplicate".to_owned()),
                    WorkflowOutcomeTarget::Step { id } => {
                        let Some(to) = steps.iter().position(|step| &step.id == id) else {
                            continue;
                        };
                        let group = if to < index { &mut back } else { &mut on };
                        (group, steps[to].name.clone())
                    }
                };
                group.push((outcome.name.clone(), target));
            }
            TemplateStep {
                name: step.name.clone(),
                kind: step.kind,
                start: start == Some(index),
                default: step.default,
                color: Some(step.color),
                about: some(&step.about),
                who,
                always_asks: step.always_asks.then_some(true),
                only_outcomes: step.only_outcomes,
                on: NamedValues(on),
                back: NamedValues(back),
                pause: NamedValues(pause),
                end: NamedValues(end),
            }
        })
        .collect();
    TemplateWorkflow {
        name,
        about: some(&source.about),
        steps,
    }
}

impl Workspace {
    /// A template from parts of this Workspace. Never holds tickets, Plans, Projects,
    /// files, Chats, memories, history, sign-ins or IDs. Its texts can still hold private
    /// links and keys: see [`Template::private_texts`].
    pub fn template_from(&self, from: &TemplateFrom) -> Result<Template, Error> {
        self.read(|workspace| workspace.build_template(from))
    }

    /// The draft as a finished template. It is refused while something is missing.
    fn template_of_draft(&self, id: &str, from: &TemplateFrom) -> Result<Template, Error> {
        let saved = self.saved_template(id)?;
        if !saved.draft {
            return Err(refusal("That template is not a draft."));
        }
        let mut template = saved.template;
        template.name = from.name.clone();
        template.audience = from.audience.clone();
        template.author = from.author.clone();
        template
            .validate()
            .map_err(|error| refusal(error.to_string()))?;
        Ok(template)
    }

    fn build_template(&self, from: &TemplateFrom) -> Result<Template, Error> {
        if let TemplateSource::Draft(id) = &from.source {
            return self.template_of_draft(id, from);
        }
        let setup = self.workflow_setup()?;
        let project = match &from.source {
            TemplateSource::Project(project) => {
                crate::projects::ensure_active_id(&self.connection, project)?;
                Some(project.as_str())
            }
            TemplateSource::Everything | TemplateSource::Type(_) | TemplateSource::Draft(_) => None,
        };
        let one_type = match &from.source {
            TemplateSource::Type(name) => Some(self.ticket_type(name)?),
            TemplateSource::Everything | TemplateSource::Project(_) | TemplateSource::Draft(_) => {
                None
            }
        };
        let types: Vec<&TicketType> = setup
            .ticket_types
            .iter()
            .filter(|kind| one_type.as_ref().is_none_or(|one| one.id == kind.id))
            .collect();

        // Which Workflow each type follows, and which ones go into the file.
        let available = match project {
            Some(_) => self.workflows(project)?,
            None => setup
                .workflows
                .iter()
                .filter(|workflow| workflow.project_id.is_none())
                .cloned()
                .collect(),
        };
        let followed = |kind: Option<&TicketType>| -> Result<String, Error> {
            Ok(match project {
                Some(project) => crate::statuses::owner_for_type(
                    &self.connection,
                    Some(project),
                    kind.map(|kind| kind.id.as_str()),
                )?,
                None => kind.and_then(|kind| kind.workflow_id.clone()),
            }
            .unwrap_or_else(|| workflows::EVERYDAY_ID.into()))
        };
        let mut wanted = BTreeSet::new();
        for kind in &types {
            wanted.insert(followed(Some(kind))?);
        }
        if project.is_some() {
            wanted.insert(followed(None)?);
        }
        let agents = self.agents()?;
        let agents: BTreeMap<&str, &Agent> = agents
            .iter()
            .map(|agent| (agent.id.as_str(), agent))
            .collect();
        let mut used_agents = BTreeSet::new();
        let mut names = HashSet::new();
        let mut workflow_names = BTreeMap::new();
        let mut workflows = Vec::new();
        for source in &available {
            let everything = matches!(from.source, TemplateSource::Everything);
            if !(everything || wanted.contains(&source.id)) {
                continue;
            }
            // A Project's kept statuses carry its ID and a name about Projects.
            let name =
                if source.copy_of.is_none() && source.project_id.as_deref() == Some(&source.id) {
                    "Statuses"
                } else {
                    &source.name
                };
            let name = unused_name(&mut names, name);
            workflow_names.insert(source.id.clone(), name.clone());
            workflows.push(workflow(source, name, &agents, &mut used_agents));
        }

        // Fields a type asks for; for everything and a Project, those of every ticket too.
        let all_fields: Vec<ProjectField> = match project {
            Some(project) => self.project_fields(project)?,
            None => self.workspace_fields()?,
        };
        let asked_by = |field: &ProjectField, kind: &TicketType| {
            field.types.contains(&kind.id)
                || kind.took_tags.iter().any(|tag| field.types.contains(tag))
        };
        let fields: Vec<&ProjectField> = all_fields
            .iter()
            .filter(|field| field.kind != FieldType::Agent)
            .filter(|field| match from.source {
                TemplateSource::Type(_) => types.iter().any(|kind| asked_by(field, kind)),
                TemplateSource::Everything
                | TemplateSource::Project(_)
                | TemplateSource::Draft(_) => true,
            })
            .collect();

        let mut template_types = Vec::new();
        for kind in &types {
            let agent = kind
                .agent_id
                .as_deref()
                .and_then(|id| agents.get(id))
                .map(|agent| {
                    used_agents.insert(agent.id.clone());
                    agent.name.clone()
                });
            template_types.push(TemplateType {
                name: kind.name.clone(),
                about: some(&kind.about),
                icon: some(&kind.icon),
                color: Some(kind.color),
                workflow: workflow_names.get(&followed(Some(kind))?).cloned(),
                agent,
                fields: fields
                    .iter()
                    .filter(|field| asked_by(field, kind))
                    .map(|field| field.name.clone())
                    .collect(),
                starting_description: some(&kind.description),
            });
        }

        let tags = if one_type.is_some() {
            Vec::new()
        } else {
            let vocabulary = self.ticket_tag_vocabulary()?;
            let became_types: HashSet<&String> = setup
                .ticket_types
                .iter()
                .flat_map(|kind| &kind.took_tags)
                .collect();
            vocabulary
                .tags
                .iter()
                .filter(|tag| !became_types.contains(&tag.id))
                .map(|tag| TemplateTag {
                    name: tag.name.clone(),
                    color: Some(tag.color),
                    one_of: vocabulary
                        .groups
                        .iter()
                        .find(|group| {
                            Some(&group.id) == tag.group_id.as_ref()
                                && group.applies_to(TagCollection::Tickets)
                        })
                        .map(|group| group.name.clone()),
                })
                .collect()
        };

        let mut instruction_names = HashSet::new();
        let mut instructions = Vec::new();
        let mut instruct = |name: &str, read_for: &str, body: &str| {
            if let Some(body) = some(body) {
                instructions.push(TemplateInstruction {
                    name: unused_name(&mut instruction_names, name),
                    read_for: Some(read_for.to_owned()),
                    body,
                });
            }
        };
        if one_type.is_none() {
            if let Some(guide) = self.effective_workflow_guide(project)?.guide {
                // A topic's name would be read back as that topic.
                let name = guide
                    .title
                    .as_deref()
                    .filter(|title| super::topics::named(title).is_none())
                    .unwrap_or("Agent guide");
                instruct(name, "every ticket", &guide.body);
            }
            for topic in InstructionTopic::ALL {
                let found = self.effective_topic_instructions(project, topic)?;
                let body = [found.workspace, found.project]
                    .into_iter()
                    .flatten()
                    .map(|document| document.body)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                instruct(topic.title(), "every ticket", &body);
            }
        }
        for kind in &types {
            // A Project can have its own words for a type.
            let own: Option<String> = match project {
                Some(project) => self
                    .connection
                    .prepare_cached(
                        "SELECT json_extract(project_instructions, '$.\"' || ?2 || '\"')
                         FROM ticket_types WHERE id = ?1",
                    )?
                    .query_row([&kind.id, project], |row| row.get(0))?,
                None => None,
            };
            instruct(
                &kind.name,
                &kind.name,
                own.as_deref().unwrap_or(&kind.instructions),
            );
        }

        let mut agent_names = HashSet::new();
        let template_agents = agents
            .values()
            .filter(|agent| {
                matches!(from.source, TemplateSource::Everything) || used_agents.contains(&agent.id)
            })
            // Steps point at an Agent by name, so two of one name can't both be told apart.
            .filter(|agent| agent_names.insert(name_key(&agent.name)))
            .map(|agent| TemplateAgent {
                name: agent.name.clone(),
                role: portable_text(&agent.description),
                picture: some(&agent.avatar),
                runs_with: agent.runs_with.harness.as_str().to_owned(),
                instructions: portable_text(&agent.instructions),
            })
            .collect();

        let template_agents: Vec<TemplateAgent> = template_agents;
        // The services the Agents and their steps are told about.
        let works_with = agents::named_services(
            template_agents
                .iter()
                .map(|agent| agent.instructions.as_str())
                .chain(
                    workflows
                        .iter()
                        .flat_map(|workflow| &workflow.steps)
                        .filter_map(|step| match &step.who {
                            Some(TemplateWho::Agent(who)) => who.says.as_deref(),
                            _ => None,
                        }),
                ),
        );
        let template = Template {
            ticketd: "template".into(),
            format: 1,
            name: from.name.trim().to_owned(),
            version: 1,
            author: from.author.trim().to_owned(),
            audience: from.audience.as_deref().and_then(some),
            category: None,
            color: None,
            search: Vec::new(),
            types: template_types,
            workflows,
            fields: fields
                .iter()
                .map(|field| TemplateField {
                    name: field.name.clone(),
                    kind: field.kind,
                    options: NamedValues(
                        field
                            .options
                            .iter()
                            .map(|option| (option.name.clone(), option.color))
                            .collect(),
                    ),
                    on_cards: field.on_cards,
                })
                .collect(),
            tags,
            works_with,
            instructions,
            agents: template_agents,
            examples: Vec::new(),
        };
        // The reader decides what a file may hold, so what is saved always opens.
        let text = template.write()?;
        Template::read(text.as_bytes()).map_err(|error| refusal(error.to_string()))
    }
}
