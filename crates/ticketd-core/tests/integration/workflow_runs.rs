//! The Agent at a step: the person starts it, what it is sent, and every way its run
//! ends without a result. A result needs a Chat that calls, so the CLI tests give it.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use std::path::PathBuf;

use tempfile::TempDir;
use ticketd_core::{
    AgentChanges, AgentStart, AutomationAgentSettings, AutomationRunStatus, ChatListFilter,
    ChatObservation, ChatTurnState, EvidenceInput, EvidenceKind, Reason, RunAction, RunsWith,
    Standing, StartStep, StartedBy, Status, StepOutcome, StepStarted, TakeWorkflowOutcome,
    Template, TemplateChoice, TicketPatch, TicketTagColor, Workspace,
};

use crate::support::worktree_git::git;

const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";
const LATER: &str = "2999-01-01T00:00:00.000Z";

struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    ticket: String,
    agent: String,
    todo: String,
    step: String,
}

impl Fixture {
    fn new(access: &str) -> Self {
        Self::in_project(access, false)
    }

    /// A ticket at "Check the fix", a step of the Agent Folio with this access.
    fn in_project(access: &str, project: bool) -> Self {
        let temp = TempDir::new().unwrap();
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
        let project = project.then(|| {
            let source = temp.path().join("project");
            std::fs::create_dir(&source).unwrap();
            git(&source, &["init", "-b", "main"]);
            git(&source, &["config", "user.name", "Fixture"]);
            git(&source, &["config", "user.email", "fixture@example.test"]);
            git(&source, &["config", "commit.gpgSign", "false"]);
            git(&source, &["commit", "--allow-empty", "-m", "Project base"]);
            workspace
                .create_project("Project", source.to_str().unwrap())
                .unwrap()
                .id
        });
        let mut status = |name: &str, kind: Status| {
            workspace
                .add_workspace_status(name, kind, TicketTagColor::Teal, None)
                .unwrap()
                .statuses
                .into_iter()
                .find(|status| status.name == name)
                .unwrap()
                .id
                .unwrap()
        };
        let todo = status("Waiting room", Status::Todo);
        let step = status("Check the fix", Status::InReview);
        let done = status("Checked", Status::Done);
        let at = step.clone();
        let agent = workspace
            .create_automation_agent(AutomationAgentSettings {
                name: "Folio".into(),
                ..Default::default()
            })
            .unwrap()
            .id;
        let request = serde_json::from_value(serde_json::json!({ "changes": [{
            "kind": "save_step", "workflow": EVERYDAY, "id": step,
            "entries": {
                "who": {"kind": "agent", "agent": agent, "starts": "by_hand", "access": access},
                "says": "Try the fix on a slow network.",
                "outcomes": [{
                    "id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38", "name": "Passed",
                    "to": {"kind": "step", "id": done}
                }]
            }
        }]}))
        .unwrap();
        workspace.change_setup("agent-step", &request).unwrap();
        let ticket = workspace
            .create_ticket_in_project("Fix the cache", project.as_deref())
            .unwrap()
            .reference;
        workspace
            .change_ticket(
                &ticket,
                TicketPatch {
                    body: Some("You may edit files.".into()),
                    project_status: Some(step),
                    ..Default::default()
                },
            )
            .unwrap();
        Self {
            temp,
            workspace,
            ticket,
            agent,
            todo,
            step: at,
        }
    }

    fn visit(&self) -> String {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        ticket.place.unwrap().visit.unwrap().id
    }

    fn standing(&self) -> Standing {
        let mut states = self
            .workspace
            .step_states(std::slice::from_ref(&self.ticket))
            .unwrap();
        states.remove(0).standing
    }

    fn request(&self) -> StartStep {
        StartStep {
            reference: self.ticket.clone(),
            visit: self.visit(),
            agent: None,
        }
    }

    /// The person's Start, and the run it queued.
    fn start(&mut self) -> String {
        let request = self.request();
        match self.workspace.start_step("start", &request).unwrap() {
            StepStarted::Runs { run, .. } => run,
            other => panic!("a run starts, got {other:?}"),
        }
    }

    /// Waits out the five seconds, then takes the run up as the runner does.
    fn begin(&mut self, run: &str) -> RunAction {
        std::thread::sleep(std::time::Duration::from_millis(5100));
        self.workspace.start_automation_runs(2).unwrap();
        self.workspace.advance_automation_run(run, None).unwrap()
    }

    fn running(&mut self) -> (String, AgentStart) {
        let run = self.start();
        match self.begin(&run) {
            RunAction::RunAgent(start) => (run, start),
            other => panic!("the Agent is to be run, got {other:?}"),
        }
    }

    fn move_away(&mut self) {
        let todo = self.todo.clone();
        self.workspace
            .change_ticket(
                &self.ticket,
                TicketPatch {
                    project_status: Some(todo),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    fn message(start: &AgentStart) -> &str {
        match &start.started_by {
            StartedBy::Step { message } => message,
            other => panic!("a step starts it, got {other:?}"),
        }
    }
}

#[test]
fn a_start_waits_five_seconds_and_is_made_once() {
    let mut f = Fixture::new("read");
    assert_eq!(
        f.standing(),
        Standing::Waits {
            reason: Reason::YouStart
        }
    );
    let request = f.request();
    let first = f.workspace.start_step("start", &request).unwrap();

    assert_eq!(f.workspace.start_step("start", &request).unwrap(), first);
    assert!(matches!(f.standing(), Standing::InLine { .. }));
    let refused = f.workspace.start_step("again", &request).unwrap_err();
    assert!(refused.to_string().contains("already works"), "{refused}");
    // The five seconds of Undo are not over.
    assert!(f.workspace.start_automation_runs(2).unwrap().is_empty());
}

#[test]
fn a_start_names_the_visit_the_person_saw() {
    let mut f = Fixture::new("read");
    let request = f.request();
    f.move_away();

    assert!(f.workspace.start_step("late", &request).is_err());
}

#[test]
fn an_agent_that_reads_is_sent_the_step_in_a_chat_of_its_own() {
    let mut f = Fixture::new("read");
    let (_, start) = f.running();

    let message = Fixture::message(&start);
    assert!(
        message.starts_with("You work at \"Check the fix\" in "),
        "{message}"
    );
    let words = [
        "Try the fix on a slow network.",
        &format!("ticketd show {}", f.ticket),
        "You may read files. You may not change files.",
        "Don't push, and leave other branches alone.",
        "ticketd work finish",
        "Passed: goes to Checked",
        "You are Folio.",
    ];
    for word in words {
        assert!(message.contains(word), "{word} is missing from {message}");
    }
    // The ticket's own words reach it as data, through ticketd.
    assert!(!message.contains("You may edit files."), "{message}");
    let tools = &start.agent.settings.tools;
    assert!(tools.read_files && !tools.edit_files && !tools.run_commands);
    assert_eq!(start.agent.settings.turn_limit, 40);
    let chats = f.workspace.list_chats(ChatListFilter::Active).unwrap();
    assert!(chats.iter().any(|chat| chat.id == start.chat_id
        && chat.title.as_deref() == Some(&format!("Check the fix: {} Fix the cache", f.ticket))));
    // The Chat list shows it with the Agent's face.
    let of_agents = f.workspace.agent_chats().unwrap();
    assert!(
        of_agents
            .iter()
            .any(|agent| agent.name == "Folio" && agent.chat_ids.contains(&start.chat_id))
    );
    assert!(matches!(
        f.standing(),
        Standing::Working { driven: false, .. }
    ));
}

#[test]
fn a_projects_own_words_for_a_type_reach_the_agent_at_a_step() {
    let mut f = Fixture::in_project("read", true);
    let project = f.workspace.show_ticket(&f.ticket).unwrap().project_id;
    let template = Template::read(
        br#"{"ticketd":"template","format":1,"name":"Reports","version":1,"author":"A",
            "types":[{"name":"Report"}],
            "instructions":[{"name":"Report notes","read_for":"Report","body":"Show the evidence."}]}"#,
    )
    .unwrap();
    let choice = TemplateChoice {
        project,
        ..Default::default()
    };
    let preview = f.workspace.preview_template(&template, &choice).unwrap();
    f.workspace
        .use_template("template", &template, &choice, &preview.basis)
        .unwrap();
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                ticket_type: Some(Some("Report".into())),
                ..Default::default()
            },
        )
        .unwrap();

    let (_, start) = f.running();

    let message = Fixture::message(&start);
    let step = message.find("Try the fix on a slow network.").unwrap();
    let kind = message.find("Show the evidence.").unwrap();
    assert!(step < kind, "{message}");
}

#[test]
fn an_agent_that_edits_gets_the_tickets_own_folder_and_longer_limits() {
    let mut f = Fixture::in_project("edit", true);
    let (_, start) = f.running();

    let chat = f.workspace.chat(&start.chat_id).unwrap();
    let folder = PathBuf::from(&chat.execution_folder);
    assert_ne!(folder, f.temp.path().join("project"));
    let branch = format!("ticketd/{}", f.ticket.to_lowercase());
    let message = Fixture::message(&start);
    assert!(
        message.contains(&format!("branch {branch}, commit ")),
        "{message}"
    );
    assert!(message.contains("You may edit files and run commands in this folder."));
    let tools = &start.agent.settings.tools;
    assert!(tools.edit_files && tools.run_commands && tools.any_command);
    assert_eq!(start.agent.settings.turn_limit, 200);
    assert_eq!(start.agent.settings.time_limit_minutes, 60);
}

#[test]
fn work_that_is_not_on_this_computer_stops_the_start_and_says_which() {
    let mut f = Fixture::in_project("check", true);
    f.workspace
        .add_evidence(
            &f.ticket,
            EvidenceInput {
                kind: EvidenceKind::Commit,
                name: "Fix".into(),
                value: "0123456789012345678901234567890123456789".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let run = f.start();

    assert!(matches!(f.begin(&run), RunAction::End(_)));
    assert!(matches!(
        f.standing(),
        Standing::Stopped {
            reason: Some(Reason::WorkMissing { .. }),
            ..
        }
    ));
}

#[test]
fn a_turn_without_a_result_is_asked_once_and_then_the_ticket_says_so() {
    let mut f = Fixture::new("read");
    let (run, first) = f.running();

    let RunAction::RunAgent(second) = f
        .workspace
        .advance_automation_run(&run, Some(StepOutcome::Completed))
        .unwrap()
    else {
        panic!("it is asked again");
    };
    assert_eq!(second.chat_id, first.chat_id);
    assert!(Fixture::message(&second).contains("You have not given a result yet."));
    f.workspace
        .advance_automation_run(&run, Some(StepOutcome::Completed))
        .unwrap();

    assert_eq!(
        f.standing(),
        Standing::Stopped {
            text: "Folio stopped before a result.".into(),
            reason: None,
        }
    );
    assert_eq!(
        f.workspace.automation_run(&run).unwrap().status,
        AutomationRunStatus::NeedsAttention
    );
}

#[test]
fn an_agent_that_fails_says_why_on_the_ticket_and_can_be_started_again() {
    let mut f = Fixture::new("read");
    let (run, first) = f.running();

    assert!(
        f.workspace
            .fail_automation_run(&run, "The app closed.")
            .unwrap()
    );

    assert_eq!(
        f.standing(),
        Standing::Stopped {
            text: "The app closed.".into(),
            reason: None,
        }
    );
    let request = f.request();
    let again = f.workspace.start_step("again", &request).unwrap();
    assert!(matches!(
        again,
        StepStarted::Runs { chat_id: Some(chat), .. } if chat == first.chat_id
    ));
}

#[test]
fn a_run_the_person_stops_asks_nothing_of_them() {
    let mut f = Fixture::new("read");
    let run = f.start();

    f.workspace.stop_automation_run(&run).unwrap();

    assert_eq!(
        f.standing(),
        Standing::Waits {
            reason: Reason::YouStart
        }
    );
}

#[test]
fn a_ticket_that_moved_on_stops_its_agent_after_five_seconds() {
    let mut f = Fixture::new("read");
    let (run, start) = f.running();
    f.move_away();

    assert!(f.workspace.settle_step_runs(None).unwrap().is_empty());
    assert_eq!(
        f.workspace.settle_step_runs(Some(LATER)).unwrap(),
        vec![start.chat_id]
    );

    let run = f.workspace.automation_run(&run).unwrap();
    assert_eq!(run.status, AutomationRunStatus::NeedsAttention);
    assert_eq!(run.reason.as_deref(), Some("The ticket moved on."));
    assert!(!run.needs_you);
}

#[test]
fn an_undone_move_leaves_the_agent_at_work() {
    let mut f = Fixture::new("read");
    f.running();
    let step = f.step.clone();
    f.move_away();
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                project_status: Some(step),
                ..Default::default()
            },
        )
        .unwrap();

    assert!(
        f.workspace
            .settle_step_runs(Some(LATER))
            .unwrap()
            .is_empty()
    );
    assert!(matches!(f.standing(), Standing::Working { .. }));
}

#[test]
fn an_agent_before_whoever_has_the_ticket_picks_it_up_once_it_has_started() {
    let mut f = Fixture::new("read");
    let after = f
        .workspace
        .add_workspace_status("Theirs", Status::InReview, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Theirs")
        .unwrap()
        .id
        .unwrap();
    let request = serde_json::from_value(serde_json::json!({ "changes": [
        { "kind": "save_step", "workflow": EVERYDAY, "id": after,
          "entries": { "who": {"kind": "holder"} } },
        { "kind": "save_step", "workflow": EVERYDAY, "id": f.step,
          "entries": { "outcomes": [{
              "id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38", "name": "Picked up",
              "to": {"kind": "step", "id": after}
          }]}}
    ]}))
    .unwrap();
    f.workspace.change_setup("hand-over", &request).unwrap();
    let (run, start) = f.running();
    // Its Chat began at the step before, and is still the one of this work.
    let states = f
        .workspace
        .step_states(std::slice::from_ref(&f.ticket))
        .unwrap();
    assert_eq!(states[0].chat_id.as_deref(), Some(start.chat_id.as_str()));
    assert_eq!(
        f.workspace
            .show_ticket(&f.ticket)
            .unwrap()
            .place
            .unwrap()
            .step
            .name,
        "Check the fix"
    );

    f.workspace.automation_agent_began(&run).unwrap();
    f.workspace.automation_agent_began(&run).unwrap();

    let ticket = f.workspace.show_ticket(&f.ticket).unwrap();
    assert_eq!(ticket.place.unwrap().step.name, "Theirs");
    assert_eq!(ticket.assigned_agent.unwrap().id, f.agent);
    assert!(
        f.workspace
            .settle_step_runs(Some(LATER))
            .unwrap()
            .is_empty()
    );
    assert!(matches!(f.standing(), Standing::Working { .. }));
}

#[test]
fn only_the_app_says_who_works_at_a_step_and_how_far_they_may_go() {
    let mut f = Fixture::new("read");
    let (_, start) = f.running();
    let owner = |who: serde_json::Value, step: &str| {
        serde_json::from_value(serde_json::json!({ "changes": [{
            "kind": "save_step", "workflow": EVERYDAY, "id": step, "entries": { "who": who }
        }]}))
        .unwrap()
    };
    let wider = serde_json::json!(
        {"kind": "agent", "agent": f.agent, "starts": "by_hand", "access": "edit"}
    );
    let open = || Workspace::open(f.temp.path().join("workspace.sqlite3")).unwrap();
    let mut chat = open();
    chat.act_from_command_line().unwrap();
    chat.act_for_chat_call(&start.chat_id, None).unwrap();
    let mut automation = open();
    automation.act_for_automation().unwrap();
    let mut terminal = open();
    terminal.act_from_command_line().unwrap();

    for agent in [&mut chat, &mut automation, &mut terminal] {
        let refused = agent.change_setup("widen", &owner(wider.clone(), &f.step));
        assert!(refused.unwrap_err().to_string().contains("Only a person"));
        assert!(
            agent
                .create_automation_agent(AutomationAgentSettings::default())
                .is_err()
        );
        assert!(
            agent
                .update_automation_agent(&f.agent, AutomationAgentSettings::default())
                .is_err()
        );
        assert!(agent.delete_automation_agent(&f.agent).is_err());
    }
    // Nor may an Agent take a step from its owner.
    let nobody = owner(serde_json::json!({"kind": "nobody"}), &f.step);
    assert!(chat.change_setup("drop", &nobody).is_err());

    // The app changes it, and a person's terminal may hand it back to nobody.
    open()
        .change_setup("widen-in-the-app", &owner(wider, &f.step))
        .unwrap();
    terminal.change_setup("hand-back", &nobody).unwrap();
}

#[test]
fn a_check_in_a_folder_without_git_says_that_nothing_is_compared() {
    let mut f = Fixture::in_project("check", true);
    std::fs::remove_dir_all(f.temp.path().join("project/.git")).unwrap();
    let states = f
        .workspace
        .step_states(std::slice::from_ref(&f.ticket))
        .unwrap();
    assert!(states[0].unchecked);

    let (_, start) = f.running();

    let message = Fixture::message(&start);
    assert!(message.contains("This folder has no Git"), "{message}");
}

#[test]
fn the_read_a_ticket_page_waits_for_brings_what_goes_on_at_the_step() {
    let mut f = Fixture::new("read");
    let opened = |f: &Fixture| f.workspace.open_ticket(&f.ticket, &|_| true).unwrap();
    let states = |f: &Fixture| {
        f.workspace
            .step_states(std::slice::from_ref(&f.ticket))
            .unwrap()
    };
    // Waiting for the person's Start, then in line for its Agent.
    assert_eq!(opened(&f).step_state.as_ref(), states(&f).first());
    assert!(opened(&f).step_state.is_some());
    f.start();
    assert_eq!(opened(&f).step_state.as_ref(), states(&f).first());

    // A ticket at no such step brings none.
    let plain = f
        .workspace
        .create_ticket("Nothing to say")
        .unwrap()
        .reference;
    assert_eq!(
        f.workspace
            .open_ticket(&plain, &|_| true)
            .unwrap()
            .step_state,
        None
    );
}

#[test]
fn a_deleted_agent_is_the_reason_a_step_waits() {
    let mut f = Fixture::new("read");
    f.workspace.delete_automation_agent(&f.agent).unwrap();

    assert_eq!(
        f.standing(),
        Standing::Waits {
            reason: Reason::AgentGone
        }
    );
    let request = f.request();
    assert!(f.workspace.start_step("start", &request).is_err());
}

#[test]
fn an_app_that_is_not_set_up_here_is_named_before_a_start_is_tried() {
    let f = Fixture::new("read");
    let app = f
        .workspace
        .automation_agent(&f.agent)
        .unwrap()
        .settings
        .harness
        .as_str()
        .to_owned();

    let states = f
        .workspace
        .step_states_with(std::slice::from_ref(&f.ticket), &|_| false)
        .unwrap();

    assert_eq!(
        states[0].standing,
        Standing::Waits {
            reason: Reason::AppMissing { app }
        }
    );
    assert_eq!(
        f.standing(),
        Standing::Waits {
            reason: Reason::YouStart
        }
    );
}

#[test]
fn a_steps_message_puts_your_words_first_then_the_step_then_the_type() {
    let mut f = Fixture::new("read");
    let mut status = |name: &str| {
        f.workspace
            .add_workspace_status(name, Status::InReview, TicketTagColor::Teal, None)
            .unwrap()
            .statuses
            .into_iter()
            .find(|status| status.name == name)
            .unwrap()
            .id
            .unwrap()
    };
    let review = status("Your look");
    let request = serde_json::from_value(serde_json::json!({ "changes": [
        { "kind": "save_type", "entries": {
            "name": "Defect", "instructions": "Name the cause in the brief."
        }},
        { "kind": "save_step", "workflow": EVERYDAY, "id": review, "entries": { "outcomes": [{
            "id": "5b0f3c1e-2a7d-4f55-9a8e-6a3f1c2d4e5f", "name": "Ask for a change",
            "to": {"kind": "step", "id": f.step}
        }]}}
    ]}))
    .unwrap();
    f.workspace.change_setup("review", &request).unwrap();
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                ticket_type: Some(Some("Defect".into())),
                project_status: Some(review),
                ..Default::default()
            },
        )
        .unwrap();
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                outcome: Some(TakeWorkflowOutcome {
                    outcome: Some("Ask for a change".into()),
                    words: Some("Safari still fails.".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();

    let (_, start) = f.running();

    let message = Fixture::message(&start);
    let at = |words: &str| {
        message
            .find(words)
            .unwrap_or_else(|| panic!("{words} is missing from {message}"))
    };
    let order = [
        at("The person wrote: Safari still fails."),
        at("Try the fix on a slow network."),
        at("Name the cause in the brief."),
        at("You are Folio."),
    ];
    assert!(order.is_sorted(), "{message}");
}

#[test]
fn the_chat_of_a_step_stays_when_its_run_is_removed_after_90_days() {
    let mut f = Fixture::new("read");
    let (run, start) = f.running();
    f.workspace.stop_automation_run(&run).unwrap();

    f.workspace.upkeep(Some(LATER)).unwrap();

    assert!(f.workspace.automation_run(&run).is_err());
    let chats = f.workspace.list_chats(ChatListFilter::Active).unwrap();
    assert!(chats.iter().any(|chat| chat.id == start.chat_id));
}

#[test]
fn an_agent_set_to_an_app_you_drive_never_runs_alone_at_a_step() {
    let mut f = Fixture::new("read");
    f.workspace
        .update_agent(
            &f.agent,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: "antigravity".parse().unwrap(),
                    model: None,
                }),
                ..Default::default()
            },
        )
        .unwrap();

    let states = f
        .workspace
        .step_states_with(std::slice::from_ref(&f.ticket), &|app| app != "antigravity")
        .unwrap();
    assert_eq!(
        states[0].standing,
        Standing::Waits {
            reason: Reason::AppMissing {
                app: "antigravity".into()
            }
        }
    );
    let request = f.request();
    assert!(matches!(
        f.workspace.start_step("start", &request).unwrap(),
        StepStarted::YoursToDrive { .. }
    ));
}

/// An edit step on a ticket of a Project, worked to its result, which is Done.
fn worked_to_done() -> (Fixture, PathBuf) {
    let mut f = Fixture::in_project("edit", true);
    let (run, start) = f.running();
    let folder = PathBuf::from(f.workspace.chat(&start.chat_id).unwrap().execution_folder);
    std::fs::write(folder.join("fix"), "fixed\n").unwrap();
    let mut turn = |observation| {
        f.workspace
            .record_chat_observations(&start.chat_id, vec![observation])
    };
    turn(ChatObservation::TurnStarted {
        harness: None,
        native_session_id: None,
        turn_id: "turn-1".into(),
        native_turn_id: None,
        origin: None,
    })
    .unwrap();
    let mut agent = Workspace::open(f.temp.path().join("workspace.sqlite3")).unwrap();
    agent.act_for_chat_call(&start.chat_id, None).unwrap();
    agent
        .finish_workflow_work(&f.ticket, "Passed", "Fixed it.", None)
        .unwrap();
    f.workspace
        .advance_automation_run(&run, Some(StepOutcome::Completed))
        .unwrap();
    f.workspace
        .record_chat_observations(
            &start.chat_id,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn-1".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    assert_eq!(
        f.workspace.show_ticket(&f.ticket).unwrap().status,
        Status::Done
    );
    (f, folder)
}

#[test]
fn the_folder_of_a_closed_ticket_is_removed_once_its_work_is_saved() {
    let (mut f, folder) = worked_to_done();
    let head = git(&folder, &["rev-parse", "HEAD"]);

    f.workspace
        .tidy_storage(chrono::Utc::now() + chrono::Duration::days(8))
        .unwrap();

    assert!(!folder.exists());
    let branch = format!("ticketd/{}", f.ticket.to_lowercase());
    let project = f.temp.path().join("project");
    assert_eq!(git(&project, &["rev-parse", &branch]), head);
}

#[test]
fn a_closed_tickets_folder_with_work_nobody_saved_stays() {
    let (mut f, folder) = worked_to_done();
    std::fs::write(folder.join("later"), "not saved\n").unwrap();

    f.workspace
        .tidy_storage(chrono::Utc::now() + chrono::Duration::days(8))
        .unwrap();

    assert!(folder.join("later").exists());
}

#[test]
fn a_restored_workspace_starts_a_ticket_in_a_folder_of_its_own() {
    let (mut f, folder) = worked_to_done();
    let project = f.temp.path().join("project");
    let branch = format!("ticketd/{}", f.ticket.to_lowercase());
    let head = git(&folder, &["rev-parse", "HEAD"]);
    let step = f.step.clone();
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                project_status: Some(step),
                ..Default::default()
            },
        )
        .unwrap();
    let backup = f.temp.path().join("backup.sqlite3");
    f.workspace.backup(&backup).unwrap();
    // The first Workspace and its folder are still there, as for a copy.
    let restored = f.temp.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    f.workspace = Workspace::open(&restored).unwrap();

    let request = f.request();
    let StepStarted::Runs { run, .. } = f.workspace.start_step("again", &request).unwrap() else {
        panic!("a run starts");
    };
    let RunAction::RunAgent(start) = f.begin(&run) else {
        panic!("the Agent is to be run");
    };

    let own = PathBuf::from(f.workspace.chat(&start.chat_id).unwrap().execution_folder);
    assert_ne!(own, folder);
    assert_eq!(
        git(&own, &["rev-parse", "--abbrev-ref", "HEAD"]),
        format!("{branch}-2")
    );
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&project, &["rev-parse", &branch]), head);
}
