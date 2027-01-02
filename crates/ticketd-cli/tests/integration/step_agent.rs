//! An Agent at a step gives its result through this executable, from the Chat of its
//! run. No app runs in these tests: the turn the host would record is recorded here.

// Setup that fails fails the test.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;
use ticketd_core::{
    AgentChanges, AgentStart, AutomationAgentSettings, AutomationRunStatus, CHAT_ID_VARIABLE,
    ChatLink, ChatLinkKind, ChatObservation, ChatOwner, ChatToolState, EvidenceKind, NewChat,
    RunAction, RunsWith, StartStep, Status, StepOutcome, StepStarted, TicketPatch, TicketTagColor,
    Workspace,
};

const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";

/// A ticket of a Project with one commit, at a step of the Agent Folio: the Workspace,
/// the ticket's reference and ID, the Agent's ID and the visit.
fn at_a_step(
    access: &str,
    harness: &str,
) -> (TempDir, Workspace, String, (String, String), String) {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("project");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-b", "main"]);
    git(&source, &["config", "user.name", "Fixture"]);
    git(&source, &["config", "user.email", "fixture@example.test"]);
    git(&source, &["config", "commit.gpgSign", "false"]);
    // Windows would check the file out with other line endings than the tests write.
    git(&source, &["config", "core.autocrlf", "false"]);
    std::fs::write(source.join("cache.txt"), "stale\n").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "-m", "Project base"]);
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Project", source.to_str().unwrap())
        .unwrap()
        .id;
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
    // The way the app gives an Agent an app that cannot work alone.
    workspace
        .update_agent(
            &agent,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: harness.parse().unwrap(),
                    model: None,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let request = serde_json::from_value(serde_json::json!({ "changes": [{
        "kind": "save_step", "workflow": EVERYDAY, "id": step,
        "entries": {
            "who": {"kind": "agent", "agent": agent, "starts": "by_hand", "access": access},
            "outcomes": [{
                "id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38", "name": "Passed",
                "to": {"kind": "step", "id": done}
            }]
        }
    }]}))
    .unwrap();
    workspace.change_setup("agent-step", &request).unwrap();
    let ticket = workspace
        .create_ticket_in_project("Fix the cache", Some(&project))
        .unwrap()
        .reference;
    let moved = workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                project_status: Some(step),
                ..Default::default()
            },
        )
        .unwrap();
    let visit = moved.place.unwrap().visit.unwrap().id;
    let ids = (moved.id.clone(), agent);
    (temp, workspace, ticket, ids, visit)
}

struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    ticket: String,
    run: String,
    start: AgentStart,
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Fixture {
    /// An Agent with this access at work on a ticket of a Project with one commit.
    fn new(access: &str) -> Self {
        let (temp, mut workspace, ticket, _, visit) = at_a_step(access, "claude-code");
        let started = workspace
            .start_step(
                "start",
                &StartStep {
                    reference: ticket.clone(),
                    visit,
                    agent: None,
                },
            )
            .unwrap();
        let StepStarted::Runs { run, .. } = started else {
            panic!("a run starts, got {started:?}");
        };
        // The five seconds of Undo.
        std::thread::sleep(std::time::Duration::from_millis(5100));
        workspace.start_automation_runs(2).unwrap();
        let begun = workspace.advance_automation_run(&run, None).unwrap();
        let RunAction::RunAgent(start) = begun else {
            panic!("the Agent is to be run, got {begun:?}");
        };
        workspace
            .record_chat_observations(
                &start.chat_id,
                vec![ChatObservation::TurnStarted {
                    harness: None,
                    native_session_id: None,
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                }],
            )
            .unwrap();
        Self {
            temp,
            workspace,
            ticket,
            run,
            start,
        }
    }

    fn folder(&self) -> PathBuf {
        PathBuf::from(
            self.workspace
                .chat(&self.start.chat_id)
                .unwrap()
                .execution_folder,
        )
    }

    /// `ticketd` as the Agent of the run calls it.
    fn agent(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(arguments)
            .current_dir(self.folder())
            .env(
                "TICKETD_TEST_WORKSPACE",
                self.temp.path().join("workspace.sqlite3"),
            )
            .env(CHAT_ID_VARIABLE, &self.start.chat_id)
            .env("TICKETD_AUTOMATION_RUN_ID", &self.run)
            .env_remove("ANTIGRAVITY_SOURCE_METADATA")
            .env_remove("CODEX_TOOL_CALL_ID")
            .output()
            .unwrap()
    }

    fn finish(&self) -> Output {
        self.agent(&[
            "work",
            "finish",
            &self.ticket,
            "--outcome",
            "Passed",
            "--brief",
            "Refreshed the cache on write.",
        ])
    }

    fn step(&self) -> String {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        ticket.place.unwrap().step.name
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
fn a_result_that_names_its_agent_is_taken() {
    let f = Fixture::new("read");
    succeeded(&f.agent(&[
        "work",
        "finish",
        &f.ticket,
        "--outcome",
        "Passed",
        "--brief",
        "Looked at the cache.",
        "--agent",
        "claude-code",
    ]));
    assert_eq!(f.step(), "Fixed");
}

/// Claude Code refuses a quoted line starting with `#`, so the heading is ticketd's to write.
#[test]
fn open_checks_of_a_result_are_listed_under_their_heading() {
    let f = Fixture::new("read");
    succeeded(&f.agent(&[
        "work",
        "finish",
        &f.ticket,
        "--outcome",
        "Passed",
        "--brief",
        "Looked at the cache.",
        "--open-check",
        "Windows",
        "--open-check",
        "A full\ndisk",
    ]));
    let activities = f.workspace.activities(&f.ticket, 10, 0).unwrap();
    assert!(activities.iter().any(|activity| {
        activity.brief
            == "Looked at the cache.\n\n## Open checks\n\n- [ ] Windows\n- [ ] A full disk"
    }));
}

#[test]
fn an_editing_agents_result_commits_its_work_links_it_and_moves_the_ticket() {
    let mut f = Fixture::new("edit");
    assert_eq!(f.start.agent.settings.name, "Folio");
    let folder = f.folder();
    std::fs::write(folder.join("cache.txt"), "fresh\n").unwrap();
    let refused = f.agent(&["change", &f.ticket, "--status", "Fixed"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("work finish"));

    // The app of the Agent holds the folder while its result is given.
    let held = f.workspace.acquire_managed_worktree_use(&folder).unwrap();
    assert!(held.is_some());
    succeeded(&f.finish());
    succeeded(&f.finish());

    assert_eq!(f.step(), "Fixed");
    assert_eq!(git(&folder, &["status", "--porcelain"]), "");
    let commit = git(&folder, &["rev-parse", "HEAD"]);
    let evidence = f.workspace.evidence(&f.ticket, 10, 0).unwrap();
    assert!(
        evidence
            .iter()
            .any(|item| item.kind == EvidenceKind::Commit && item.value == commit)
    );
    assert!(
        evidence
            .iter()
            .any(|item| item.kind == EvidenceKind::Branch)
    );
    // The Project's own checkout reads the same.
    let source = f.temp.path().join("project");
    assert_eq!(git(&source, &["status", "--porcelain"]), "");
    assert_eq!(git(&source, &["log", "--format=%s"]), "Project base");
    // A result counts however the turn ends after it.
    f.workspace
        .advance_automation_run(
            &f.run,
            Some(StepOutcome::Failed {
                reason: "A tool was refused.".into(),
            }),
        )
        .unwrap();
    assert_eq!(
        f.workspace.automation_run(&f.run).unwrap().status,
        AutomationRunStatus::Completed
    );
}

#[test]
fn a_result_is_refused_while_a_checking_agent_has_changed_files() {
    let f = Fixture::new("check");
    let file = f.folder().join("cache.txt");
    std::fs::write(&file, "edited\n").unwrap();

    let refused = f.finish();

    assert_eq!(refused.status.code(), Some(1));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("may not change files"), "{error}");
    assert_eq!(f.step(), "Fix it");
    std::fs::write(&file, "stale\n").unwrap();
    succeeded(&f.finish());
    assert_eq!(f.step(), "Fixed");
}

#[test]
fn a_result_for_a_ticket_that_moved_on_is_refused() {
    let mut f = Fixture::new("read");
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                status: Some(Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();

    assert_eq!(f.finish().status.code(), Some(1));
    let ticket = f.workspace.show_ticket(&f.ticket).unwrap();
    assert_eq!(ticket.status, Status::Todo);
}

/// Every way an Agent has to the command line that could give a step more.
#[test]
fn an_agent_cannot_change_what_it_is_allowed_to_do() {
    let f = Fixture::new("read");
    let request = f.temp.path().join("request.json");
    let step = f
        .workspace
        .show_ticket(&f.ticket)
        .unwrap()
        .place
        .unwrap()
        .step
        .id;
    let handed_back = serde_json::json!({"operation": "change_setup", "request": {"changes": [{
        "kind": "save_step", "workflow": EVERYDAY, "id": step,
        "entries": {"who": {"kind": "nobody"}}
    }]}});
    std::fs::write(&request, handed_back.to_string()).unwrap();
    let backup = f.temp.path().join("copy.ticketd-backup");
    for arguments in [
        vec!["write", request.to_str().unwrap(), "--request-id", "hand"],
        vec!["template", "apply", "any.json", "--basis", "any"],
        vec!["template", "undo", "any"],
        vec!["agent", "edit", "Folio", "--instructions", "Edit anything."],
        vec!["restore-workspace", backup.to_str().unwrap()],
    ] {
        let output = f.agent(&arguments);
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
    }
    let refused = f.agent(&["write", request.to_str().unwrap(), "--request-id", "hand"]);
    let refused = String::from_utf8_lossy(&refused.stderr).into_owned();
    // `write` changes no setup for anybody; the core guards who the step names.
    assert!(refused.contains("in the app"), "{refused}");
    let error = f.agent(&["restore-workspace", backup.to_str().unwrap()]);
    let error = String::from_utf8_lossy(&error.stderr).into_owned();
    assert!(error.contains("an Agent can't restore"), "{error}");
}

/// Antigravity is driven by the person: its Chat gets the words, the ticket's folder and
/// the mode the step's access names, and its result saves what was left there.
#[test]
fn a_driven_steps_chat_works_in_the_tickets_folder_and_its_result_saves_it() {
    let (temp, mut workspace, ticket, (ticket_id, agent), visit) = at_a_step("edit", "antigravity");
    let step = workspace
        .prepare_driven_step(&ticket, &agent)
        .unwrap()
        .unwrap();
    assert_eq!(step.mode, Some("accept-edits"));
    assert!(step.worktree.is_some());
    for words in [
        "You work at \"Fix it\"",
        "You may edit files and run commands in this folder.",
        "Don't push, and leave other branches alone.",
        "ticketd work finish",
    ] {
        assert!(step.message.contains(words), "{words}: {}", step.message);
    }
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "antigravity".into(),
                execution_folder: step.folder.clone(),
                folder_managed: false,
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket_id.clone(),
                }],
            },
        )
        .unwrap();
    workspace
        .begin_ticket_start_with_visit("driven", &chat.id, &ticket_id, &agent, Some(&visit))
        .unwrap();
    workspace.record_driven_step(&chat.id, &step).unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::TurnStarted {
                    harness: None,
                    native_session_id: None,
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                },
                ChatObservation::Tool {
                    tool_id: "conv-main:call-result".into(),
                    turn_id: Some("turn".into()),
                    owner: ChatOwner::Main,
                    name: "run_command".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
            ],
        )
        .unwrap();
    let folder = PathBuf::from(&step.folder);
    std::fs::write(folder.join("cache.txt"), "fresh\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args([
            "work",
            "finish",
            &ticket,
            "--outcome",
            "Passed",
            "--brief",
            "Refreshed the cache.",
        ])
        .current_dir(&folder)
        .env(
            "TICKETD_TEST_WORKSPACE",
            temp.path().join("workspace.sqlite3"),
        )
        .env(CHAT_ID_VARIABLE, &chat.id)
        .env_remove("TICKETD_AUTOMATION_RUN_ID")
        .env_remove("CODEX_TOOL_CALL_ID")
        .env(
            "ANTIGRAVITY_SOURCE_METADATA",
            r#"{"tool":{"conversationId":"conv-main","stepIndex":1,"toolCall":{"id":"call-result","name":"run_command"}}}"#,
        )
        .output()
        .unwrap();

    succeeded(&output);
    assert_eq!(git(&folder, &["status", "--porcelain"]), "");
    let commit = git(&folder, &["rev-parse", "HEAD"]);
    let evidence = workspace.evidence(&ticket, 10, 0).unwrap();
    assert!(
        evidence
            .iter()
            .any(|item| item.kind == EvidenceKind::Commit && item.value == commit)
    );
}
