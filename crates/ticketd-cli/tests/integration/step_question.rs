//! An Agent's question on a ticket: asked with the executable, answered by the person as
//! the app does it, and handed back to the Chat that asked.

// Setup that fails fails the test.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;
use std::process::{Command, Output};

use tempfile::TempDir;
use ticketd_core::{
    AgentStart, AutomationAgentSettings, CHAT_ID_VARIABLE, ChatItem, ChatLink, ChatLinkKind,
    ChatObservation, ChatSessionOrigin, ChatTurnState, NewChat, ReviewHandoff, RunAction, Standing,
    StartStep, StartedBy, Status, StepOutcome, StepStarted, TakeWorkflowOutcome, TicketPatch,
    TicketTagColor, Workspace, WriteRequest, WriteResult,
};

const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";
const QUESTION: &str = "Which browser does it happen in?";
const ANSWER: &str = "Firefox only.";

struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    ticket: String,
    agent: String,
}

impl Fixture {
    /// A ticket at "Fix it", a step of the Agent Folio, which may also ask.
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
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
        let step = status("Fix it", Status::InProgress);
        let done = status("Fixed", Status::Done);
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
                "who": {"kind": "agent", "agent": agent, "starts": "by_hand", "access": "read"},
                "outcomes": [
                    {"id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38", "name": "Passed",
                     "to": {"kind": "step", "id": done}},
                    {"id": "7f0d1c7e-9a53-4d0e-9a35-0b7f7a3a1c11", "name": "Missing info",
                     "to": {"kind": "needs_info"}}
                ]
            }
        }]}))
        .unwrap();
        workspace.change_setup("agent-step", &request).unwrap();
        let ticket = workspace.create_ticket("Fix the cache").unwrap().reference;
        workspace
            .change_ticket(
                &ticket,
                TicketPatch {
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
        }
    }

    fn visit(&self) -> String {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        ticket.place.unwrap().visit.unwrap().id
    }

    fn step(&self) -> String {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        ticket.place.unwrap().step.name
    }

    /// The turn and the session that the host records for a Chat at work.
    fn working(&mut self, chat: &str, turn: &str) {
        self.workspace
            .record_chat_observations(
                chat,
                vec![
                    ChatObservation::SessionIdentified {
                        native_session_id: format!("session-{chat}"),
                        origin: ChatSessionOrigin::New,
                        harness: None,
                        turns: Vec::new(),
                    },
                    ChatObservation::TurnStarted {
                        turn_id: turn.into(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                ],
            )
            .unwrap();
    }

    /// Presses Start and takes the run up as the runner does.
    fn start(&mut self, request: &str) -> (String, AgentStart) {
        let started = self
            .workspace
            .start_step(
                request,
                &StartStep {
                    reference: self.ticket.clone(),
                    visit: self.visit(),
                    agent: None,
                },
            )
            .unwrap();
        let StepStarted::Runs { run, .. } = started else {
            panic!("a run starts, got {started:?}");
        };
        // The five seconds of Undo.
        std::thread::sleep(std::time::Duration::from_millis(5100));
        self.workspace.start_automation_runs(2).unwrap();
        match self.workspace.advance_automation_run(&run, None).unwrap() {
            RunAction::RunAgent(start) => (run, start),
            other => panic!("the Agent is to be run, got {other:?}"),
        }
    }

    fn agent(&self, chat: &str, run: Option<&str>, arguments: &[&str]) -> Output {
        let database: PathBuf = self.temp.path().join("workspace.sqlite3");
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(arguments)
            .current_dir(self.temp.path())
            .env("TICKETD_TEST_WORKSPACE", database)
            .env(CHAT_ID_VARIABLE, chat)
            .env_remove("TICKETD_AUTOMATION_RUN_ID")
            .env_remove("ANTIGRAVITY_SOURCE_METADATA")
            .env_remove("CODEX_TOOL_CALL_ID");
        if let Some(run) = run {
            command.env("TICKETD_AUTOMATION_RUN_ID", run);
        }
        command.output().unwrap()
    }

    fn finish(&self, chat: &str, run: Option<&str>, outcome: &str, brief: &str) -> Output {
        self.agent(
            chat,
            run,
            &[
                "work",
                "finish",
                &self.ticket,
                "--outcome",
                outcome,
                "--brief",
                brief,
            ],
        )
    }

    /// The person's answer, and what the app does with it.
    fn answer(&mut self, request: &str) -> Option<ReviewHandoff> {
        let place = self
            .workspace
            .show_ticket(&self.ticket)
            .unwrap()
            .place
            .unwrap();
        let decided = self
            .workspace
            .write(
                Some(request),
                WriteRequest::DecideStep {
                    reference: self.ticket.clone(),
                    decision: TakeWorkflowOutcome {
                        visit: Some(place.visit.unwrap().id),
                        outcome: None,
                        words: Some(ANSWER.into()),
                        basis: place.decision_basis,
                    },
                    duplicate: None,
                },
            )
            .unwrap();
        let WriteResult::WorkflowDecision(decided) = decided else {
            panic!("a decision, got {decided:?}");
        };
        decided.hands_off_review().then(|| {
            self.workspace
                .queue_review_handoff(&self.ticket, request)
                .unwrap()
        })
    }

    fn question(&self) -> Option<(Option<String>, Option<String>)> {
        let attention = self.workspace.inbox_attention().unwrap();
        attention
            .needs_info
            .into_iter()
            .find(|row| row.reference == self.ticket)
            .map(|row| (row.question, row.asked_by))
    }
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_agent_waits_at_needs_info_only_with_a_question() {
    let mut f = Fixture::new();
    let (run, start) = f.start("start");
    f.working(&start.chat_id, "turn");
    let database = f.temp.path().join("workspace.sqlite3");
    // Another Agent, outside the step's Chat, and without words.
    let bare = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args([
            "change",
            &f.ticket,
            "--outcome",
            "Missing info",
            "--agent",
            "Iris",
        ])
        .env("TICKETD_TEST_WORKSPACE", &database)
        .env_remove(CHAT_ID_VARIABLE)
        .env_remove("TICKETD_AUTOMATION_RUN_ID")
        .output()
        .unwrap();
    assert_eq!(bare.status.code(), Some(1));
    let error = String::from_utf8_lossy(&bare.stderr);
    assert!(error.contains("question"), "{error}");
    assert_eq!(f.step(), "Fix it");

    succeeded(&f.finish(&start.chat_id, Some(&run), "Missing info", QUESTION));

    assert_eq!(f.step(), "Needs info");
    assert_eq!(
        f.question(),
        Some((Some(QUESTION.into()), Some("Folio".into())))
    );
}

#[test]
fn an_answer_goes_back_to_the_step_and_the_next_start_goes_on_in_the_same_chat() {
    let mut f = Fixture::new();
    let (run, start) = f.start("start");
    f.working(&start.chat_id, "turn");
    succeeded(&f.finish(&start.chat_id, Some(&run), "Missing info", QUESTION));
    f.workspace
        .advance_automation_run(&run, Some(StepOutcome::Completed))
        .unwrap();
    f.workspace
        .record_chat_observations(
            &start.chat_id,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();

    let handed = f.answer("answer");

    // The words come with the next start, never a second time as a message.
    assert!(
        matches!(handed, Some(ReviewHandoff::Unavailable { .. })),
        "{handed:?}"
    );
    assert_eq!(f.step(), "Fix it");
    assert_eq!(f.question(), None);
    let state = f
        .workspace
        .step_states(std::slice::from_ref(&f.ticket))
        .unwrap()
        .remove(0);
    assert_eq!(state.agent.as_deref(), Some(f.agent.as_str()));
    assert_eq!(state.chat_id.as_ref(), Some(&start.chat_id));
    assert!(matches!(state.standing, Standing::Waits { .. }));

    let (_, again) = f.start("start-again");
    assert_eq!(again.chat_id, start.chat_id);
    let StartedBy::Step { message } = &again.started_by else {
        panic!("a step starts it");
    };
    assert!(message.contains(ANSWER), "{message}");
}

#[test]
fn an_answer_reaches_the_chat_the_person_drives_and_its_agent_can_finish() {
    let mut f = Fixture::new();
    let chat = f
        .workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: f.temp.path().display().to_string(),
                folder_managed: false,
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: f.workspace.show_ticket(&f.ticket).unwrap().id,
                }],
            },
        )
        .unwrap();
    let ticket = f.workspace.show_ticket(&f.ticket).unwrap();
    let visit = f.visit();
    f.workspace
        .begin_ticket_start_with_visit("begin", &chat.id, &ticket.id, &f.agent, Some(&visit))
        .unwrap();
    f.working(&chat.id, "turn");
    succeeded(&f.finish(&chat.id, None, "Missing info", QUESTION));

    let handed = f.answer("answer");

    assert_eq!(
        handed,
        Some(ReviewHandoff::Queued {
            chat_id: chat.id.clone()
        })
    );
    let history = f.workspace.chat_history(&chat.id, i64::MAX, 50).unwrap();
    assert!(
        history.items.iter().any(|item| matches!(
            item,
            ChatItem::Message(message) if message.text.contains("was answered")
        )),
        "{history:?}"
    );
    succeeded(&f.finish(&chat.id, None, "Passed", "Fixed it for Firefox."));
    assert_eq!(f.step(), "Fixed");
}
