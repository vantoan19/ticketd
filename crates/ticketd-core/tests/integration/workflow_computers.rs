//! One ticket on two computers that sync: what each hears of the other's Agent, who
//! stops, and that nobody starts while the person has not chosen which move counts.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use std::collections::BTreeMap;

use ticketd_core::sync::{SyncChoice, SyncResolution};
use ticketd_core::{
    ChatObservation, ChatTurnState, Reason, RunAction, Standing, StartStep, Status, StepOutcome,
    StepStarted, SyncKind, TicketTagColor, Workspace,
};

use crate::support::sync_desks::Devices;
use crate::workflow_starts::{EVERYDAY, Steps, move_to, setup, steps};

const LATER: &str = "2999-01-01T00:00:00.000Z";
const A: usize = 0;
const B: usize = 1;

/// Studio and Desk with the same steps, both switched on, and one ticket both know.
struct Pair {
    devices: Devices,
    at: Steps,
    /// A step of nobody, whose one way leads to Folio's.
    waiting: String,
    ticket: String,
    turns: usize,
}

impl Pair {
    fn new() -> Self {
        let mut devices = Devices::new(&["Studio", "Desk"]);
        let at = steps(&mut devices.workspaces[A], "read");
        let ticket = devices.workspaces[A]
            .create_ticket("Fix the cache")
            .unwrap()
            .reference;
        let waiting = waiting_step(&mut devices.workspaces[A], &at.fix);
        devices.sync(A);
        devices.sync(B);
        devices.workspaces[B]
            .switch_steps(&[at.fix.clone(), at.check.clone()], true)
            .unwrap();
        Self {
            devices,
            at,
            waiting,
            ticket,
            turns: 0,
        }
    }

    fn move_on(&mut self, device: usize, step: &str) {
        move_to(&mut self.devices.workspaces[device], &self.ticket, step);
    }

    /// What the runner of this computer takes up.
    fn take(&mut self, device: usize) -> Vec<String> {
        let workspace = &mut self.devices.workspaces[device];
        workspace.queue_step_arrivals().unwrap();
        workspace
            .start_automation_runs_at(2, Some(LATER))
            .unwrap()
            .into_iter()
            .map(|run| run.id)
            .collect()
    }

    /// Opens the Chat of a run that was taken up, and begins its first turn.
    fn open(&mut self, device: usize, run: &str) {
        let workspace = &mut self.devices.workspaces[device];
        let begun = workspace.advance_automation_run(run, None).unwrap();
        let RunAction::RunAgent(start) = begun else {
            panic!("the Agent is to be run, got {begun:?}");
        };
        self.turns += 1;
        workspace
            .record_chat_observations(
                &start.chat_id,
                vec![ChatObservation::TurnStarted {
                    harness: None,
                    native_session_id: None,
                    turn_id: format!("turn-{}", self.turns),
                    native_turn_id: None,
                    origin: None,
                }],
            )
            .unwrap();
    }

    /// An Agent at work on the ticket on this computer.
    fn work(&mut self, device: usize) {
        let runs = self.take(device);
        assert_eq!(runs.len(), 1, "one run is ready");
        self.open(device, &runs[0]);
    }

    /// Ends what should end, and returns how many Agents were stopped.
    fn settle(&mut self, device: usize) -> usize {
        self.devices.workspaces[device]
            .settle_step_runs(Some(LATER))
            .unwrap()
            .len()
    }

    fn standing(&self, device: usize) -> Standing {
        self.devices.workspaces[device]
            .step_states(std::slice::from_ref(&self.ticket))
            .unwrap()
            .remove(0)
            .standing
    }

    fn request(&self, device: usize) -> StartStep {
        let visit = self.devices.workspaces[device]
            .show_ticket(&self.ticket)
            .unwrap()
            .place
            .unwrap()
            .visit
            .unwrap()
            .id;
        StartStep {
            reference: self.ticket.clone(),
            visit,
            agent: None,
        }
    }

    fn step(&self, device: usize) -> String {
        self.devices.workspaces[device]
            .show_ticket(&self.ticket)
            .unwrap()
            .place
            .unwrap()
            .step
            .id
    }

    /// Studio syncs its move first, so Desk is the one that is asked.
    fn sync_both(&mut self) {
        self.devices.sync(A);
        self.devices.sync(B);
    }

    fn choose(&mut self, device: usize, choice: &SyncChoice) {
        choose(&mut self.devices.workspaces[device], choice);
    }
}

fn waiting_step(workspace: &mut Workspace, on: &str) -> String {
    let id = workspace
        .add_workspace_status("Waiting", Status::Todo, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Waiting")
        .unwrap()
        .id
        .unwrap();
    setup(
        workspace,
        "waiting",
        serde_json::json!([{"kind": "save_step", "workflow": EVERYDAY, "id": id, "entries": {
            "who": {"kind": "nobody"},
            "outcomes": [{"id": "00000000-0000-4000-9000-000000000009", "name": "Ready",
                "to": {"kind": "step", "id": on}}]
        }}]),
    );
    id
}

/// A blocker of the ticket, both known to both computers.
fn blocker(pair: &mut Pair) -> String {
    let blocker = pair.devices.workspaces[A]
        .create_ticket("The export")
        .unwrap()
        .reference;
    pair.sync_both();
    blocker
}

#[test]
fn a_blocker_reopened_on_another_computer_brings_the_ticket_back() {
    let mut pair = Pair::new();
    let (waiting, done) = (pair.waiting.clone(), pair.at.done.clone());
    let blocker = blocker(&mut pair);
    let ticket = pair.ticket.clone();
    move_to(&mut pair.devices.workspaces[A], &blocker, &done);
    pair.devices.workspaces[A]
        .add_dependency(&blocker, &ticket, None)
        .unwrap();
    pair.sync_both();

    // Desk opens the blocker again. Studio, not having heard, waits and goes on.
    let backlog = pair.at.backlog.clone();
    move_to(&mut pair.devices.workspaces[B], &blocker, &backlog);
    move_to(&mut pair.devices.workspaces[A], &blocker, &backlog);
    pair.move_on(A, &waiting);
    move_to(&mut pair.devices.workspaces[A], &blocker, &done);
    assert_eq!(pair.step(A), pair.at.fix);
    pair.sync_both();
    pair.devices.workspaces[B].queue_step_arrivals().unwrap();

    assert_eq!(pair.step(B), waiting);
}

#[test]
fn a_blocker_that_arrives_by_sync_is_asked_about() {
    let mut pair = Pair::new();
    let (waiting, done) = (pair.waiting.clone(), pair.at.done.clone());
    let blocker = blocker(&mut pair);
    let ticket = pair.ticket.clone();
    pair.move_on(A, &waiting);
    pair.sync_both();

    // Desk links the blocker; Studio closes it without knowing what it blocks.
    pair.devices.workspaces[B]
        .add_dependency(&blocker, &ticket, None)
        .unwrap();
    move_to(&mut pair.devices.workspaces[A], &blocker, &done);
    assert_eq!(pair.step(A), waiting);
    pair.devices.sync(B);
    pair.devices.sync(A);
    pair.devices.workspaces[A].queue_step_arrivals().unwrap();

    assert_eq!(pair.step(A), pair.at.fix);
}

/// Settles every ticket in review the same way.
fn choose(workspace: &mut Workspace, choice: &SyncChoice) {
    for conflict in workspace.sync_conflicts().unwrap() {
        if conflict.kind != SyncKind::Ticket {
            continue;
        }
        let resolutions: Vec<_> = conflict
            .fields
            .iter()
            .map(|field| SyncResolution {
                field: field.field.clone(),
                choice: choice.clone(),
                detected_at: field.detected_at.clone(),
            })
            .collect();
        workspace
            .resolve_sync_conflict(SyncKind::Ticket, &conflict.id, &resolutions)
            .unwrap();
    }
}

fn waits(reason: Reason) -> Standing {
    Standing::Waits { reason }
}

#[test]
fn a_ticket_moved_to_two_steps_starts_nobody_until_you_choose_your_own_move() {
    let mut pair = Pair::new();
    let (fix, check) = (pair.at.fix.clone(), pair.at.check.clone());
    pair.move_on(A, &fix);
    pair.move_on(B, &check);
    pair.devices.workspaces[B].queue_step_arrivals().unwrap();
    pair.sync_both();

    assert_eq!(pair.standing(B), waits(Reason::MovedTwice));
    assert!(pair.take(B).is_empty());
    let request = pair.request(B);
    let refused = pair.devices.workspaces[B]
        .start_step("start", &request)
        .unwrap_err();
    assert!(refused.to_string().contains("moved on two computers"));
    pair.devices.sync(A);
    assert!(pair.take(A).is_empty(), "sync starts nobody");

    pair.choose(B, &SyncChoice::Local);

    assert_eq!(pair.step(B), check);
    assert_eq!(pair.take(B).len(), 1);
}

#[test]
fn choosing_the_other_move_starts_its_agent_where_you_chose() {
    let mut pair = Pair::new();
    let (fix, check) = (pair.at.fix.clone(), pair.at.check.clone());
    pair.move_on(A, &fix);
    pair.move_on(B, &check);
    pair.devices.workspaces[B].queue_step_arrivals().unwrap();
    pair.sync_both();

    pair.choose(B, &SyncChoice::Remote);

    assert_eq!(pair.step(B), fix);
    pair.settle(B);
    let taken = pair.take(B);
    assert_eq!(taken.len(), 1, "the chosen step's Agent starts here");
    pair.open(B, &taken[0]);
    assert!(matches!(pair.standing(B), Standing::Working { .. }));
    let state = pair.devices.workspaces[B]
        .step_states(std::slice::from_ref(&pair.ticket))
        .unwrap()
        .remove(0);
    assert_eq!(state.agent.as_deref(), Some(pair.at.folio.as_str()));
}

#[test]
fn with_an_agent_on_each_side_one_stops_and_you_choose_which_move_counts() {
    let mut pair = Pair::new();
    let (fix, check) = (pair.at.fix.clone(), pair.at.check.clone());
    pair.move_on(A, &fix);
    pair.work(A);
    pair.move_on(B, &check);
    pair.work(B);
    pair.sync_both();

    // Desk is asked, and its Agent works on.
    assert_eq!(pair.settle(B), 0);
    assert!(matches!(pair.standing(B), Standing::Working { .. }));
    // Studio hears Desk's move as any other one, so its Agent stops there.
    pair.devices.sync(A);
    assert_eq!(pair.settle(A), 1);

    pair.choose(B, &SyncChoice::Remote);
    assert_eq!(pair.settle(B), 1, "Desk's Agent stops");
    assert!(pair.take(B).is_empty(), "Studio already started this visit");
}

#[test]
fn a_ticket_moved_to_one_step_twice_keeps_the_agent_of_the_first_to_sync() {
    let mut pair = Pair::new();
    let fix = pair.at.fix.clone();
    pair.move_on(A, &fix);
    pair.work(A);
    pair.move_on(B, &fix);
    pair.work(B);
    pair.sync_both();

    assert!(
        pair.devices.workspaces[B]
            .sync_conflicts()
            .unwrap()
            .is_empty()
    );
    assert_eq!(pair.settle(B), 1);
    assert!(matches!(
        pair.standing(B),
        Standing::WorkingElsewhere { ref computer, .. } if computer == "Studio"
    ));
    pair.devices.sync(A);
    assert_eq!(pair.settle(A), 0);
    assert!(matches!(pair.standing(A), Standing::Working { .. }));
}

#[test]
fn a_start_on_another_computer_stops_the_agent_that_had_the_ticket() {
    let mut pair = Pair::new();
    let fix = pair.at.fix.clone();
    pair.move_on(A, &fix);
    pair.work(A);
    pair.sync_both();
    assert!(matches!(
        pair.standing(B),
        Standing::WorkingElsewhere { no_news: false, .. }
    ));

    let request = pair.request(B);
    let started = pair.devices.workspaces[B]
        .start_step("start", &request)
        .unwrap();
    let StepStarted::Runs { run, .. } = started else {
        panic!("a run starts, got {started:?}");
    };
    assert_eq!(pair.take(B), vec![run.clone()]);
    pair.open(B, &run);
    assert_eq!(pair.settle(B), 0);
    pair.devices.sync(B);
    pair.devices.sync(A);

    assert_eq!(pair.settle(A), 1);
    assert!(matches!(
        pair.standing(A),
        Standing::WorkingElsewhere { ref computer, .. } if computer == "Desk"
    ));
}

#[test]
fn a_computer_that_goes_quiet_for_the_agents_time_limit_is_named() {
    let mut pair = Pair::new();
    let fix = pair.at.fix.clone();
    pair.move_on(A, &fix);
    pair.work(A);
    pair.sync_both();
    // Desk heard of it hours ago, and of nothing since.
    rusqlite::Connection::open(pair.devices.desks.directory.path().join("Desk"))
        .unwrap()
        .execute(
            "UPDATE record_origins
                SET created_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-3 hours')",
            [],
        )
        .unwrap();

    assert!(matches!(
        pair.standing(B),
        Standing::WorkingElsewhere { no_news: true, ref computer, .. } if computer == "Studio"
    ));
}

#[test]
fn two_computers_that_both_started_one_visit_keep_the_first_agent() {
    let mut pair = Pair::new();
    let fix = pair.at.fix.clone();
    pair.move_on(A, &fix);
    pair.sync_both();
    // As after a source moved the ticket on both: Desk has the same visit as a move
    // of its own, and has not heard of Studio's start.
    rusqlite::Connection::open(pair.devices.desks.directory.path().join("Desk"))
        .unwrap()
        .execute(
            "UPDATE workspace_events SET actor = 'sync' WHERE actor = 'workspace_sync'",
            [],
        )
        .unwrap();
    pair.work(A);
    pair.work(B);
    pair.sync_both();
    pair.devices.sync(A);

    assert_eq!(pair.settle(A), 0);
    assert_eq!(pair.settle(B), 1);
}

/// A xorshift generator: the same seed tells the same story everywhere.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }
}

/// An Agent at work: where, its run, its Chat and the turn it is in.
struct Working {
    device: usize,
    run: String,
    ticket: String,
    chat: String,
    turn: usize,
}

const TICKETS: usize = 3;
const LENGTH: usize = 30;

struct Story {
    pair: Pair,
    dice: Dice,
    tickets: Vec<String>,
    working: Vec<Working>,
    told: Vec<String>,
    requests: usize,
    started: usize,
}

impl Story {
    fn new(seed: u64) -> Self {
        let mut pair = Pair::new();
        let mut tickets = vec![pair.ticket.clone()];
        while tickets.len() < TICKETS {
            let ticket = pair.devices.workspaces[A].create_ticket("Another").unwrap();
            tickets.push(ticket.reference);
        }
        pair.sync_both();
        Self {
            pair,
            dice: Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            tickets,
            working: Vec::new(),
            told: vec![format!("seed {seed}")],
            requests: 0,
            started: 0,
        }
    }

    fn running(&self, device: usize, ticket: &str) -> Vec<String> {
        self.pair.devices.workspaces[device]
            .ticket_automation_runs(ticket)
            .unwrap()
            .into_iter()
            .filter(|run| run.status == ticketd_core::AutomationRunStatus::Running)
            .map(|run| run.id)
            .collect()
    }

    fn take(&mut self, device: usize) {
        let contested: Vec<String> = self.pair.devices.workspaces[device]
            .sync_conflicts()
            .unwrap()
            .into_iter()
            .filter(|conflict| {
                conflict.fields.iter().any(|field| {
                    ["status", "project_status", "status_visit"].contains(&field.field.as_str())
                })
            })
            .filter_map(|conflict| conflict.reference)
            .collect();
        let workspace = &mut self.pair.devices.workspaces[device];
        workspace.queue_step_arrivals().unwrap();
        let taken = workspace.start_automation_runs_at(2, Some(LATER)).unwrap();
        for run in taken {
            let ticket = run.ticket.as_ref().unwrap().reference.clone();
            let workspace = &mut self.pair.devices.workspaces[device];
            let begun = workspace.advance_automation_run(&run.id, None).unwrap();
            let RunAction::RunAgent(start) = begun else {
                continue;
            };
            self.told.push(format!("{device}: starts on {ticket}"));
            // A start you press is refused while contested, so every one here is not.
            assert!(
                !contested.contains(&ticket),
                "started before you chose: {:#?}",
                self.told
            );
            self.pair.turns += 1;
            workspace
                .record_chat_observations(
                    &start.chat_id,
                    vec![ChatObservation::TurnStarted {
                        harness: None,
                        native_session_id: None,
                        turn_id: format!("turn-{}", self.pair.turns),
                        native_turn_id: None,
                        origin: None,
                    }],
                )
                .unwrap();
            self.started += 1;
            self.working.push(Working {
                device,
                run: run.id,
                ticket,
                chat: start.chat_id,
                turn: self.pair.turns,
            });
        }
    }

    fn end_turn(&mut self, work: &Working) {
        self.pair.devices.workspaces[work.device]
            .record_chat_observations(
                &work.chat,
                vec![ChatObservation::TurnEnded {
                    turn_id: format!("turn-{}", work.turn),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                }],
            )
            .unwrap();
    }

    /// One Agent gives a result, which may be refused, and its turn ends.
    fn answer(&mut self) {
        if self.working.is_empty() {
            return;
        }
        let at = self.dice.roll(self.working.len());
        let work = self.working.remove(at);
        let outcome = ["Fixed", "Passed", "Changes requested"][self.dice.roll(3)];
        let name = &self.pair.devices.names[work.device];
        let path = self.pair.devices.desks.directory.path().join(name);
        let mut agent = Workspace::open(path).unwrap();
        agent.act_for_chat_call(&work.chat, None).unwrap();
        let given = agent.finish_workflow_work(&work.ticket, outcome, "Tried it.", None);
        self.told.push(format!(
            "{}: {} says {outcome}: {}",
            work.device,
            work.ticket,
            given.is_ok()
        ));
        self.end_turn(&work);
        // Without a result it is asked once more, and here says nothing again.
        let workspace = &mut self.pair.devices.workspaces[work.device];
        let next = workspace.advance_automation_run(&work.run, Some(StepOutcome::Completed));
        if matches!(next, Ok(RunAction::RunAgent(_))) {
            workspace.stop_automation_run(&work.run).unwrap();
        }
    }

    fn sync(&mut self, device: usize) {
        self.told.push(format!("{device}: sync"));
        self.pair.devices.sync(device);
    }

    /// Ends what should end, and checks that no computer has two Agents on a ticket.
    fn check(&mut self) {
        for device in [A, B] {
            self.pair.settle(device);
        }
        for work in std::mem::take(&mut self.working) {
            if self.running(work.device, &work.ticket).contains(&work.run) {
                self.working.push(work);
            } else {
                self.end_turn(&work);
            }
        }
        for device in [A, B] {
            for ticket in &self.tickets {
                assert!(
                    self.running(device, ticket).len() <= 1,
                    "two Agents on {ticket}: {:#?}",
                    self.told
                );
            }
        }
    }

    /// Both computers hear everything, and the person chooses what is left to choose.
    fn converge(&mut self) {
        for round in 0..6 {
            self.sync(A);
            self.sync(B);
            let choice = match self.dice.roll(2) {
                0 => SyncChoice::Local,
                _ => SyncChoice::Remote,
            };
            let device = round % 2;
            choose(&mut self.pair.devices.workspaces[device], &choice);
            // What sync brought can let a waiting ticket go on, or bring it back.
            for device in [A, B] {
                self.pair.devices.workspaces[device]
                    .queue_step_arrivals()
                    .unwrap();
            }
            self.check();
        }
    }

    fn act(&mut self) {
        let device = self.dice.roll(2);
        let ticket = self.tickets[self.dice.roll(TICKETS)].clone();
        match self.dice.roll(14) {
            12 => {
                // One ticket waits for another, or no longer does. A loop is refused.
                let other = self.tickets[self.dice.roll(TICKETS)].clone();
                let workspace = &mut self.pair.devices.workspaces[device];
                let added = self.dice.roll(3) > 0;
                let done = match added {
                    true => workspace.add_dependency(&other, &ticket, None).is_ok(),
                    false => workspace.remove_dependency(&other, &ticket, None).is_ok(),
                };
                self.told
                    .push(format!("{device}: {other} blocks {ticket}: {added} {done}"));
            }
            0..=3 | 13 => {
                let at = &self.pair.at;
                let waiting = &self.pair.waiting;
                let to = [&at.backlog, &at.fix, &at.fix, &at.check, &at.done, waiting];
                let to = to[self.dice.roll(to.len())].clone();
                self.told.push(format!("{device}: move {ticket}"));
                move_to(&mut self.pair.devices.workspaces[device], &ticket, &to);
            }
            4..=5 => self.take(device),
            6..=7 => self.answer(),
            8 => {
                // You start one after both computers have heard everything.
                self.converge();
                // One whose start is in line, if there is one: yours takes over.
                let ticket = self.pair.devices.workspaces[device]
                    .step_states(&self.tickets)
                    .unwrap()
                    .into_iter()
                    .find(|state| matches!(state.standing, Standing::InLine { .. }))
                    .map_or(ticket, |state| state.reference);
                let shown = self.pair.devices.workspaces[device]
                    .show_ticket(&ticket)
                    .unwrap();
                let Some(visit) = shown.place.and_then(|place| place.visit) else {
                    return;
                };
                self.requests += 1;
                let started = self.pair.devices.workspaces[device].start_step(
                    &format!("by-hand-{}", self.requests),
                    &StartStep {
                        reference: ticket.clone(),
                        visit: visit.id,
                        agent: None,
                    },
                );
                self.told
                    .push(format!("{device}: start {ticket}: {}", started.is_ok()));
                self.take(device);
                self.converge();
            }
            _ => self.sync(device),
        }
    }
}

/// Runs the stories of one share of the seeds. Four tests, so that they run at once.
fn stories(seeds: std::ops::RangeInclusive<u64>) {
    let count = seeds.clone().count();
    let mut started = BTreeMap::new();
    for seed in seeds {
        let mut story = Story::new(seed);
        for _ in 0..LENGTH {
            story.act();
            story.check();
        }
        story.converge();
        for ticket in &story.tickets {
            let at_work: usize = [A, B]
                .iter()
                .map(|device| story.running(*device, ticket).len())
                .sum();
            assert!(
                at_work <= 1,
                "Agents on both computers for {ticket}: {:#?}",
                story.told
            );
        }
        for workspace in &story.pair.devices.workspaces {
            assert!(
                workspace.sync_conflicts().unwrap().is_empty(),
                "left to choose: {:#?}",
                story.told
            );
        }
        started.insert(seed, story.started);
    }
    // Stories in which nobody ever starts would prove nothing.
    assert!(started.values().sum::<usize>() > count, "{started:?}");
}

// In parts, so that none comes near the five minutes a test may take on Windows.
macro_rules! random_stories_keep_the_rules {
    ($($name:ident: $seeds:expr,)*) => {
        mod random_stories_on_two_computers_keep_the_rules {
            $(#[test]
            fn $name() {
                super::stories($seeds);
            })*
        }
    };
}

random_stories_keep_the_rules! {
    seeds_from_1: 1..=25,
    seeds_from_26: 26..=50,
    seeds_from_51: 51..=75,
    seeds_from_76: 76..=100,
    seeds_from_101: 101..=125,
    seeds_from_126: 126..=150,
    seeds_from_151: 151..=175,
    seeds_from_176: 176..=200,
}
