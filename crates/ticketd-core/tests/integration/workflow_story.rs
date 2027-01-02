//! Random stories of Agents that start by themselves: one computer, a person who moves,
//! switches, starts, stops, blocks and trashes, and Agents that give a result, forget to,
//! or die with ticketd. The rules of the model are checked after every step, and at the
//! end nothing that is ready stays in line.
//!
//! The seeds are fixed. A failing story prints its seed and what happened in it.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use std::collections::BTreeSet;

use tempfile::TempDir;
use ticketd_core::{
    AutomationRunStatus, Behind, ChatObservation, ChatTurnState, RunAction, Standing, StartStep,
    StepOutcome, StepStarted, Workspace,
};

use crate::workflow_starts::{Steps, move_to, steps};

const LATER: &str = "2999-01-01T00:00:00.000Z";
const LENGTH: usize = 40;
const TICKETS: usize = 4;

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

/// An Agent at work: its run, its Chat and the turn it is in.
struct Working {
    run: String,
    ticket: String,
    chat: String,
    turn: usize,
}

struct Story {
    temp: TempDir,
    workspace: Workspace,
    at: Steps,
    dice: Dice,
    tickets: Vec<String>,
    trashed: BTreeSet<String>,
    on: BTreeSet<String>,
    by_hand: BTreeSet<String>,
    working: Vec<Working>,
    turns: usize,
    requests: usize,
    told: Vec<String>,
    started_by_itself: usize,
}

impl Story {
    fn new(seed: u64) -> Self {
        let temp = TempDir::new().unwrap();
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
        let at = steps(&mut workspace, "read");
        let on = BTreeSet::from([at.fix.clone(), at.check.clone()]);
        Self {
            temp,
            workspace,
            at,
            dice: Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            tickets: Vec::new(),
            trashed: BTreeSet::new(),
            on,
            by_hand: BTreeSet::new(),
            working: Vec::new(),
            turns: 0,
            requests: 0,
            told: Vec::new(),
            started_by_itself: 0,
        }
    }

    fn create(&mut self) {
        if self.tickets.len() < TICKETS {
            let ticket = self.workspace.create_ticket("A ticket").unwrap().reference;
            self.told.push(format!("create {ticket}"));
            self.tickets.push(ticket);
        }
    }

    fn ticket(&mut self) -> String {
        let at = self.dice.roll(self.tickets.len());
        self.tickets[at].clone()
    }

    fn turn(&mut self, chat: &str) -> usize {
        self.turns += 1;
        self.workspace
            .record_chat_observations(
                chat,
                vec![ChatObservation::TurnStarted {
                    harness: None,
                    native_session_id: None,
                    turn_id: format!("turn-{}", self.turns),
                    native_turn_id: None,
                    origin: None,
                }],
            )
            .unwrap();
        self.turns
    }

    fn end_turn(&mut self, chat: &str, turn: usize) {
        self.workspace
            .record_chat_observations(
                chat,
                vec![ChatObservation::TurnEnded {
                    turn_id: format!("turn-{turn}"),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                }],
            )
            .unwrap();
    }

    fn running(&self, ticket: &str) -> Vec<String> {
        self.workspace
            .ticket_automation_runs(ticket)
            .unwrap()
            .into_iter()
            .filter(|run| run.status == AutomationRunStatus::Running)
            .map(|run| run.id)
            .collect()
    }

    /// The runner takes what is ready and starts each Agent.
    fn take(&mut self) -> usize {
        let taken = self
            .workspace
            .start_automation_runs_at(2, Some(LATER))
            .unwrap();
        for run in &taken {
            let ticket = run.ticket.as_ref().unwrap().reference.clone();
            self.told.push(format!("take {ticket}"));
            assert!(
                !self.trashed.contains(&ticket),
                "in Trash: {:#?}",
                self.told
            );
            let begun = self
                .workspace
                .advance_automation_run(&run.id, None)
                .unwrap();
            if let RunAction::RunAgent(start) = begun {
                // Only a step that is switched on here starts by itself.
                if !self.by_hand.contains(&run.id) {
                    let place = self.workspace.show_ticket(&ticket).unwrap().place;
                    assert!(
                        place.is_some_and(|place| self.on.contains(&place.step.id)),
                        "started where it is off: {:#?}",
                        self.told
                    );
                    self.started_by_itself += 1;
                }
                let turn = self.turn(&start.chat_id);
                self.working.push(Working {
                    run: run.id.clone(),
                    ticket,
                    chat: start.chat_id,
                    turn,
                });
            }
        }
        taken.len()
    }

    /// An Agent's turn ends: with a result, or without one.
    fn answer(&mut self, gives: bool) {
        if self.working.is_empty() {
            return;
        }
        let at = self.dice.roll(self.working.len());
        let work = self.working.remove(at);
        if gives {
            let outcomes: &[&str] = &["Fixed", "Passed", "Changes requested"];
            let outcome = outcomes[self.dice.roll(outcomes.len())];
            let path = self.temp.path().join("workspace.sqlite3");
            let mut agent = Workspace::open(path).unwrap();
            agent.act_for_chat_call(&work.chat, None).unwrap();
            // A result that is not this step's, or too late, is refused.
            let given = agent.finish_workflow_work(&work.ticket, outcome, "Tried it.", None);
            self.told
                .push(format!("{} says {outcome}: {}", work.ticket, given.is_ok()));
        } else {
            self.told.push(format!("{} says nothing", work.ticket));
        }
        self.end_turn(&work.chat, work.turn);
        let next = self
            .workspace
            .advance_automation_run(&work.run, Some(StepOutcome::Completed));
        // Without a result it is asked once more, in the same Chat.
        if let Ok(RunAction::RunAgent(start)) = next {
            let turn = self.turn(&start.chat_id);
            self.working.push(Working {
                turn,
                chat: start.chat_id,
                ..work
            });
        }
    }

    /// The Agents whose runs ended under them stop, as the Chat host has them do.
    fn stop_the_ended(&mut self) {
        for work in std::mem::take(&mut self.working) {
            if self.running(&work.ticket).contains(&work.run) {
                self.working.push(work);
            } else {
                self.end_turn(&work.chat, work.turn);
            }
        }
    }

    fn act(&mut self) {
        match self.dice.roll(14) {
            0 => self.create(),
            1..=3 => {
                let ticket = self.ticket();
                let to = [&self.at.backlog, &self.at.fix, &self.at.fix, &self.at.check];
                let to = to[self.dice.roll(to.len())].clone();
                self.told.push(format!("move {ticket}"));
                // A move may be refused, as one into a check by who did the work.
                if !self.trashed.contains(&ticket) {
                    move_to(&mut self.workspace, &ticket, &to);
                }
            }
            4 => {
                let step = match self.dice.roll(2) {
                    0 => self.at.fix.clone(),
                    _ => self.at.check.clone(),
                };
                let on = !self.on.remove(&step);
                if on {
                    self.on.insert(step.clone());
                }
                self.told.push(format!("switch {on}"));
                self.workspace
                    .switch_steps(std::slice::from_ref(&step), on)
                    .unwrap();
            }
            5 => {
                let ticket = self.ticket();
                let place = self.workspace.show_ticket(&ticket).unwrap().place;
                let Some(visit) = place.and_then(|place| place.visit) else {
                    return;
                };
                self.requests += 1;
                let started = self.workspace.start_step(
                    &format!("by-hand-{}", self.requests),
                    &StartStep {
                        reference: ticket.clone(),
                        visit: visit.id,
                        agent: None,
                    },
                );
                self.told
                    .push(format!("start {ticket}: {}", started.is_ok()));
                if let Ok(StepStarted::Runs { run, .. }) = started {
                    self.by_hand.insert(run);
                }
            }
            6 => {
                if let Some(work) = self.working.first() {
                    let run = work.run.clone();
                    self.told.push(format!("stop {}", work.ticket));
                    let _ = self.workspace.stop_automation_run(&run);
                }
            }
            7 | 8 => {
                self.workspace.queue_step_arrivals().unwrap();
                self.take();
            }
            9 | 10 => self.answer(true),
            11 => self.answer(false),
            12 => {
                let ticket = self.ticket();
                let trash = !self.trashed.remove(&ticket);
                if trash {
                    self.trashed.insert(ticket.clone());
                }
                self.told.push(format!("trash {ticket}: {trash}"));
                self.workspace.set_trashed(&ticket, trash, None).unwrap();
            }
            _ => match self.dice.roll(3) {
                0 => {
                    self.told.push("ticketd dies".into());
                    self.workspace
                        .end_running_automation_runs(&[], "ticketd was closed.")
                        .unwrap();
                }
                1 => {
                    let (blocker, held) = (self.ticket(), self.ticket());
                    let added = self.workspace.add_dependency(&blocker, &held, None);
                    self.told
                        .push(format!("{blocker} blocks {held}: {}", added.is_ok()));
                }
                _ => {
                    let (blocker, held) = (self.ticket(), self.ticket());
                    let _ = self.workspace.remove_dependency(&blocker, &held, None);
                }
            },
        }
    }

    fn check(&mut self) {
        self.workspace.settle_step_runs(Some(LATER)).unwrap();
        self.stop_the_ended();
        for ticket in &self.tickets {
            let running = self.running(ticket);
            assert!(
                running.len() <= 1,
                "two Agents on {ticket}: {:#?}",
                self.told
            );
        }
        let automatic = self
            .tickets
            .iter()
            .flat_map(|ticket| self.running(ticket))
            .filter(|run| !self.by_hand.contains(run))
            .count();
        assert!(automatic <= 2, "more than two at once: {:#?}", self.told);
    }

    /// Everybody answers and the runner goes on, until nothing more is taken.
    fn settle(&mut self) {
        for _ in 0..80 {
            self.workspace.queue_step_arrivals().unwrap();
            let taken = self.take();
            self.check();
            if taken == 0 && self.working.is_empty() {
                break;
            }
            self.answer(true);
            self.check();
        }
        assert!(self.working.is_empty(), "it never ends: {:#?}", self.told);
        let states = self.workspace.step_states(&self.tickets).unwrap();
        for state in states {
            if let Standing::InLine { behind, .. } = &state.standing {
                assert_eq!(*behind, Behind::Blockers, "left in line: {:#?}", self.told);
            }
        }
    }
}

fn stories(seeds: std::ops::RangeInclusive<u64>) {
    let count = seeds.clone().count();
    let mut started = 0;
    for seed in seeds {
        let mut story = Story::new(seed);
        story.told.push(format!("seed {seed}"));
        story.create();
        story.create();
        for _ in 0..LENGTH {
            story.act();
            story.check();
        }
        story.settle();
        started += story.started_by_itself;
    }
    // Stories in which nobody ever starts would prove nothing.
    assert!(started > count, "{started}");
}

// In parts, so that none comes near the five minutes a test may take on Windows.
macro_rules! random_stories_keep_the_rules {
    ($($name:ident: $seeds:expr,)*) => {
        mod random_stories_keep_the_rules {
            $(#[test]
            fn $name() {
                super::stories($seeds);
            })*
        }
    };
}

random_stories_keep_the_rules! {
    seeds_from_1: 1..=15,
    seeds_from_16: 16..=30,
    seeds_from_31: 31..=45,
    seeds_from_46: 46..=60,
}
