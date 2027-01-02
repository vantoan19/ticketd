//! The Agents of a template: how they arrive, the one question for each Workflow, what
//! isn't ready here, saving them again and taking them back.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use tempfile::TempDir;
use ticketd_core::{
    AgentChanges, AgentsQuestion, SetupChange, SetupRequest, StepAccess, StepEntries, StepStarts,
    StepWho, Template, TemplateApply, TemplateChoice, TemplateFrom, TemplateNeedKind, TemplatePart,
    TemplatePreview, TemplateSource, TicketPatch, UsedTemplate, Workflow, Workspace,
};

const LATER: &str = "2999-01-01T00:00:00.000Z";

const DATA: &str = r##"{
  "ticketd": "template", "format": 1, "name": "Small fixes", "version": 1, "author": "Mika",
  "types": [{"name": "Bug", "workflow": "Bug Fixing", "agent": "Folio"}],
  "workflows": [{"name": "Bug Fixing", "steps": [
    {"name": "Needs triage", "kind": "Todo", "start": true, "on": {"Confirmed": "Fixing"}},
    {"name": "Fixing", "kind": "In progress", "on": {"Fixed": "Checking"},
     "who": {"agent": "Folio", "starts": "automatic", "access": "edit",
             "says": "Write the note in Notion."}},
    {"name": "Checking", "kind": "In progress", "on": {"Passed": "Review"},
     "back": {"Changes": "Fixing"},
     "who": {"agent": "Iris", "starts": "manual", "access": "check"}},
    {"name": "Review", "kind": "In review", "always_asks": true, "on": {"Accept": "Done"},
     "who": "you"},
    {"name": "Done", "kind": "Done"}
  ]}],
  "works_with": ["Notion"],
  "agents": [
    {"name": "Folio", "role": "Engineer", "picture": "cat", "runs_with": "claude-code",
     "instructions": "Fix the cause, not the symptom."},
    {"name": "Iris", "role": "Reviewer", "runs_with": "newapp",
     "instructions": "Check work you did not do."}
  ]
}"##;

struct Desk {
    _temp: TempDir,
    path: std::path::PathBuf,
    workspace: Workspace,
}

fn desk() -> Desk {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&path).unwrap();
    Desk {
        _temp: temp,
        path,
        workspace,
    }
}

fn template() -> Template {
    Template::read(DATA.as_bytes()).unwrap()
}

fn add(workspace: &mut Workspace, template: &Template, choice: &TemplateChoice) -> UsedTemplate {
    let basis = workspace.preview_template(template, choice).unwrap().basis;
    match workspace
        .use_template("add", template, choice, &basis)
        .unwrap()
    {
        TemplateApply::Applied(used) => used,
        TemplateApply::Review(preview) => panic!("not added: {:?}", preview.conflicts),
    }
}

fn bug_fixing(workspace: &Workspace) -> Workflow {
    workspace
        .workflow_setup()
        .unwrap()
        .workflows
        .into_iter()
        .find(|workflow| workflow.name == "Bug Fixing")
        .unwrap()
}

fn who(workflow: &Workflow, step: &str) -> (StepStarts, StepAccess, Option<StepAccess>) {
    match &workflow.steps.iter().find(|s| s.name == step).unwrap().who {
        Some(StepWho::Agent {
            starts,
            access,
            asks_for,
            ..
        }) => (*starts, *access, *asks_for),
        other => panic!("{step} has an Agent, not {other:?}"),
    }
}

fn step_id(workflow: &Workflow, name: &str) -> String {
    workflow
        .steps
        .iter()
        .find(|step| step.name == name)
        .unwrap()
        .id
        .clone()
}

fn switched_on(workspace: &Workspace) -> Vec<String> {
    workspace
        .step_automations()
        .unwrap()
        .into_iter()
        .filter(|step| step.on)
        .map(|step| step.step)
        .collect()
}

fn move_to(workspace: &mut Workspace, ticket: &str, step: &str) {
    workspace
        .change_ticket(
            ticket,
            TicketPatch {
                project_status: Some(step.to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
}

/// A new Bug moved to the fixing step, and what the runner then takes up.
fn arrives(workspace: &mut Workspace) -> usize {
    let ticket = workspace.create_ticket("Fix the cache").unwrap().reference;
    workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let fixing = step_id(&bug_fixing(workspace), "Fixing");
    move_to(workspace, &ticket, &fixing);
    workspace.queue_step_arrivals().unwrap();
    workspace
        .start_automation_runs_at(2, Some(LATER))
        .unwrap()
        .len()
}

fn missing(preview: &TemplatePreview) -> Vec<(TemplateNeedKind, String, Vec<String>, bool)> {
    let mut preview = preview.clone();
    // Claude Code is installed, Notion is not connected.
    preview.keep_missing(&|app| app == "claude-code", &|_| Some(false));
    preview
        .needs
        .into_iter()
        .map(|need| (need.kind, need.name, need.agents, need.checked))
        .collect()
}

#[test]
fn agents_arrive_reading_with_every_start_off_and_nobody_starts() {
    let mut desk = desk();
    let workspace = &mut desk.workspace;
    let template = template();
    // A Bug of yours with a ticket, which takes the template's steps.
    workspace
        .change_setup(
            "bug",
            &serde_json::from_value(serde_json::json!({"changes": [
                {"kind": "save_type", "entries": {"name": "Bug"}}
            ]}))
            .unwrap(),
        )
        .unwrap();
    let ticket = workspace.create_ticket("Already here").unwrap().reference;
    workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let choice = TemplateChoice {
        take: ["Bug".to_owned()].into(),
        ..Default::default()
    };
    let preview = workspace.preview_template(&template, &choice).unwrap();
    assert_eq!(
        missing(&preview),
        [
            (
                TemplateNeedKind::App,
                "newapp".into(),
                vec!["Iris".into()],
                true
            ),
            (
                TemplateNeedKind::Service,
                "Notion".into(),
                vec!["Folio".into()],
                true
            ),
        ]
    );
    let used = add(workspace, &template, &choice);
    assert_eq!(missing(&used.preview).len(), 2, "also after adding");

    let flow = bug_fixing(workspace);
    assert_eq!(used.workflows, std::slice::from_ref(&flow.id));
    assert_eq!(
        who(&flow, "Fixing"),
        (
            StepStarts::ByItself,
            StepAccess::Read,
            Some(StepAccess::Edit)
        )
    );
    assert_eq!(
        who(&flow, "Checking"),
        (
            StepStarts::ByHand,
            StepAccess::Read,
            Some(StepAccess::Check)
        )
    );
    assert!(
        flow.steps
            .iter()
            .any(|step| step.name == "Review" && step.always_asks)
    );
    let agents = workspace.agents().unwrap();
    let folio = agents.iter().find(|agent| agent.name == "Folio").unwrap();
    assert_eq!(folio.instructions, "Fix the cause, not the symptom.");
    assert!(
        !workspace
            .automation_agent(&folio.id)
            .unwrap()
            .settings
            .tools
            .edit_files
    );
    let iris = agents.iter().find(|agent| agent.name == "Iris").unwrap();
    assert_eq!(iris.runs_with.harness.as_str(), "newapp");

    assert!(switched_on(workspace).is_empty());
    workspace.queue_step_arrivals().unwrap();
    assert!(
        workspace
            .start_automation_runs_at(2, Some(LATER))
            .unwrap()
            .is_empty()
    );
    assert!(
        workspace
            .ticket_automation_runs(&ticket)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn without_automations_every_step_is_started_by_hand() {
    let mut desk = desk();
    let choice = TemplateChoice {
        without: [TemplatePart::Automations].into(),
        ..Default::default()
    };
    add(&mut desk.workspace, &template(), &choice);
    assert_eq!(
        who(&bug_fixing(&desk.workspace), "Fixing"),
        (StepStarts::ByHand, StepAccess::Read, Some(StepAccess::Edit))
    );
    assert!(
        question(&desk.workspace)
            .iter()
            .all(|(_, agents)| { agents.iter().all(|(_, _, by_itself)| !by_itself) })
    );
}

#[test]
fn an_agent_of_yours_with_the_name_is_used_and_stays_as_it_is() {
    let mut desk = desk();
    let workspace = &mut desk.workspace;
    let mine = workspace
        .create_agent(AgentChanges {
            name: Some("folio".into()),
            instructions: Some("Mine.".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let settings = workspace.automation_agent(&mine.id).unwrap();
    let used = add(workspace, &template(), &TemplateChoice::default());
    assert_eq!(workspace.agent(&mine.id).unwrap(), mine);
    assert_eq!(workspace.automation_agent(&mine.id).unwrap(), settings);
    let flow = bug_fixing(workspace);
    assert!(matches!(
        &flow.steps[1].who,
        Some(StepWho::Agent { agent, .. }) if agent == &mine.id
    ));
    assert_eq!(workspace.agents().unwrap().len(), 2);

    workspace
        .undo_template("undo", used.id.as_deref().unwrap())
        .unwrap();
    assert_eq!(workspace.agents().unwrap(), [mine]);
}

type Asked = Vec<(String, Vec<(String, StepAccess, bool)>)>;

fn question(workspace: &Workspace) -> Asked {
    workspace
        .agents_questions()
        .unwrap()
        .into_iter()
        .map(
            |AgentsQuestion {
                 workflow, agents, ..
             }| {
                (
                    workflow,
                    agents
                        .into_iter()
                        .map(|one| (one.name, one.access, one.by_itself))
                        .collect(),
                )
            },
        )
        .collect()
}

/// The questions about these Workflows, as a screen would show them.
fn asked(workspace: &Workspace, workflows: &[String]) -> Vec<AgentsQuestion> {
    let mut questions = workspace.agents_questions().unwrap();
    questions.retain(|one| workflows.contains(&one.workflow_id));
    questions
}

#[test]
fn one_yes_for_a_workflow_gives_the_access_and_the_switch_and_can_be_taken_back() {
    let mut desk = desk();
    let used = add(&mut desk.workspace, &template(), &TemplateChoice::default());
    assert_eq!(
        question(&desk.workspace),
        [(
            "Bug Fixing".to_owned(),
            vec![
                ("Folio".to_owned(), StepAccess::Edit, true),
                ("Iris".to_owned(), StepAccess::Check, false),
            ]
        )]
    );

    // The command line is where an Agent works too, whatever it calls itself.
    let seen = asked(&desk.workspace, &used.workflows);
    let mut terminal = Workspace::open(&desk.path).unwrap();
    terminal.act_from_command_line().unwrap();
    let before = terminal.change_token().unwrap();
    assert!(
        terminal
            .let_agents_start("no", &seen)
            .unwrap_err()
            .to_string()
            .contains("in the ticketd app")
    );
    assert_eq!(terminal.change_token().unwrap(), before);
    assert!(switched_on(&desk.workspace).is_empty());

    let allowed = desk.workspace.let_agents_start("yes", &seen).unwrap();
    assert_eq!(
        desk.workspace.let_agents_start("yes", &seen).unwrap(),
        allowed
    );
    let before = terminal.change_token().unwrap();
    assert!(
        terminal
            .undo_let_agents_start("back", &allowed.id)
            .unwrap_err()
            .to_string()
            .contains("in the ticketd app")
    );
    assert_eq!(terminal.change_token().unwrap(), before);
    let flow = bug_fixing(&desk.workspace);
    assert_eq!(
        who(&flow, "Fixing"),
        (StepStarts::ByItself, StepAccess::Edit, None)
    );
    assert_eq!(
        who(&flow, "Checking"),
        (StepStarts::ByHand, StepAccess::Check, None)
    );
    assert_eq!(switched_on(&desk.workspace), ["Fixing"]);
    assert!(question(&desk.workspace).is_empty());

    // The yes changed the Workflow, so the template stays until the yes is taken back.
    let id = used.id.unwrap();
    let refused = desk.workspace.undo_template("early", &id).unwrap_err();
    // It names what to take back.
    assert!(
        refused.to_string().contains(
            "Set the access back to Read only at these steps, then undo: \
             Fixing in Bug Fixing, Checking in Bug Fixing."
        ),
        "{refused}"
    );
    assert_eq!(desk.workspace.agents().unwrap().len(), 2);
    assert_eq!(switched_on(&desk.workspace), ["Fixing"]);

    desk.workspace
        .undo_let_agents_start("back", &allowed.id)
        .unwrap();
    assert!(switched_on(&desk.workspace).is_empty());
    assert_eq!(
        who(&bug_fixing(&desk.workspace), "Fixing"),
        (
            StepStarts::ByItself,
            StepAccess::Read,
            Some(StepAccess::Edit)
        )
    );
    desk.workspace.undo_template("undo", &id).unwrap();
    assert!(desk.workspace.agents().unwrap().is_empty());
}

#[test]
fn a_template_goes_once_its_steps_are_set_back_by_hand() {
    let mut desk = desk();
    let used = add(&mut desk.workspace, &template(), &TemplateChoice::default());
    let seen = asked(&desk.workspace, &used.workflows);
    desk.workspace.let_agents_start("yes", &seen).unwrap();

    // The status line with its Undo is gone, so each step is set back on its own.
    let flow = bug_fixing(&desk.workspace);
    let changes = flow
        .steps
        .iter()
        .filter_map(|step| {
            let Some(StepWho::Agent {
                agent,
                starts,
                access,
                ..
            }) = &step.who
            else {
                return None;
            };
            (*access != StepAccess::Read).then(|| SetupChange::SaveStep {
                workflow: flow.id.clone(),
                id: Some(step.id.clone()),
                entries: StepEntries {
                    who: Some(StepWho::Agent {
                        agent: agent.clone(),
                        starts: *starts,
                        access: StepAccess::Read,
                        asks_for: None,
                    }),
                    ..Default::default()
                },
            })
        })
        .collect();
    desk.workspace
        .change_setup(
            "back",
            &SetupRequest {
                changes,
                basis: None,
                moves: Default::default(),
            },
        )
        .unwrap();

    desk.workspace
        .undo_template("undo", used.id.as_deref().unwrap())
        .unwrap();
    assert!(desk.workspace.agents().unwrap().is_empty());
    assert!(switched_on(&desk.workspace).is_empty());
}

#[test]
fn a_yes_to_a_question_that_changed_is_refused() {
    let mut desk = desk();
    let used = add(&mut desk.workspace, &template(), &TemplateChoice::default());
    let seen = asked(&desk.workspace, &used.workflows);
    // While the question is open, a step asks for more than it showed.
    let flow = bug_fixing(&desk.workspace);
    let step = step_id(&flow, "Checking");
    let agent = desk.workspace.find_agent("iris").unwrap().id;
    desk.workspace
        .change_setup(
            "edited",
            &SetupRequest {
                changes: vec![SetupChange::SaveStep {
                    workflow: flow.id,
                    id: Some(step),
                    entries: StepEntries {
                        who: Some(StepWho::Agent {
                            agent,
                            starts: StepStarts::ByHand,
                            access: StepAccess::Edit,
                            asks_for: None,
                        }),
                        ..Default::default()
                    },
                }],
                basis: None,
                moves: Default::default(),
            },
        )
        .unwrap();
    let refused = desk.workspace.let_agents_start("yes", &seen).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("This changed since you looked. Look again."),
        "{refused}"
    );
    assert!(switched_on(&desk.workspace).is_empty());
    assert_eq!(
        who(&bug_fixing(&desk.workspace), "Fixing").1,
        StepAccess::Read
    );
    let now = asked(&desk.workspace, &used.workflows);
    assert_ne!(now, seen);
    desk.workspace.let_agents_start("again", &now).unwrap();
}

#[test]
fn after_the_yes_a_new_arrival_starts() {
    let mut desk = desk();
    let used = add(&mut desk.workspace, &template(), &TemplateChoice::default());
    assert_eq!(arrives(&mut desk.workspace), 0);
    let seen = asked(&desk.workspace, &used.workflows);
    desk.workspace.let_agents_start("yes", &seen).unwrap();
    assert_eq!(arrives(&mut desk.workspace), 1);
}

#[test]
fn undo_never_removes_an_agent_that_was_changed_or_has_worked() {
    let mut desk = desk();
    let workspace = &mut desk.workspace;
    let used = add(workspace, &template(), &TemplateChoice::default());
    let id = used.id.unwrap();
    let iris = workspace.find_agent("iris").unwrap();
    let change = |instructions: &str| AgentChanges {
        instructions: Some(instructions.into()),
        ..Default::default()
    };
    workspace
        .update_agent(&iris.id, change("Mine now."))
        .unwrap();
    let refused = workspace.undo_template("changed", &id).unwrap_err();
    assert!(refused.to_string().contains("\"Iris\""), "{refused}");
    workspace
        .update_agent(&iris.id, change("Check work you did not do."))
        .unwrap();

    // It has worked: a ticket is assigned to it.
    let ticket = workspace.create_ticket("Look").unwrap().reference;
    workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                assigned_agent: Some(Some(iris.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(workspace.undo_template("worked", &id).is_err());
    assert_eq!(workspace.agents().unwrap().len(), 2);
}

#[test]
fn a_saved_template_brings_its_agents_and_services_to_another_workspace() {
    let mut desk = desk();
    let used = add(&mut desk.workspace, &template(), &TemplateChoice::default());
    let seen = asked(&desk.workspace, &used.workflows);
    desk.workspace.let_agents_start("yes", &seen).unwrap();
    let saved = desk
        .workspace
        .template_from(&TemplateFrom {
            source: TemplateSource::Type("Bug".into()),
            name: "Mine".into(),
            audience: None,
            author: "Mika".into(),
        })
        .unwrap();
    let text = saved.write().unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["works_with"], serde_json::json!(["Notion"]));

    let mut other = self::desk();
    add(
        &mut other.workspace,
        &Template::read(text.as_bytes()).unwrap(),
        &TemplateChoice::default(),
    );
    let flow = bug_fixing(&other.workspace);
    assert_eq!(
        who(&flow, "Fixing"),
        (
            StepStarts::ByItself,
            StepAccess::Read,
            Some(StepAccess::Edit)
        )
    );
    assert!(switched_on(&other.workspace).is_empty());
    let mut names: Vec<_> = other
        .workspace
        .agents()
        .unwrap()
        .into_iter()
        .map(|agent| (agent.name, agent.runs_with.harness.as_str().to_owned()))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            ("Folio".to_owned(), "claude-code".to_owned()),
            ("Iris".to_owned(), "newapp".to_owned())
        ]
    );
}
