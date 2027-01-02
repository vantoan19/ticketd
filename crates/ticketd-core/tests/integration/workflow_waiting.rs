//! A step of nobody: its ticket waits for its blockers, goes on when the last one is
//! Done, and comes back when one opens again.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use std::path::PathBuf;

use tempfile::TempDir;
use ticketd_core::{
    AgentStart, ChatObservation, EvidenceInput, EvidenceKind, Reason, RunAction, Standing,
    StartStep, StartedBy, Status, StepStarted, TicketPatch, TicketTagColor, Workspace,
};

use crate::support::sync_desks::Devices;
use crate::support::worktree_git::git;

const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";
const LATER: &str = "2999-01-01T00:00:00.000Z";
const UNBLOCKED: &str = "00000000-0000-4000-9000-000000000011";
const FOUND: &str = "00000000-0000-4000-9000-000000000012";

struct Steps {
    /// Pip tests, by hand or by itself.
    test: String,
    /// Nobody: waits for the blockers.
    waiting: String,
    /// Pip tests again, by itself.
    retest: String,
    backlog: String,
}

fn steps(workspace: &mut Workspace, starts: &str) -> Steps {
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
    let backlog = status("Backlog", Status::Todo);
    let test = status("Testing", Status::InProgress);
    let waiting = status("Waiting for fix", Status::InProgress);
    let retest = status("Retesting", Status::InProgress);
    let done = status("Shipped", Status::Done);
    let pip = workspace
        .create_automation_agent(ticketd_core::AutomationAgentSettings {
            name: "Pip".into(),
            ..Default::default()
        })
        .unwrap()
        .id;
    let to = |id: &str| serde_json::json!({"kind": "step", "id": id});
    let agent = serde_json::json!(
        {"kind": "agent", "agent": pip, "starts": starts, "access": "check"}
    );
    let changes = serde_json::from_value(serde_json::json!({ "changes": [
        {"kind": "save_step", "workflow": EVERYDAY, "id": test, "entries": {
            "who": agent,
            "outcomes": [{"id": FOUND, "name": "Bug found", "to": to(&waiting)}]
        }},
        {"kind": "save_step", "workflow": EVERYDAY, "id": waiting, "entries": {
            "who": {"kind": "nobody"},
            "outcomes": [{"id": UNBLOCKED, "name": "Fixed", "to": to(&retest)}]
        }},
        {"kind": "save_step", "workflow": EVERYDAY, "id": retest, "entries": {
            "who": agent,
            "outcomes": [
                {"id": UNBLOCKED, "name": "Passed", "to": to(&done)},
                {"id": FOUND, "name": "Bug found", "to": to(&waiting)}
            ]
        }}
    ]}))
    .unwrap();
    workspace.change_setup("steps", &changes).unwrap();
    Steps {
        test,
        waiting,
        retest,
        backlog,
    }
}

fn move_to(workspace: &mut Workspace, ticket: &str, step: &str) {
    set(
        workspace,
        ticket,
        TicketPatch {
            project_status: Some(step.to_owned()),
            ..Default::default()
        },
    );
}

fn close(workspace: &mut Workspace, ticket: &str, status: Status) {
    set(
        workspace,
        ticket,
        TicketPatch {
            status: Some(status),
            ..Default::default()
        },
    );
}

fn set(workspace: &mut Workspace, ticket: &str, patch: TicketPatch) {
    workspace.change_ticket(ticket, patch).unwrap();
}

fn at(workspace: &Workspace, ticket: &str) -> String {
    // A status with nothing set up has no place in a workflow.
    workspace
        .show_ticket(ticket)
        .unwrap()
        .project_status
        .unwrap()
        .id
}

fn standing(workspace: &Workspace, ticket: &str) -> Standing {
    workspace
        .step_states(&[ticket.to_owned()])
        .unwrap()
        .remove(0)
        .standing
}

fn waits(reason: Reason) -> Standing {
    Standing::Waits { reason }
}

/// A test ticket and the bugs that block it.
struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    at: Steps,
    test: String,
    bugs: Vec<String>,
}

impl Fixture {
    fn new(bugs: usize) -> Self {
        Self::with(bugs, "by_itself")
    }

    fn with(bugs: usize, starts: &str) -> Self {
        let temp = TempDir::new().unwrap();
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
        let at = steps(&mut workspace, starts);
        let test = workspace
            .create_ticket("Check the export")
            .unwrap()
            .reference;
        let bugs = (0..bugs)
            .map(|number| {
                let bug = workspace
                    .create_ticket(&format!("Fix {number}"))
                    .unwrap()
                    .reference;
                workspace.add_dependency(&bug, &test, None).unwrap();
                bug
            })
            .collect();
        Self {
            temp,
            workspace,
            at,
            test,
            bugs,
        }
    }

    fn wait(&mut self) {
        let waiting = self.at.waiting.clone();
        move_to(&mut self.workspace, &self.test, &waiting);
        self.workspace.queue_step_arrivals().unwrap();
    }

    fn close(&mut self, bug: usize, status: Status) {
        close(&mut self.workspace, &self.bugs[bug], status);
    }

    fn at(&self) -> String {
        at(&self.workspace, &self.test)
    }

    fn standing(&self) -> Standing {
        standing(&self.workspace, &self.test)
    }

    /// Reads the moves and takes up the one run that is ready.
    fn begin(&mut self) -> AgentStart {
        assert_eq!(self.workspace.queue_step_arrivals().unwrap(), 1);
        let run = self
            .workspace
            .start_automation_runs_at(2, Some(LATER))
            .unwrap()
            .remove(0)
            .id;
        self.run(&run)
    }

    fn run(&mut self, run: &str) -> AgentStart {
        let begun = self.workspace.advance_automation_run(run, None).unwrap();
        let RunAction::RunAgent(start) = begun else {
            panic!("the Agent is to be run, got {begun:?}");
        };
        self.workspace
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
        start
    }

    fn as_agent(&self, start: &AgentStart) -> Workspace {
        let mut workspace = Workspace::open(self.temp.path().join("workspace.sqlite3")).unwrap();
        workspace.act_for_chat_call(&start.chat_id, None).unwrap();
        workspace
    }
}

fn message(start: &AgentStart) -> &str {
    let StartedBy::Step { message } = &start.started_by else {
        panic!("a step starts it");
    };
    message
}

#[test]
fn a_waiting_ticket_goes_on_when_its_last_blocker_is_done_and_the_agent_starts() {
    let mut f = Fixture::new(2);
    f.wait();
    assert_eq!(f.standing(), Standing::Open);

    f.close(0, Status::Done);
    assert_eq!(f.at(), f.at.waiting);
    f.close(1, Status::Done);
    assert_eq!(f.at(), f.at.retest);

    let start = f.begin();
    let words = format!(
        "{} and {} are done, so this check goes on.",
        f.bugs[0], f.bugs[1]
    );
    assert!(message(&start).contains(&words), "{}", message(&start));
}

#[test]
fn a_canceled_or_duplicate_blocker_still_blocks_and_the_ticket_says_so() {
    let mut f = Fixture::new(2);
    f.wait();
    f.close(0, Status::Canceled);
    f.close(1, Status::Done);
    assert_eq!(f.at(), f.at.waiting);
    assert_eq!(
        f.standing(),
        waits(Reason::BlockerEnded {
            tickets: vec![f.bugs[0].clone()]
        })
    );
    f.workspace
        .remove_dependency(&f.bugs[0], &f.test, None)
        .unwrap();
    // The other was Done before: it is yours now.
    assert_eq!(f.at(), f.at.waiting);
    assert_eq!(f.standing(), waits(Reason::NothingBlocks));
}

#[test]
fn your_own_move_there_waits_for_you() {
    let mut f = Fixture::new(1);
    f.close(0, Status::Done);
    f.wait();
    assert_eq!(f.at(), f.at.waiting);
    assert_eq!(f.standing(), waits(Reason::NothingBlocks));

    let lone = f.workspace.create_ticket("Alone").unwrap().reference;
    move_to(&mut f.workspace, &lone, &f.at.waiting);
    assert_eq!(standing(&f.workspace, &lone), waits(Reason::NothingBlocks));
}

#[test]
fn a_reopened_blocker_brings_the_ticket_back_and_stops_its_agent() {
    let mut f = Fixture::new(1);
    f.wait();
    f.close(0, Status::Done);
    let start = f.begin();

    f.close(0, Status::Todo);
    assert_eq!(f.at(), f.at.waiting);
    assert_eq!(
        f.workspace.settle_step_runs(Some(LATER)).unwrap(),
        [start.chat_id]
    );

    // Closed again, it goes on again and the Agent starts for this new visit.
    f.close(0, Status::Done);
    assert_eq!(f.at(), f.at.retest);
    assert_eq!(f.workspace.queue_step_arrivals().unwrap(), 1);
}

#[test]
fn a_ticket_that_moved_further_stays_when_a_blocker_opens_again() {
    let mut f = Fixture::new(1);
    f.wait();
    f.close(0, Status::Done);
    move_to(&mut f.workspace, &f.test, &f.at.backlog);
    f.close(0, Status::Todo);
    assert_eq!(f.at(), f.at.backlog);
}

#[test]
fn an_agent_cannot_send_a_ticket_to_wait_without_an_open_blocker() {
    let mut f = Fixture::new(0);
    let test = f.at.test.clone();
    move_to(&mut f.workspace, &f.test, &test);
    let start = f.begin();

    let refused = f
        .as_agent(&start)
        .finish_workflow_work(&f.test, "Bug found", "One row too many.", None)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("no open ticket blocks it"), "{refused}");
    assert_eq!(f.at(), f.at.test);

    let bug = f.workspace.create_ticket("Split rows").unwrap().reference;
    f.workspace.add_dependency(&bug, &f.test, None).unwrap();
    f.as_agent(&start)
        .finish_workflow_work(&f.test, "Bug found", "One row too many.", None)
        .unwrap();
    assert_eq!(f.at(), f.at.waiting);

    // An Agent that only names itself is held to the same.
    let other = f.workspace.create_ticket("Other").unwrap().reference;
    let refused = f
        .workspace
        .change_ticket(
            &other,
            TicketPatch {
                project_status: Some(f.at.waiting.clone()),
                editing_agent: Some("Claude Code".into()),
                ..Default::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(refused.contains("add-dependency"), "{refused}");
}

#[test]
fn the_work_of_the_blockers_is_in_the_folder_of_the_ticket_that_goes_on() {
    let mut f = Fixture::with(1, "by_hand");
    let source = f.temp.path().join("project");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-b", "main"]);
    git(&source, &["config", "user.name", "Fixture"]);
    git(&source, &["config", "user.email", "fixture@example.test"]);
    git(&source, &["config", "commit.gpgSign", "false"]);
    git(&source, &["commit", "--allow-empty", "-m", "Project base"]);
    let project = f
        .workspace
        .create_project("Project", source.to_str().unwrap())
        .unwrap()
        .id;
    for ticket in [&f.test, &f.bugs[0]] {
        set(
            &mut f.workspace,
            ticket,
            TicketPatch {
                project_id: Some(Some(project.clone())),
                ..Default::default()
            },
        );
    }
    git(&source, &["checkout", "-b", "fix"]);
    std::fs::write(source.join("fix.txt"), "fixed").unwrap();
    git(&source, &["add", "fix.txt"]);
    git(&source, &["commit", "-m", "The fix"]);
    let sha = git(&source, &["rev-parse", "HEAD"]);
    git(&source, &["checkout", "main"]);
    f.workspace
        .add_evidence(
            &f.bugs[0],
            EvidenceInput {
                kind: EvidenceKind::Commit,
                name: "Fix".into(),
                value: sha.trim().into(),
                editing_agent: None,
            },
        )
        .unwrap();
    f.wait();
    f.close(0, Status::Done);

    let visit = f
        .workspace
        .show_ticket(&f.test)
        .unwrap()
        .place
        .unwrap()
        .visit
        .unwrap()
        .id;
    let started = f
        .workspace
        .start_step(
            "retest",
            &StartStep {
                reference: f.test.clone(),
                visit,
                agent: None,
            },
        )
        .unwrap();
    let StepStarted::Runs { run, .. } = started else {
        panic!("a run starts, got {started:?}");
    };
    f.workspace
        .start_automation_runs_at(2, Some(LATER))
        .unwrap();
    let start = f.run(&run);
    let folder = PathBuf::from(f.workspace.chat(&start.chat_id).unwrap().execution_folder);
    assert!(folder.join("fix.txt").exists());
}

#[test]
fn the_computer_that_closed_the_blocker_moves_a_ticket_that_waited_elsewhere() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let at = steps(&mut devices.workspaces[0], "by_hand");
    let studio = &mut devices.workspaces[0];
    let test = studio.create_ticket("Check the export").unwrap().reference;
    let bug = studio.create_ticket("Split rows").unwrap().reference;
    studio.add_dependency(&bug, &test, None).unwrap();
    studio.queue_step_arrivals().unwrap();
    devices.sync(0);
    devices.sync(1);

    // Desk puts the test to waiting; Studio, not having heard, closes the bug later.
    move_to(&mut devices.workspaces[1], &test, &at.waiting);
    close(&mut devices.workspaces[0], &bug, Status::Done);
    devices.sync(1);
    devices.sync(0);
    devices.sync(1);

    devices.workspaces[1].queue_step_arrivals().unwrap();
    assert_eq!(self::at(&devices.workspaces[1], &test), at.waiting);
    devices.workspaces[0].queue_step_arrivals().unwrap();
    assert_eq!(self::at(&devices.workspaces[0], &test), at.retest);
}
