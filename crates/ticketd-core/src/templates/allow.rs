//! One question for each Workflow: may its Agents start here. It names who gets which
//! access, and only a person in the app answers it: an Agent reaches the command line too.

use serde::{Deserialize, Serialize};

use crate::{
    Error, SetupChange, StepAccess, StepEntries, StepStarts, StepWho, Workflow, Workspace,
    write_scope,
};

use super::refusal;

const ALLOW: &str = "let_agents_start";
const UNDO: &str = "undo_let_agents_start";
const CHANGED: &str = "This changed since you looked. Look again.";

// The most one Agent gets in a Workflow.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMayDo {
    pub agent_id: String,
    pub name: String,
    pub access: StepAccess,
    // Starts when a ticket arrives; otherwise a person starts it.
    pub by_itself: bool,
}

// A Workflow whose Agents still wait for a yes: one doesn't start here yet, or can
// only read where its step asks for more.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsQuestion {
    pub workflow_id: String,
    pub workflow: String,
    pub agents: Vec<AgentMayDo>,
    // The steps as they were read. A yes is refused once one of them differs.
    pub basis: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsAllowed {
    // Takes the answer back.
    pub id: String,
    pub workflows: Vec<AgentsQuestion>,
}

/// What an answer changed, as Undo needs it.
#[derive(Serialize, Deserialize)]
struct Receipt {
    result: AgentsAllowed,
    setup: Option<String>,
    /// The steps that were not switched on here before.
    switched: Vec<String>,
}

fn rank(access: StepAccess) -> u8 {
    match access {
        StepAccess::Read => 0,
        StepAccess::Check => 1,
        StepAccess::Edit => 2,
    }
}

/// The command line is reached by Agents, which can leave their name out.
fn only_the_app(workspace: &Workspace) -> Result<(), Error> {
    if crate::workflows::outcomes::by_the_app(&workspace.connection)? {
        return Ok(());
    }
    Err(refusal(
        "Only a person lets an Agent start or go further, in the ticketd app.",
    ))
}

/// One line for each Agent and way of starting. What it may do by itself it may do when
/// a person starts it, too.
fn who_gets_what(mut all: Vec<AgentMayDo>) -> Vec<AgentMayDo> {
    all.sort_by_key(|one| (!one.by_itself, std::cmp::Reverse(rank(one.access))));
    let mut kept: Vec<AgentMayDo> = Vec::new();
    for one in all {
        if !kept
            .iter()
            .any(|other| other.agent_id == one.agent_id && rank(other.access) >= rank(one.access))
        {
            kept.push(one);
        }
    }
    kept
}

impl Workspace {
    /// The Workflows whose Agents still wait for a person's yes on this computer.
    pub fn agents_questions(&self) -> Result<Vec<AgentsQuestion>, Error> {
        self.read(|workspace| {
            let agents = workspace.agents()?;
            let on: Vec<String> = workspace
                .step_automations()?
                .into_iter()
                .filter(|step| step.on)
                .map(|step| step.step_id)
                .collect();
            let mut questions = Vec::new();
            for workflow in workspace.workflow_setup()?.workflows {
                let mut all = Vec::new();
                let mut steps = Vec::new();
                let mut waits = false;
                for step in &workflow.steps {
                    let Some(StepWho::Agent {
                        agent,
                        starts,
                        access,
                        asks_for,
                    }) = &step.who
                    else {
                        continue;
                    };
                    let Some(agent) = agents.iter().find(|one| &one.id == agent) else {
                        continue;
                    };
                    let by_itself = *starts == StepStarts::ByItself;
                    waits |= asks_for.is_some_and(|asked| rank(asked) > rank(*access))
                        || (by_itself && !on.contains(&step.id));
                    steps.push((
                        step.id.clone(),
                        agent.id.clone(),
                        *starts,
                        *access,
                        *asks_for,
                    ));
                    all.push(AgentMayDo {
                        agent_id: agent.id.clone(),
                        name: agent.name.clone(),
                        access: asks_for.unwrap_or(*access),
                        by_itself,
                    });
                }
                if waits {
                    questions.push(AgentsQuestion {
                        workflow_id: workflow.id,
                        workflow: workflow.name,
                        agents: who_gets_what(all),
                        basis: serde_json::to_string(&steps)?,
                    });
                }
            }
            Ok(questions)
        })
    }

    /// A person's yes to these questions, as they were shown: each step gets the access
    /// it asks for, and one that starts by itself is switched on for this computer.
    /// Tickets already there stay as they are. Refused when a question differs by now.
    pub fn let_agents_start(
        &mut self,
        request_id: &str,
        seen: &[AgentsQuestion],
    ) -> Result<AgentsAllowed, Error> {
        only_the_app(self)?;
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let request = serde_json::to_string(&(ALLOW, seen))?;
        self.in_immediate_write(|workspace| {
            if let Some(saved) =
                write_scope::replay_outcome::<Receipt>(&workspace.connection, request_id, &request)?
            {
                return Ok(saved.result);
            }
            crate::upload_destination::reject_reserved_request(&workspace.connection, request_id)?;
            let questions = workspace.agents_questions()?;
            let setup = workspace.workflow_setup()?;
            let on: Vec<String> = workspace
                .step_automations()?
                .into_iter()
                .filter(|step| step.on)
                .map(|step| step.step_id)
                .collect();
            let mut asked = Vec::new();
            let mut changes = Vec::new();
            let mut by_itself = Vec::new();
            for one in seen {
                if !questions.contains(one) {
                    return Err(refusal(CHANGED));
                }
                let workflow: &Workflow = setup
                    .workflows
                    .iter()
                    .find(|workflow| workflow.id == one.workflow_id)
                    .ok_or_else(|| refusal(CHANGED))?;
                asked.push(one.clone());
                for step in &workflow.steps {
                    let Some(StepWho::Agent {
                        agent,
                        starts,
                        access,
                        asks_for,
                    }) = &step.who
                    else {
                        continue;
                    };
                    if let Some(asked) = asks_for {
                        changes.push(SetupChange::SaveStep {
                            workflow: workflow.id.clone(),
                            id: Some(step.id.clone()),
                            entries: StepEntries {
                                who: Some(StepWho::Agent {
                                    agent: agent.clone(),
                                    starts: *starts,
                                    access: if rank(*asked) > rank(*access) {
                                        *asked
                                    } else {
                                        *access
                                    },
                                    asks_for: None,
                                }),
                                ..StepEntries::default()
                            },
                        });
                    }
                    if *starts == StepStarts::ByItself {
                        by_itself.push(step.id.clone());
                    }
                }
            }
            let setup = if changes.is_empty() {
                None
            } else {
                Some(crate::workflows::allow_steps(&workspace.connection, changes)?.change)
            };
            for step in &by_itself {
                crate::workflow_runs::follow_choice(&workspace.connection, step)?;
            }
            by_itself.retain(|step| !on.contains(step));
            let receipt = Receipt {
                result: AgentsAllowed {
                    id: request_id.to_owned(),
                    workflows: asked,
                },
                setup,
                switched: by_itself,
            };
            write_scope::save_outcome(&workspace.connection, request_id, &request, &receipt)?;
            Ok(receipt.result)
        })
    }

    /// Takes a yes back: the access and the switches are as they were before it.
    pub fn undo_let_agents_start(&mut self, request_id: &str, allowed: &str) -> Result<(), Error> {
        only_the_app(self)?;
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let request = serde_json::to_string(&(UNDO, allowed))?;
        self.in_immediate_write(|workspace| {
            if write_scope::replay_outcome::<bool>(&workspace.connection, request_id, &request)?
                .is_some()
            {
                return Ok(());
            }
            crate::upload_destination::reject_reserved_request(&workspace.connection, request_id)?;
            let unknown = || refusal("No answer about Agents has that ID");
            let (original, answer) = write_scope::request_outcome(&workspace.connection, allowed)?
                .ok_or_else(unknown)?;
            let original: serde_json::Value = serde_json::from_str(&original)?;
            if original.get(0).and_then(serde_json::Value::as_str) != Some(ALLOW) {
                return Err(unknown());
            }
            let receipt: Receipt = serde_json::from_str(&answer)?;
            if let Some(change) = receipt.setup {
                workspace.undo_template_setup(&change)?;
            }
            for step in receipt.switched {
                crate::workflow_runs::switch_off(&workspace.connection, &step)?;
            }
            write_scope::save_outcome(&workspace.connection, request_id, &request, &true)?;
            Ok(())
        })
    }
}
