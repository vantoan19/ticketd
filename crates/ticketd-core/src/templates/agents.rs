//! The Agents of a template. They arrive reading only: what a step asks for stays on the
//! step until a person allows it. An Agent of yours with the same name is used as it is.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::connector_setup::{PluginConnectorId, PluginConnectorStatus};
use crate::harnesses::{HARNESS_DESCRIPTORS, HarnessKey, find_descriptor};
use crate::{
    AgentChanges, Error, RunsWith, StepAccess, StepStarts, StepWho, Workspace, workflows::name_key,
};

use super::{
    TemplatePreview,
    file::{TemplateAccess, TemplateAgent, TemplateStart, TemplateStepAgent, TemplateWho},
    refusal,
};

/// The services ticketd knows by name, and how each one signs in.
const SERVICES: [(&str, Option<PluginConnectorId>); 4] = [
    ("GitHub", None),
    ("Linear", Some(PluginConnectorId::Linear)),
    ("Notion", Some(PluginConnectorId::Notion)),
    ("Jira and Confluence", Some(PluginConnectorId::Atlassian)),
];

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateNeedKind {
    /// The app an Agent runs with.
    App,
    /// A service the Agents are told about.
    Service,
}

/// Something the template's Agents use that may not be ready on this computer.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateNeed {
    pub kind: TemplateNeedKind,
    /// The app's key, or the service's name.
    pub name: String,
    /// Who can't use it until it is ready.
    pub agents: Vec<String>,
    /// Whether anyone could tell that it isn't ready.
    pub checked: bool,
}

/// Whether `text` names the service as words, in the service's own spelling.
fn names(text: &str, service: &str) -> bool {
    service.split(" and ").any(|name| {
        text.match_indices(name).any(|(at, found)| {
            let word = |side: Option<char>| side.is_some_and(char::is_alphanumeric);
            !word(text[..at].chars().next_back()) && !word(text[at + found.len()..].chars().next())
        })
    })
}

/// The services that any of these texts name.
pub(super) fn named_services<'a>(texts: impl Iterator<Item = &'a str> + Clone) -> Vec<String> {
    SERVICES
        .iter()
        .filter(|(service, _)| texts.clone().any(|text| names(text, service)))
        .map(|(service, _)| (*service).to_owned())
        .collect()
}

/// What the Agents of the template use: their apps, and the services their instructions
/// and steps name.
pub(super) fn needs(template: &super::Template) -> Vec<TemplateNeed> {
    let mut apps = BTreeMap::<&str, Vec<String>>::new();
    for agent in &template.agents {
        apps.entry(&agent.runs_with)
            .or_default()
            .push(agent.name.clone());
    }
    let mut found: Vec<TemplateNeed> = apps
        .into_iter()
        .map(|(app, agents)| TemplateNeed {
            kind: TemplateNeedKind::App,
            name: app.to_owned(),
            agents,
            checked: true,
        })
        .collect();

    let says = |agent: &TemplateAgent| {
        let key = name_key(&agent.name);
        std::iter::once(agent.instructions.clone())
            .chain(
                template
                    .workflows
                    .iter()
                    .flat_map(|workflow| &workflow.steps)
                    .filter_map(move |step| match &step.who {
                        Some(TemplateWho::Agent(who)) if name_key(&who.agent) == key => {
                            who.says.clone()
                        }
                        _ => None,
                    }),
            )
            .collect::<Vec<_>>()
    };
    let texts: Vec<_> = template
        .agents
        .iter()
        .map(|agent| (&agent.name, says(agent)))
        .collect();
    let mut services = template.works_with.clone();
    for (service, _) in SERVICES {
        if !services
            .iter()
            .any(|other| name_key(other) == name_key(service))
        {
            services.push(service.to_owned());
        }
    }
    for service in services {
        let declared = template.works_with.contains(&service);
        let agents: Vec<String> = texts
            .iter()
            .filter(|(_, texts)| texts.iter().any(|text| names(text, &service)))
            .map(|(name, _)| (*name).clone())
            .collect();
        if declared || !agents.is_empty() {
            found.push(TemplateNeed {
                kind: TemplateNeedKind::Service,
                name: service,
                agents,
                checked: true,
            });
        }
    }
    found
}

impl TemplatePreview {
    /// Leaves what isn't ready here. `service` answers `None` where nobody can tell,
    /// which stays, marked as not checked.
    pub fn keep_missing(
        &mut self,
        app_ready: &dyn Fn(&str) -> bool,
        service: &dyn Fn(&str) -> Option<bool>,
    ) {
        self.needs.retain_mut(|need| match need.kind {
            TemplateNeedKind::App => {
                find_descriptor(HARNESS_DESCRIPTORS, &need.name).is_none() || !app_ready(&need.name)
            }
            TemplateNeedKind::Service => {
                let ready = service(&need.name);
                need.checked = ready.is_some();
                ready != Some(true)
            }
        });
    }
}

impl Workspace {
    /// Whether a service ticketd signs in to itself is connected. `None` for one whose
    /// sign-in is kept elsewhere, such as GitHub's.
    pub fn service_connected(&self, name: &str) -> Option<bool> {
        let connector = SERVICES
            .iter()
            .find(|(service, _)| name_key(service) == name_key(name))?
            .1?;
        let status = self.plugin_connector(connector).ok()?.status;
        Some(matches!(
            status,
            PluginConnectorStatus::Connected | PluginConnectorStatus::SessionOnly
        ))
    }
}

/// An Agent this template brings, and the ID it will have.
pub(super) struct NewAgent {
    pub id: String,
    pub named: TemplateAgent,
}

fn access(access: &TemplateAccess) -> StepAccess {
    match access {
        TemplateAccess::Read => StepAccess::Read,
        TemplateAccess::Check => StepAccess::Check,
        TemplateAccess::Edit => StepAccess::Edit,
    }
}

/// A step's Agent as it arrives: reading only, with what the template asks kept on it.
pub(super) fn arriving(agent: &str, who: &TemplateStepAgent) -> StepWho {
    let asks = who.access.as_ref().map_or(StepAccess::Read, access);
    StepWho::Agent {
        agent: agent.to_owned(),
        starts: match who.starts {
            Some(TemplateStart::Automatic) => StepStarts::ByItself,
            Some(TemplateStart::Manual) | None => StepStarts::ByHand,
        },
        access: StepAccess::Read,
        asks_for: (asks != StepAccess::Read).then_some(asks),
    }
}

pub(super) fn create(workspace: &mut Workspace, agent: NewAgent) -> Result<(), Error> {
    let NewAgent { id, named } = agent;
    let harness: HarnessKey = named
        .runs_with
        .parse()
        .map_err(|_| refusal(format!("{:?} names no app an Agent runs with", named.name)))?;
    let known = find_descriptor(HARNESS_DESCRIPTORS, harness.as_str()).is_some();
    workspace.create_agent_as(
        &id,
        AgentChanges {
            name: Some(named.name),
            avatar: named.picture,
            description: Some(named.role),
            instructions: Some(named.instructions),
            runs_with: known.then_some(RunsWith {
                harness: harness.clone(),
                model: None,
            }),
            ..AgentChanges::default()
        },
    )?;
    // An app ticketd doesn't know stays named, so the Agent never runs with another one.
    if !known {
        workspace.connection.execute(
            "UPDATE automation_agents SET chat_harness = ?2 WHERE id = ?1",
            [&id, harness.as_str()],
        )?;
    }
    Ok(())
}

/// An Agent as adding the template left it.
#[derive(Serialize, Deserialize)]
pub(super) struct Brought {
    pub id: String,
    pub name: String,
    record: Value,
}

fn record(workspace: &Workspace, id: &str) -> Result<Value, Error> {
    let agent = workspace.agent(id)?;
    let mut profile = serde_json::to_value(agent)?;
    // Another Agent's handle says nothing about this one.
    if let Some(profile) = profile.as_object_mut() {
        profile.remove("handle_ambiguous");
    }
    Ok(json!([profile, workspace.automation_agent(id)?]))
}

pub(super) fn brought(workspace: &Workspace, id: &str) -> Result<Brought, Error> {
    Ok(Brought {
        id: id.to_owned(),
        name: workspace.agent(id)?.name,
        record: record(workspace, id)?,
    })
}

/// Whether the Agent has done anything, or is named by something that stays.
fn worked(connection: &Connection, id: &str, own_types: &BTreeSet<&str>) -> Result<bool, Error> {
    let used: bool = connection
        .prepare_cached(
            "SELECT EXISTS(
               SELECT 1 FROM agent_home_chats WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM chat_session_participants
                 WHERE participant = ?1 OR participant LIKE ?1 || '/%'
               UNION ALL SELECT 1 FROM chat_participants
                 WHERE participant = ?1 OR participant LIKE ?1 || '/%'
               UNION ALL SELECT 1 FROM agent_requests WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM chat_agent_requests WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM workflow_chat_work WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM workflow_step_chats WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM workflow_step_runs WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM agent_memories WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM agent_memory_suggestions WHERE agent_id = ?1
               UNION ALL SELECT 1 FROM tickets WHERE assigned_agent_id = ?1
             )",
        )?
        .query_row([id], |row| row.get(0))?;
    let typed = connection
        .prepare_cached("SELECT id FROM ticket_types WHERE agent_id = ?1 AND trashed = 0")?
        .query_map([id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(used
        || typed.iter().any(|kind| !own_types.contains(kind.as_str()))
        || !crate::automations::using_agent(connection, id)?.is_empty())
}

/// An Agent may go only as it arrived, never used, and named by nothing that stays:
/// no type or step that isn't the template's own, no Automation.
pub(super) fn verify_undo(
    workspace: &Workspace,
    agents: &[Brought],
    own_types: &BTreeSet<&str>,
    own_workflows: &BTreeSet<&str>,
) -> Result<(), Error> {
    if agents.is_empty() {
        return Ok(());
    }
    let setup = workspace.workflow_setup()?;
    for agent in agents {
        let stepped = setup
            .workflows
            .iter()
            .filter(|workflow| !own_workflows.contains(workflow.id.as_str()))
            .flat_map(|workflow| &workflow.steps)
            .any(|step| matches!(&step.who, Some(StepWho::Agent { agent: id, .. }) if id == &agent.id));
        let changed = match record(workspace, &agent.id) {
            Ok(now) => now != agent.record,
            Err(Error::AutomationAgentNotFound(_)) => false,
            Err(error) => return Err(error),
        };
        if changed || stepped || worked(&workspace.connection, &agent.id, own_types)? {
            return Err(super::apply::in_use(&agent.name));
        }
    }
    Ok(())
}

pub(super) fn remove(workspace: &mut Workspace, agents: &[Brought]) -> Result<(), Error> {
    for agent in agents {
        crate::dispatch::before_authority_change(&workspace.connection)?;
        workspace.connection.execute(
            "UPDATE automation_agents SET trashed = 1 WHERE id = ?1",
            [&agent.id],
        )?;
    }
    if !agents.is_empty() {
        crate::agent_memory::forget_deleted_agents(&workspace.connection)?;
    }
    Ok(())
}
