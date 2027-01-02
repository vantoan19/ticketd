//! Agents that start by themselves: every start, every "never" and every limit. The
//! runner is scripted: it reads the moves, takes what is ready and gives each result as
//! the Agent's Chat does.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use tempfile::TempDir;
use ticketd_core::{
    AgentStart, AutomationAgentSettings, AutomationRunScope, AutomationRunStatus, Behind, ChatLink,
    ChatLinkKind, ChatObservation, ChatTurnState, NewChat, Reason, RunAction, Standing, StartStep,
    Status, StepOutcome, StepStarted, TicketPatch, TicketTagColor, Workspace,
};

use crate::support::sync_desks::Devices;
use crate::support::worktree_git::git;

pub(crate) const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";
const LATER: &str = "2999-01-01T00:00:00.000Z";
const FIXED: &str = "00000000-0000-4000-9000-000000000001";
const PASSED: &str = "00000000-0000-4000-9000-000000000002";
const CHANGES: &str = "00000000-0000-4000-9000-000000000003";

/// The steps of one Workspace: Folio fixes, Iris checks, both by themselves.
#[derive(Clone)]
pub(crate) struct Steps {
    pub(crate) folio: String,
    pub(crate) iris: String,
    pub(crate) backlog: String,
    pub(crate) fix: String,
    pub(crate) check: String,
    pub(crate) done: String,
}

pub(crate) fn steps(workspace: &mut Workspace, access: &str) -> Steps {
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
    let fix = status("Fix it", Status::InProgress);
    let check = status("Check it", Status::InReview);
    let done = status("Shipped", Status::Done);
    let mut agent = |name: &str| {
        workspace
            .create_automation_agent(AutomationAgentSettings {
                name: name.into(),
                ..Default::default()
            })
            .unwrap()
            .id
    };
    let (folio, iris) = (agent("Folio"), agent("Iris"));
    let steps = Steps {
        folio,
        iris,
        backlog,
        fix,
        check,
        done,
    };
    let to = |id: &str| serde_json::json!({"kind": "step", "id": id});
    setup(
        workspace,
        "steps",
        serde_json::json!([
            {"kind": "save_step", "workflow": EVERYDAY, "id": steps.fix, "entries": {
                "who": owner(&steps.folio, access),
                "outcomes": [{"id": FIXED, "name": "Fixed", "to": to(&steps.check)}]
            }},
            {"kind": "save_step", "workflow": EVERYDAY, "id": steps.check, "entries": {
                "who": owner(&steps.iris, "read"),
                "outcomes": [
                    {"id": PASSED, "name": "Passed", "to": to(&steps.done)},
                    {"id": CHANGES, "name": "Changes requested", "to": to(&steps.fix)}
                ]
            }}
        ]),
    );
    steps
}

fn owner(agent: &str, access: &str) -> serde_json::Value {
    serde_json::json!({"kind": "agent", "agent": agent, "starts": "by_itself", "access": access})
}

pub(crate) fn setup(workspace: &mut Workspace, request: &str, changes: serde_json::Value) {
    let request_body = serde_json::from_value(serde_json::json!({ "changes": changes })).unwrap();
    let answer = workspace.change_setup(request, &request_body).unwrap();
    assert!(
        matches!(answer, ticketd_core::SetupAnswer::Applied(_)),
        "{request} was not applied"
    );
}

pub(crate) fn move_to(workspace: &mut Workspace, ticket: &str, step: &str) {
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

fn behind(behind: Behind) -> Standing {
    Standing::InLine {
        behind,
        holders: Vec::new(),
    }
}

struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    at: Steps,
    turns: u32,
}

impl Fixture {
    fn new() -> Self {
        Self::with("read")
    }

    fn with(access: &str) -> Self {
        let temp = TempDir::new().unwrap();
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
        let at = steps(&mut workspace, access);
        Self {
            temp,
            workspace,
            at,
            turns: 0,
        }
    }

    fn ticket(&mut self) -> String {
        self.workspace
            .create_ticket("Fix the cache")
            .unwrap()
            .reference
    }

    /// A ticket that has just reached Folio's step, and been read by the runner.
    fn arrived(&mut self) -> String {
        let ticket = self.ticket();
        move_to(&mut self.workspace, &ticket, &self.at.fix.clone());
        self.workspace.queue_step_arrivals().unwrap();
        ticket
    }

    fn queue(&mut self) -> usize {
        self.workspace.queue_step_arrivals().unwrap()
    }

    /// What the runner takes up once the five seconds are over.
    fn take(&mut self) -> Vec<String> {
        self.workspace
            .start_automation_runs_at(2, Some(LATER))
            .unwrap()
            .into_iter()
            .map(|run| run.id)
            .collect()
    }

    fn standing(&self, ticket: &str) -> Standing {
        standing(&self.workspace, ticket)
    }

    fn runs(&self, ticket: &str) -> usize {
        self.workspace.ticket_automation_runs(ticket).unwrap().len()
    }

    fn begin(&mut self, run: &str) -> AgentStart {
        let begun = self.workspace.advance_automation_run(run, None).unwrap();
        let RunAction::RunAgent(start) = begun else {
            panic!("the Agent is to be run, got {begun:?}");
        };
        self.turns += 1;
        self.observe(
            &start.chat_id,
            ChatObservation::TurnStarted {
                harness: None,
                native_session_id: None,
                turn_id: format!("turn-{}", self.turns),
                native_turn_id: None,
                origin: None,
            },
        );
        start
    }

    fn observe(&mut self, chat: &str, observation: ChatObservation) {
        self.workspace
            .record_chat_observations(chat, vec![observation])
            .unwrap();
    }

    fn as_agent(&self, start: &AgentStart) -> Workspace {
        let path = self.temp.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(path).unwrap();
        workspace.act_for_chat_call(&start.chat_id, None).unwrap();
        workspace
    }

    /// Takes the run up, gives its result from its Chat and ends its turn.
    fn work(&mut self, ticket: &str, run: &str, outcome: &str) -> AgentStart {
        let start = self.begin(run);
        self.as_agent(&start)
            .finish_workflow_work(ticket, outcome, "Tried it.", None)
            .unwrap();
        self.workspace
            .advance_automation_run(run, Some(StepOutcome::Completed))
            .unwrap();
        self.end_turn(&start);
        start
    }

    /// Ends the turn of the Agent that was begun last.
    fn end_turn(&mut self, start: &AgentStart) {
        self.observe(
            &start.chat_id,
            ChatObservation::TurnEnded {
                turn_id: format!("turn-{}", self.turns),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            },
        );
    }

    /// Reads the moves and takes up the one run that is ready.
    fn next(&mut self) -> String {
        self.queue();
        let mut taken = self.take();
        assert_eq!(taken.len(), 1, "one run is ready");
        taken.remove(0)
    }

    fn start_by_hand(&mut self, ticket: &str, request: &str) -> String {
        let visit = self
            .workspace
            .show_ticket(ticket)
            .unwrap()
            .place
            .unwrap()
            .visit
            .unwrap()
            .id;
        let start = StartStep {
            reference: ticket.to_owned(),
            visit,
            agent: None,
        };
        match self.workspace.start_step(request, &start).unwrap() {
            StepStarted::Runs { run, .. } => run,
            other => panic!("a run starts, got {other:?}"),
        }
    }
}

#[test]
fn a_step_is_off_on_a_new_computer_until_switched_on_there() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let at = steps(&mut devices.workspaces[0], "read");
    devices.sync(0);
    devices.sync(1);

    let desk = &mut devices.workspaces[1];
    let ticket = desk.create_ticket("Fix the cache").unwrap().reference;
    move_to(desk, &ticket, &at.fix);
    assert_eq!(desk.queue_step_arrivals().unwrap(), 1);
    assert_eq!(standing(desk, &ticket), waits(Reason::OffHere));
    assert!(
        desk.start_automation_runs_at(2, Some(LATER))
            .unwrap()
            .is_empty()
    );
    // You moved it: nothing asks for you.
    assert_eq!(desk.sidebar_counts().unwrap().runs_needing_you, 0);

    desk.switch_steps(std::slice::from_ref(&at.fix), true)
        .unwrap();
    // A ticket already there stays as it is.
    assert_eq!(desk.queue_step_arrivals().unwrap(), 0);
    move_to(desk, &ticket, &at.backlog);
    let other = desk.create_ticket("Another").unwrap().reference;
    move_to(desk, &other, &at.fix);
    desk.queue_step_arrivals().unwrap();
    assert_eq!(standing(desk, &other), behind(Behind::Undo));
}

#[test]
fn a_move_made_on_another_computer_starts_nobody_here() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let at = steps(&mut devices.workspaces[0], "read");
    let ticket = devices.workspaces[0]
        .create_ticket("Fix the cache")
        .unwrap()
        .reference;
    devices.workspaces[0].queue_step_arrivals().unwrap();
    devices.sync(0);
    devices.sync(1);
    devices.workspaces[1]
        .switch_steps(std::slice::from_ref(&at.fix), true)
        .unwrap();

    move_to(&mut devices.workspaces[0], &ticket, &at.fix);
    devices.sync(0);
    devices.sync(1);

    assert_eq!(devices.workspaces[1].queue_step_arrivals().unwrap(), 0);
    assert_eq!(devices.workspaces[0].queue_step_arrivals().unwrap(), 1);
}

#[test]
fn more_access_chosen_elsewhere_switches_the_step_off_here() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let at = steps(&mut devices.workspaces[0], "read");
    devices.sync(0);
    devices.sync(1);

    let change = |workspace: &mut Workspace, request: &str, access: &str| {
        setup(
            workspace,
            request,
            serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": at.fix,
                "entries": {"who": owner(&at.folio, access)}}]),
        );
    };
    change(&mut devices.workspaces[1], "more", "edit");
    devices.sync(1);
    devices.sync(0);

    let studio = &mut devices.workspaces[0];
    let on = |workspace: &Workspace| {
        workspace
            .step_automations()
            .unwrap()
            .into_iter()
            .find(|step| step.step_id == at.fix)
            .unwrap()
            .on
    };
    assert!(!on(studio));
    let ticket = studio.create_ticket("Fix the cache").unwrap().reference;
    move_to(studio, &ticket, &at.fix);
    studio.queue_step_arrivals().unwrap();
    assert_eq!(standing(studio, &ticket), waits(Reason::OffHere));

    // Less than this computer allowed is still allowed.
    change(&mut devices.workspaces[1], "less", "read");
    devices.sync(1);
    devices.sync(0);
    assert!(on(&devices.workspaces[0]));
}

#[test]
fn a_move_starts_the_agent_after_five_seconds_and_once() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    assert_eq!(f.standing(&ticket), behind(Behind::Undo));
    assert!(f.workspace.start_automation_runs(2).unwrap().is_empty());
    assert_eq!(f.queue(), 0);
    // ticketd was closed and opened again.
    f.workspace = Workspace::open(f.temp.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(f.queue(), 0);
    assert_eq!(f.take().len(), 1);
    assert_eq!(f.runs(&ticket), 1);
}

#[test]
fn a_new_ticket_of_a_type_starts_the_agent_of_its_first_step() {
    let mut f = Fixture::new();
    let folio = f.at.folio.clone();
    let (fixing, triage, fixed) = (
        "ec63ace3-25e6-444c-8340-d4617bf4ef65",
        "7b1de497-fd55-47fa-87e8-e29b8f0af48b",
        "f1293f00-94c7-4342-9473-de89ea34bb65",
    );
    setup(
        &mut f.workspace,
        "typed",
        serde_json::json!([
            {"kind": "save_type", "entries": {"name": "Bug"}},
            {"kind": "save_workflow", "id": fixing, "name": "Bug Fixing"},
            {"kind": "save_step", "workflow": fixing, "id": triage,
             "entries": {"name": "Triage", "kind": "Todo", "start": true,
                         "who": owner(&folio, "read")}},
            {"kind": "save_step", "workflow": fixing, "id": fixed,
             "entries": {"name": "Fixed", "kind": "Done"}},
            {"kind": "follow", "ticket_type": "Bug", "workflow": fixing}
        ]),
    );
    let ticket = f
        .workspace
        .create_ticket_with_patch(
            "Export is wrong",
            None,
            None,
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference;

    assert_eq!(f.queue(), 1);
    assert_eq!(f.standing(&ticket), behind(Behind::Undo));
}

#[test]
fn nothing_is_said_about_a_ticket_before_the_runner_has_read_its_move() {
    let mut f = Fixture::new();
    let ticket = f.ticket();
    move_to(&mut f.workspace, &ticket, &f.at.fix.clone());
    assert_eq!(f.standing(&ticket), Standing::Open);
    f.queue();
    assert_eq!(f.standing(&ticket), behind(Behind::Undo));
}

#[test]
fn a_move_made_while_ticketd_was_closed_counts_while_the_ticket_is_still_there() {
    let mut f = Fixture::new();
    let (stays, left) = (f.ticket(), f.ticket());
    let (fix, backlog) = (f.at.fix.clone(), f.at.backlog.clone());
    move_to(&mut f.workspace, &stays, &fix);
    move_to(&mut f.workspace, &left, &fix);
    // Long enough that it is no Undo of the move before it.
    std::thread::sleep(std::time::Duration::from_millis(10_100));
    move_to(&mut f.workspace, &left, &backlog);

    assert_eq!(f.queue(), 1);
    assert_eq!(f.runs(&stays), 1);
    assert_eq!(f.runs(&left), 0);
}

#[test]
fn an_undone_move_starts_nobody() {
    let mut f = Fixture::new();
    let (fix, backlog) = (f.at.fix.clone(), f.at.backlog.clone());
    // Taken back before the runner looked.
    let ticket = f.ticket();
    move_to(&mut f.workspace, &ticket, &backlog);
    move_to(&mut f.workspace, &ticket, &fix);
    move_to(&mut f.workspace, &ticket, &backlog);
    assert_eq!(f.queue(), 0);
    // Taken back while it was in line.
    move_to(&mut f.workspace, &ticket, &fix);
    f.queue();
    move_to(&mut f.workspace, &ticket, &backlog);
    f.workspace.settle_step_runs(Some(LATER)).unwrap();
    assert!(f.take().is_empty());
}

#[test]
fn taking_back_a_move_away_starts_nobody_again() {
    let mut f = Fixture::new();
    let (fix, backlog) = (f.at.fix.clone(), f.at.backlog.clone());
    let ticket = f.ticket();
    f.workspace
        .switch_steps(std::slice::from_ref(&fix), false)
        .unwrap();
    move_to(&mut f.workspace, &ticket, &fix);
    f.queue();
    f.workspace
        .switch_steps(std::slice::from_ref(&fix), true)
        .unwrap();

    move_to(&mut f.workspace, &ticket, &backlog);
    move_to(&mut f.workspace, &ticket, &fix);

    assert_eq!(f.queue(), 0);
}

#[test]
fn an_automation_and_a_change_of_settings_start_nobody() {
    let mut f = Fixture::new();
    let ticket = f.ticket();
    let mut automation = Workspace::open(f.temp.path().join("workspace.sqlite3")).unwrap();
    automation.act_for_automation().unwrap();
    move_to(&mut automation, &ticket, &f.at.fix);
    assert_eq!(f.queue(), 0);

    let other = f.ticket();
    move_to(&mut f.workspace, &other, &f.at.backlog.clone());
    f.queue();
    f.workspace
        .delete_workspace_status(&f.at.backlog, Some(&f.at.fix), None)
        .unwrap();
    assert_eq!(f.queue(), 0);
    assert_eq!(f.runs(&other), 0);
}

#[test]
fn a_ticket_in_trash_or_an_archived_project_starts_nobody() {
    let mut f = Fixture::new();
    let trashed = f.ticket();
    move_to(&mut f.workspace, &trashed, &f.at.fix.clone());
    f.workspace.set_trashed(&trashed, true, None).unwrap();
    let folder = f.temp.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let project = f
        .workspace
        .create_project("Project", folder.to_str().unwrap())
        .unwrap()
        .id;
    let archived = f
        .workspace
        .create_ticket_in_project("Fix the cache", Some(&project))
        .unwrap()
        .reference;
    move_to(&mut f.workspace, &archived, &f.at.fix.clone());
    f.workspace.set_project_archived(&project, true).unwrap();

    assert_eq!(f.queue(), 0);
    assert_eq!(f.standing(&trashed), waits(Reason::Trashed));
    assert_eq!(f.standing(&archived), waits(Reason::ProjectArchived));
}

#[test]
fn open_blockers_hold_the_start_in_line_and_others_pass_it() {
    let mut f = Fixture::new();
    let blocker = f.ticket();
    let held = f.ticket();
    f.workspace.add_dependency(&blocker, &held, None).unwrap();
    move_to(&mut f.workspace, &held, &f.at.fix.clone());
    let free = f.arrived();

    assert_eq!(f.take().len(), 1);
    assert_eq!(f.standing(&held), behind(Behind::Blockers));
    assert!(matches!(f.standing(&free), Standing::Working { .. }));

    move_to(&mut f.workspace, &blocker, &f.at.done.clone());
    assert_eq!(f.take().len(), 1);
}

#[test]
fn you_can_start_one_that_is_in_line() {
    let mut f = Fixture::new();
    let blocker = f.ticket();
    let held = f.ticket();
    f.workspace.add_dependency(&blocker, &held, None).unwrap();
    move_to(&mut f.workspace, &held, &f.at.fix.clone());
    f.queue();
    f.arrived();
    f.arrived();
    assert_eq!(f.take().len(), 2);
    assert_eq!(f.standing(&held), behind(Behind::Blockers));

    let run = f.start_by_hand(&held, "now");
    assert_eq!(f.take(), vec![run.clone()]);
    assert_eq!(f.start_by_hand(&held, "now"), run);

    // The one that stood in line says what became of it.
    let replaced = f.workspace.ticket_automation_runs(&held).unwrap();
    assert!(
        replaced
            .iter()
            .any(|run| run.reason.as_deref() == Some("You started it yourself instead.")),
        "{replaced:?}"
    );

    // The start it took over from doesn't come back.
    f.queue();
    assert!(f.take().is_empty());
    move_to(&mut f.workspace, &blocker, &f.at.done.clone());
    f.queue();
    assert!(f.take().is_empty());
}

#[test]
fn a_chat_that_works_on_the_ticket_keeps_the_agent_in_line() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let id = f.workspace.show_ticket(&ticket).unwrap().id;
    let chat = f
        .workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Mine".into()),
                harness: "claude-code".into(),
                execution_folder: f.temp.path().to_str().unwrap().into(),
                folder_managed: false,
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id,
                }],
            },
        )
        .unwrap()
        .id;
    f.observe(
        &chat,
        ChatObservation::TurnStarted {
            harness: None,
            native_session_id: None,
            turn_id: "mine".into(),
            native_turn_id: None,
            origin: None,
        },
    );

    assert!(f.take().is_empty());
    assert_eq!(
        f.standing(&ticket),
        Standing::InLine {
            behind: Behind::AgentAtWork,
            holders: vec!["Mine".into()],
        }
    );

    f.observe(
        &chat,
        ChatObservation::TurnEnded {
            turn_id: "mine".into(),
            state: ChatTurnState::Completed,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: None,
        },
    );
    assert_eq!(f.take().len(), 1);
}

#[test]
fn two_agents_work_at_once_and_one_you_start_takes_a_place_without_waiting() {
    let mut f = Fixture::new();
    let tickets = [f.arrived(), f.arrived(), f.arrived()];
    assert_eq!(f.take().len(), 2);
    // Once the five seconds are over, it says what it waits for.
    std::thread::sleep(std::time::Duration::from_millis(5100));
    let Standing::InLine {
        behind: Behind::Places,
        holders,
    } = f.standing(&tickets[2])
    else {
        panic!("it waits for a place, got {:?}", f.standing(&tickets[2]));
    };
    assert_eq!(holders.len(), 2);

    let mine = f.ticket();
    f.workspace
        .switch_steps(std::slice::from_ref(&f.at.fix), false)
        .unwrap();
    move_to(&mut f.workspace, &mine, &f.at.fix.clone());
    let run = f.start_by_hand(&mine, "mine");
    assert_eq!(f.take(), vec![run]);
}

#[test]
fn a_result_starts_the_next_agent_and_nobody_checks_their_own_work() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let run = f.take().remove(0);
    f.work(&ticket, &run, "Fixed");

    let check = f.next();
    let start = f.begin(&check);
    assert_eq!(start.agent.id, f.at.iris);

    // The same Agent put at the check of its own work is not started.
    let mut f = Fixture::new();
    let folio = f.at.folio.clone();
    setup(
        &mut f.workspace,
        "own",
        serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": f.at.check,
            "entries": {"who": owner(&folio, "read")}}]),
    );
    let ticket = f.arrived();
    let run = f.take().remove(0);
    f.work(&ticket, &run, "Fixed");
    f.queue();

    assert_eq!(f.standing(&ticket), waits(Reason::OwnWork));
    assert!(f.take().is_empty());
    assert_eq!(f.workspace.sidebar_counts().unwrap().runs_needing_you, 1);
}

#[test]
fn after_three_starts_without_you_the_ticket_waits() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    for round in 1..=3 {
        let fix = match round {
            1 => f.take().remove(0),
            _ => f.next(),
        };
        f.work(&ticket, &fix, "Fixed");
        let check = f.next();
        f.work(&ticket, &check, "Changes requested");
    }
    f.queue();

    assert_eq!(f.standing(&ticket), waits(Reason::TooOften));
    assert!(f.take().is_empty());
    assert_eq!(f.workspace.sidebar_counts().unwrap().runs_needing_you, 1);

    // You move it: counting begins again.
    let (fix, backlog) = (f.at.fix.clone(), f.at.backlog.clone());
    move_to(&mut f.workspace, &ticket, &backlog);
    std::thread::sleep(std::time::Duration::from_millis(10_100));
    move_to(&mut f.workspace, &ticket, &fix);
    f.queue();
    assert_eq!(f.standing(&ticket), behind(Behind::Undo));
}

#[test]
fn what_an_agents_agent_creates_waits_for_you() {
    let mut f = Fixture::new();
    let fix = f.at.fix.clone();
    let ticket = f.arrived();
    let run = f.take().remove(0);
    let first = f.begin(&run);
    let made = f
        .as_agent(&first)
        .create_ticket("Found on the way")
        .unwrap()
        .reference;
    move_to(&mut f.as_agent(&first), &made, &fix);
    // A ticket an Agent made starts its first Agent.
    let run = f.next();
    let second = f.begin(&run);
    let further = f
        .as_agent(&second)
        .create_ticket("Found further on")
        .unwrap()
        .reference;
    move_to(&mut f.as_agent(&second), &further, &fix);
    f.queue();

    assert_eq!(f.standing(&further), waits(Reason::MadeByAgent));
    assert_eq!(f.runs(&ticket), 1);
}

#[test]
fn switching_a_step_off_ends_what_is_in_line_and_leaves_the_work() {
    let mut f = Fixture::new();
    let working = f.arrived();
    f.take();
    let waiting = f.arrived();
    let fix = f.at.fix.clone();

    f.workspace
        .switch_steps(std::slice::from_ref(&fix), false)
        .unwrap();

    assert!(matches!(f.standing(&working), Standing::Working { .. }));
    assert_eq!(f.standing(&waiting), waits(Reason::OffHere));
    assert!(f.take().is_empty());
}

/// Makes the Backlog step one of whoever has the ticket, and moves Folio's ticket
/// there behind an open blocker, so that Folio's return is in line.
fn return_in_line(workspace: &mut Workspace, at: &Steps, ticket: &str) -> String {
    setup(
        workspace,
        "holder",
        serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": at.backlog,
            "entries": {"who": {"kind": "holder"}}}]),
    );
    let blocker = workspace.create_ticket("Blocks it").unwrap().reference;
    workspace.add_dependency(&blocker, ticket, None).unwrap();
    workspace
        .change_ticket(
            ticket,
            TicketPatch {
                assigned_agent: Some(Some(at.folio.clone())),
                project_status: Some(at.backlog.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace.queue_step_arrivals().unwrap();
    assert_eq!(standing(workspace, ticket), behind(Behind::Blockers));
    blocker
}

#[test]
fn a_switch_taken_back_ends_the_return_that_is_in_line() {
    for taken_back in ["switched off", "less access"] {
        let mut f = Fixture::with("edit");
        let ticket = f.arrived();
        let run = f.take().remove(0);
        f.work(&ticket, &run, "Fixed");
        return_in_line(&mut f.workspace, &f.at, &ticket);

        if taken_back == "less access" {
            let who = owner(&f.at.folio, "read");
            setup(
                &mut f.workspace,
                "less",
                serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": f.at.fix,
                    "entries": {"who": who}}]),
            );
        } else {
            let fix = f.at.fix.clone();
            f.workspace
                .switch_steps(std::slice::from_ref(&fix), false)
                .unwrap();
        }

        assert!(
            !matches!(f.standing(&ticket), Standing::InLine { .. }),
            "{taken_back}"
        );
    }
}

#[test]
fn a_return_never_starts_with_more_access_than_is_allowed_now() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let at = steps(&mut devices.workspaces[0], "edit");
    let studio = &mut devices.workspaces[0];
    let ticket = studio.create_ticket("Fix the cache").unwrap().reference;
    move_to(studio, &ticket, &at.fix);
    studio.queue_step_arrivals().unwrap();
    let first = studio.start_automation_runs_at(2, Some(LATER)).unwrap();
    let first = first[0].id.clone();
    studio.advance_automation_run(&first, None).unwrap();
    let failed = StepOutcome::Failed {
        reason: "It broke.".into(),
    };
    studio.advance_automation_run(&first, Some(failed)).unwrap();
    let blocker = return_in_line(studio, &at, &ticket);
    devices.sync(0);
    devices.sync(1);

    // The other computer lowers the step's access, which reaches here by sync.
    setup(
        &mut devices.workspaces[1],
        "less",
        serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": at.fix,
            "entries": {"who": owner(&at.folio, "read")}}]),
    );
    devices.sync(1);
    devices.sync(0);

    let studio = &mut devices.workspaces[0];
    move_to(studio, &blocker, &at.done);
    let taken = studio.start_automation_runs_at(2, Some(LATER)).unwrap();
    assert_eq!(taken.len(), 1, "the return is still in line");
    let next = studio.advance_automation_run(&taken[0].id, None).unwrap();
    assert_eq!(next, RunAction::Ended);
    assert!(!matches!(
        standing(studio, &ticket),
        Standing::Working { .. }
    ));
}

#[test]
fn only_the_app_switches_a_step() {
    let mut f = Fixture::new();
    let mut command = Workspace::open(f.temp.path().join("workspace.sqlite3")).unwrap();
    command.act_from_command_line().unwrap();
    assert!(
        command
            .switch_steps(std::slice::from_ref(&f.at.fix), true)
            .is_err()
    );
    assert!(
        f.workspace
            .switch_steps(std::slice::from_ref(&f.at.backlog), true)
            .is_err()
    );
}

#[test]
fn a_restored_backup_keeps_what_is_switched_on_here_and_starts_nothing() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let fix = f.at.fix.clone();
    let backup = f.temp.path().join("saved.ticketd-backup");
    f.workspace.backup(&backup).unwrap();
    f.workspace
        .switch_steps(std::slice::from_ref(&fix), false)
        .unwrap();
    let path = f.temp.path().join("workspace.sqlite3");
    drop(f.workspace);

    Workspace::restore(&path, &backup).unwrap();

    let mut restored = Workspace::open(&path).unwrap();
    assert!(
        restored
            .step_automations()
            .unwrap()
            .iter()
            .all(|step| step.step_id != fix || !step.on)
    );
    assert_eq!(restored.queue_step_arrivals().unwrap(), 0);
    assert!(
        restored
            .start_automation_runs_at(2, Some(LATER))
            .unwrap()
            .is_empty()
    );
    assert_eq!(standing(&restored, &ticket), waits(Reason::OffHere));
}

#[test]
fn a_crash_ends_the_work_and_starts_nobody_again() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let run = f.take().remove(0);
    f.begin(&run);

    f.workspace
        .end_running_automation_runs(&[], "ticketd was closed.")
        .unwrap();

    assert!(matches!(f.standing(&ticket), Standing::Stopped { .. }));
    assert_eq!(f.queue(), 0);
    assert!(f.take().is_empty());
    assert_eq!(
        f.workspace.automation_run(&run).unwrap().status,
        AutomationRunStatus::NeedsAttention
    );
}

#[test]
fn a_held_folder_keeps_the_start_in_line_and_says_who_holds_it() {
    let temp = TempDir::new().unwrap();
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    let source = temp.path().join("project");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-b", "main"]);
    git(&source, &["config", "user.name", "Fixture"]);
    git(&source, &["config", "user.email", "fixture@example.test"]);
    git(&source, &["config", "commit.gpgSign", "false"]);
    git(&source, &["commit", "--allow-empty", "-m", "Project base"]);
    let project = workspace
        .create_project("Project", source.to_str().unwrap())
        .unwrap()
        .id;
    let at = steps(&mut workspace, "edit");
    let mut f = Fixture {
        temp,
        workspace,
        at,
        turns: 0,
    };
    let ticket = f
        .workspace
        .create_ticket_in_project("Fix the cache", Some(&project))
        .unwrap()
        .reference;
    move_to(&mut f.workspace, &ticket, &f.at.fix.clone());
    let run = f.next();
    let start = f.begin(&run);
    f.workspace.stop_automation_run(&run).unwrap();
    f.end_turn(&start);
    let worktree = f.workspace.managed_worktrees().unwrap().remove(0);
    let claim = f
        .workspace
        .claim_managed_worktree_removal(worktree.id)
        .unwrap();
    let again = f.start_by_hand(&ticket, "again");
    assert_eq!(f.take(), vec![again.clone()]);

    assert_eq!(
        f.workspace.advance_automation_run(&again, None).unwrap(),
        RunAction::Ended
    );

    let Standing::InLine {
        behind: Behind::Folder,
        holders,
    } = f.standing(&ticket)
    else {
        panic!("it waits for the folder, got {:?}", f.standing(&ticket));
    };
    assert_eq!(holders.len(), 1);
    drop(claim);
    assert_eq!(f.take(), vec![again.clone()]);
    f.begin(&again);
}

#[test]
fn the_runs_of_one_step_are_listed_alone() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let listed = |step: &str| {
        f.workspace
            .automation_run_summaries(&AutomationRunScope::Step(step.to_owned()), 10, 0)
            .unwrap()
    };

    let fix = listed(&f.at.fix);
    assert_eq!(fix.len(), 1);
    assert_eq!(fix[0].ticket.as_ref().unwrap().reference, ticket);
    assert!(listed(&f.at.check).is_empty());
}

#[test]
fn an_agent_you_stopped_at_work_is_said_to_be_stopped_and_starts_again() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let run = f.take().remove(0);
    let start = f.begin(&run);
    f.workspace.stop_automation_run(&run).unwrap();
    f.end_turn(&start);

    assert_eq!(f.standing(&ticket), waits(Reason::YouStopped));
    // What ticketd writes of the Agent carries who it is, so it shows its face.
    let entries = f.workspace.activities(&ticket, 10, 0).unwrap();
    assert_eq!(entries.len(), 2, "{entries:?}");
    for entry in entries {
        let origin = entry.origin.unwrap();
        assert!(origin.agent_id.is_some(), "{}", entry.brief);
    }

    let again = f.start_by_hand(&ticket, "again");
    assert_eq!(f.take(), vec![again]);
}

#[test]
fn an_agent_stopped_before_it_started_only_waits_for_you() {
    let mut f = Fixture::new();
    let ticket = f.arrived();
    let run = f
        .workspace
        .ticket_automation_runs(&ticket)
        .unwrap()
        .remove(0)
        .id;
    f.workspace.stop_automation_run(&run).unwrap();

    assert_eq!(f.standing(&ticket), waits(Reason::YouStart));
}

#[test]
fn another_computer_shows_where_the_agent_works() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let at = steps(&mut devices.workspaces[0], "read");
    let studio = &mut devices.workspaces[0];
    let ticket = studio.create_ticket("Fix the cache").unwrap().reference;
    move_to(studio, &ticket, &at.fix);
    studio.queue_step_arrivals().unwrap();
    let run = studio
        .start_automation_runs_at(2, Some(LATER))
        .unwrap()
        .remove(0)
        .id;
    studio.advance_automation_run(&run, None).unwrap();
    devices.sync(0);
    devices.sync(1);

    let Standing::WorkingElsewhere { computer, .. } = standing(&devices.workspaces[1], &ticket)
    else {
        panic!(
            "Desk says where it works, got {:?}",
            standing(&devices.workspaces[1], &ticket)
        );
    };
    assert_eq!(computer, "Studio");

    devices.workspaces[0].stop_automation_run(&run).unwrap();
    devices.sync(0);
    devices.sync(1);
    assert_eq!(
        standing(&devices.workspaces[1], &ticket),
        waits(Reason::OffHere)
    );
}

#[test]
fn the_automations_page_lists_the_same_start() {
    let mut f = Fixture::new();
    let (fix, check) = (f.at.fix.clone(), f.at.check.clone());
    let listed = f.workspace.step_automations().unwrap();
    let ids: Vec<_> = listed.iter().map(|step| step.step_id.as_str()).collect();
    assert_eq!(ids, vec![fix.as_str(), check.as_str()]);
    assert!(listed.iter().all(|step| step.on));

    f.workspace
        .switch_steps(std::slice::from_ref(&check), false)
        .unwrap();
    assert!(!f.workspace.step_automations().unwrap()[1].on);
    assert!(f.workspace.automations_need_the_runner().unwrap());
}

/// The steps with this name that start by themselves, as (Workflow, on here).
fn starts(workspace: &Workspace, name: &str) -> Vec<(String, bool)> {
    workspace
        .step_automations()
        .unwrap()
        .into_iter()
        .filter(|step| step.step == name)
        .map(|step| (step.workflow, step.on))
        .collect()
}

#[test]
fn a_copy_starts_by_itself_only_where_its_source_does() {
    let mut f = Fixture::with("edit");
    let check = f.at.check.clone();
    f.workspace.switch_steps(&[check], false).unwrap();

    setup(
        &mut f.workspace,
        "copy",
        serde_json::json!([{"kind": "save_workflow", "from": EVERYDAY, "name": "Fixing"}]),
    );

    let on = |workflow: &str, on| (workflow.to_owned(), on);
    assert_eq!(
        starts(&f.workspace, "Fix it"),
        [on("Everyday", true), on("Fixing", true)]
    );
    assert_eq!(
        starts(&f.workspace, "Check it"),
        [on("Everyday", false), on("Fixing", false)]
    );
}

#[test]
fn a_second_copy_for_a_project_keeps_nothing_of_the_first() {
    let mut f = Fixture::new();
    let (folio, fix) = (f.at.folio.clone(), f.at.fix.clone());
    let folder = f.temp.path().to_str().unwrap().to_owned();
    let project = f.workspace.create_project("Studio", &folder).unwrap().id;
    setup(
        &mut f.workspace,
        "nobody-fixes",
        serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": fix,
            "entries": {"who": {"kind": "you"}, "says": ""}}]),
    );
    setup(
        &mut f.workspace,
        "fixing",
        serde_json::json!([{"kind": "save_workflow", "from": EVERYDAY, "name": "Fixing"}]),
    );
    let found = |workspace: &Workspace, project: Option<&str>| {
        let workflows = workspace.workflow_setup().unwrap().workflows;
        workflows
            .into_iter()
            .find(|workflow| workflow.name == "Fixing" && workflow.project_id.as_deref() == project)
            .unwrap()
    };
    let shared = found(&f.workspace, None).id;
    let copy = serde_json::json!([
        {"kind": "copy_project_workflow", "project": project, "workflow": shared}
    ]);
    setup(&mut f.workspace, "first", copy.clone());
    let first = found(&f.workspace, Some(&project));
    let step = first
        .steps
        .iter()
        .find(|step| step.name == "Fix it")
        .unwrap();
    setup(
        &mut f.workspace,
        "folio-fixes-here",
        serde_json::json!([{"kind": "save_step", "workflow": first.id, "id": step.id, "entries": {
            "who": owner(&folio, "edit"), "says": "Change anything.", "about": "Folio's own."
        }}]),
    );
    assert_eq!(starts(&f.workspace, "Fix it").len(), 1);

    let mut back: ticketd_core::SetupRequest =
        serde_json::from_value(serde_json::json!({"changes": [
            {"kind": "restore_workspace_workflow", "project": project, "workflow": shared}
        ]}))
        .unwrap();
    back.basis = Some(f.workspace.preview_setup(&back).unwrap().basis);
    let taken_back = f.workspace.change_setup("back", &back).unwrap();
    assert!(matches!(taken_back, ticketd_core::SetupAnswer::Applied(_)));
    setup(&mut f.workspace, "second", copy);

    assert_eq!(found(&f.workspace, Some(&project)), first);
    assert_eq!(starts(&f.workspace, "Fix it"), []);
}

#[test]
fn less_access_for_a_step_that_is_off_keeps_it_off() {
    let mut f = Fixture::with("edit");
    let (folio, fix) = (f.at.folio.clone(), f.at.fix.clone());
    let save = |access: &str| {
        serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": fix,
            "entries": {"who": owner(&folio, access)}}])
    };
    f.workspace
        .switch_steps(std::slice::from_ref(&fix), false)
        .unwrap();
    setup(&mut f.workspace, "less", save("read"));
    assert!(!starts(&f.workspace, "Fix it")[0].1);

    // Choosing it again, as "Let it start" does, is a yes.
    setup(&mut f.workspace, "yes", save("read"));
    assert!(starts(&f.workspace, "Fix it")[0].1);
}

#[test]
fn a_board_of_100_tickets_is_one_read() {
    let mut f = Fixture::new();
    let fix = f.at.fix.clone();
    let tickets: Vec<String> = (0..100)
        .map(|_| {
            let ticket = f.ticket();
            move_to(&mut f.workspace, &ticket, &fix);
            ticket
        })
        .collect();
    f.queue();

    let started = std::time::Instant::now();
    let states = f.workspace.step_states(&tickets).unwrap();
    let took = started.elapsed();

    assert_eq!(states.len(), 100);
    println!("step_states for 100 tickets: {took:?}");
    assert!(took < std::time::Duration::from_secs(3), "{took:?}");
}

#[test]
fn a_deleted_agent_starts_nobody_and_is_named() {
    let mut f = Fixture::new();
    let folio = f.at.folio.clone();
    f.workspace.delete_automation_agent(&folio).unwrap();

    let ticket = f.arrived();

    assert_eq!(f.standing(&ticket), waits(Reason::AgentGone));
    assert!(f.take().is_empty());
}

#[test]
fn a_command_of_an_agent_holds_a_ticket_only_when_written_after_it_arrived() {
    let mut f = Fixture::new();
    let mut command = Workspace::open(f.temp.path().join("workspace.sqlite3")).unwrap();
    command.act_from_command_line().unwrap();
    let fix = f.at.fix.clone();

    // What the Agent before wrote a moment ago doesn't keep the next one waiting.
    let handed_on = f.ticket();
    command
        .add_activity(&handed_on, "Halfway.", Some("codex"))
        .unwrap();
    move_to(&mut f.workspace, &handed_on, &fix);
    f.queue();
    assert_eq!(f.take().len(), 1);

    let taken_up = f.arrived();
    std::thread::sleep(std::time::Duration::from_millis(20));
    command
        .add_activity(&taken_up, "I have this.", Some("codex"))
        .unwrap();
    assert_eq!(f.standing(&taken_up), behind(Behind::AgentAtWork));
    assert!(f.take().is_empty());
}

#[test]
fn a_move_review_names_the_agent_the_move_stops() {
    use ticketd_core::{ReviewedTicketsAnswer, ReviewedTicketsRequest, TicketDestination};

    const BUGS: &str = "00000000-0000-4000-9000-000000000010";
    let mut fixture = Fixture::new();
    let ticket = fixture.arrived();
    setup(
        &mut fixture.workspace,
        "bugs",
        serde_json::json!([
            {"kind": "save_type", "entries": {"name": "Bug"}},
            {"kind": "save_workflow", "id": BUGS, "name": "Bug Fixing"},
            {"kind": "save_step", "workflow": BUGS,
             "entries": {"name": "Triage", "kind": "Todo", "start": true}},
            {"kind": "save_step", "workflow": BUGS,
             "entries": {"name": "Reproducing", "kind": "In progress"}},
            {"kind": "save_step", "workflow": BUGS,
             "entries": {"name": "Fixed", "kind": "Done"}},
            {"kind": "follow", "ticket_type": "Bug", "workflow": BUGS}
        ]),
    );
    let request = ReviewedTicketsRequest {
        tickets: vec![ticket.clone()],
        to: TicketDestination::Type(Some("Bug".into())),
        basis: None,
        moves: Default::default(),
    };
    let stops = |fixture: &mut Fixture, id: &str| {
        let ReviewedTicketsAnswer::Asks { notes, .. } = fixture
            .workspace
            .reviewed_change_tickets(id, &request)
            .unwrap()
        else {
            panic!("a status without a match is asked about");
        };
        notes.stops
    };

    // In line is not at work.
    assert!(stops(&mut fixture, "in-line").is_empty());
    let run = fixture.take().remove(0);
    fixture.begin(&run);
    let stopped = stops(&mut fixture, "at-work");
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].agent, "Folio");
    assert_eq!(stopped[0].ticket, ticket);
}
