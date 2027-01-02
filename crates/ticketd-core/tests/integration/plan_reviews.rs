//! A Plan reviewed ticket by ticket or once, through the core interface.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{io::Cursor, thread::sleep, time::Duration};

use serde_json::json;
use ticketd_core::{
    AgentChanges, Error, EvidenceInput, EvidenceKind, OnceFor, PlanChangeTarget, PlanEventChange,
    PlanFeedEntry, PlanReview, PlanReviewChange, PointMet, ReportPoint, ReportProof, RunAction,
    RunEnd, RunsWith, SetupRequest, Status, StepOutcome, TicketPatch, Workspace,
    source::{
        Engine, ExternalEvent, ExternalEventKind, ExternalState, RefreshOptions, StateCategory,
    },
    sync::remote::{RemoteKey, RemoteKind, RemoteStorage},
};

use crate::support::fake_source::{FakeSource, issue};
use crate::support::sync_desks::Devices;
use crate::support::worktree_git::git;
use crate::workflow_starts::move_to;

const FLOW: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a01";
const QUEUE: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a02";
const FIX: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a03";
const CHECK: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a04";
const REVIEW: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a05";
const DONE: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a06";
const PASSED: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a07";
const FAILED: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a08";
const ACCEPT: &str = "5b1d4f0a-7a55-4c13-9a51-9d2f0c3f8a09";

struct Desk {
    directory: tempfile::TempDir,
    workspace: Workspace,
    plan: String,
}

/// Bugs go Triage, Fixing, a check by an Agent, your review, Fixed.
fn configure(workspace: &mut Workspace, always_asks: bool) {
    let checker = workspace
        .create_agent(AgentChanges {
            name: Some("Iris".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let request: SetupRequest = serde_json::from_value(serde_json::json!({ "changes": [
        { "kind": "save_type", "entries": { "name": "Bug" } },
        { "kind": "save_workflow", "id": FLOW, "name": "Bug Fixing" },
        { "kind": "save_step", "workflow": FLOW, "id": QUEUE,
          "entries": { "name": "Triage", "kind": "Todo", "start": true } },
        { "kind": "save_step", "workflow": FLOW, "id": FIX,
          "entries": { "name": "Fixing", "kind": "In progress" } },
        { "kind": "save_step", "workflow": FLOW, "id": CHECK,
          "entries": { "name": "Check", "kind": "In review",
            "who": { "kind": "agent", "agent": checker.id, "starts": "by_hand", "access": "read" },
            "outcomes": [
              { "id": PASSED, "name": "Passed", "to": { "kind": "step", "id": REVIEW } },
              { "id": FAILED, "name": "Failed", "to": { "kind": "step", "id": FIX } } ] } },
        { "kind": "save_step", "workflow": FLOW, "id": REVIEW,
          "entries": { "name": "Your review", "kind": "In review", "always_asks": always_asks,
            "outcomes": [{ "id": ACCEPT, "name": "Accept", "to": { "kind": "step", "id": DONE } }] } },
        { "kind": "save_step", "workflow": FLOW, "id": DONE,
          "entries": { "name": "Fixed", "kind": "Done" } },
        { "kind": "follow", "ticket_type": "Bug", "workflow": FLOW }
    ]}))
    .unwrap();
    workspace.change_setup("configure", &request).unwrap();
}

fn desk(always_asks: bool) -> Desk {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    configure(&mut workspace, always_asks);
    let plan = workspace.create_plan("CSV export").unwrap().id;
    Desk {
        directory,
        workspace,
        plan,
    }
}

#[test]
fn an_agent_cannot_stop_a_review_from_always_asking() {
    let desk = desk(true);
    let request: SetupRequest = serde_json::from_value(serde_json::json!({ "changes": [
        { "kind": "save_step", "workflow": FLOW, "id": REVIEW,
          "entries": { "always_asks": false } }
    ]}))
    .unwrap();
    let open = || Workspace::open(desk.directory.path().join("workspace.sqlite3")).unwrap();
    let mut agent = open();
    agent.act_for_automation().unwrap();

    let refused = agent.change_setup("quiet", &request).unwrap_err();

    assert!(
        refused.to_string().contains("is a person's review"),
        "{refused}"
    );
    open().change_setup("quiet-in-the-app", &request).unwrap();
}

/// A Bug of the Plan that waits at the check.
fn at_check(desk: &mut Desk, title: &str) -> String {
    let reference = desk
        .workspace
        .create_ticket_with_patch(
            title,
            None,
            None,
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference;
    desk.workspace
        .set_plan(&reference, Some(&desk.plan), None)
        .unwrap();
    desk.workspace
        .change_ticket(
            &reference,
            TicketPatch {
                project_status: Some(CHECK.into()),
                ..Default::default()
            },
        )
        .unwrap();
    reference
}

fn outcome(workspace: &mut Workspace, reference: &str, name: &str, agent: Option<&str>) -> String {
    let patch: TicketPatch = serde_json::from_value(serde_json::json!({
        "outcome": { "outcome": name },
        "editing_agent": agent,
    }))
    .unwrap();
    let ticket = workspace.change_ticket(reference, patch).unwrap();
    ticket.project_status.unwrap().id
}

fn choose_once(desk: &mut Desk, request: &str) -> PlanReview {
    desk.workspace
        .change_plan_review(
            request,
            &desk.plan,
            PlanReviewChange::Choose {
                once: true,
                agent: None,
            },
        )
        .unwrap()
}

fn commit(value: &str) -> EvidenceInput {
    EvidenceInput {
        kind: EvidenceKind::Commit,
        value: value.into(),
        name: "fix".into(),
        editing_agent: None,
    }
}

#[test]
fn the_read_a_plan_page_waits_for_brings_the_review_only_for_one_that_shows_it() {
    let mut desk = desk(false);
    let plan = desk.plan.clone();
    let page = |desk: &Desk| desk.workspace.show_plan_overview(&plan).unwrap().review;
    assert_eq!(page(&desk), None);

    choose_once(&mut desk, "once");
    let review = desk.workspace.plan_review(&plan).unwrap();
    assert_eq!(page(&desk), Some(review));
    // The other reads of a Plan stay as they were.
    assert_eq!(desk.workspace.show_plan(&plan).unwrap().review, None);
}

#[test]
fn every_plan_starts_ticket_by_ticket_and_a_passed_check_waits_for_you() {
    let mut desk = desk(false);
    let ticket = at_check(&mut desk, "Broken export");
    let review = desk.workspace.plan_review(&desk.plan).unwrap();
    assert!(!review.once);

    let at = outcome(&mut desk.workspace, &ticket, "Passed", Some("Iris"));

    assert_eq!(at, REVIEW);
}

#[test]
fn once_takes_an_agents_passed_check_past_your_review() {
    let mut desk = desk(false);
    let passed = at_check(&mut desk, "Passes");
    let failed = at_check(&mut desk, "Fails");
    let mine = at_check(&mut desk, "I look myself");
    choose_once(&mut desk, "once");

    assert_eq!(
        outcome(&mut desk.workspace, &passed, "Passed", Some("Iris")),
        DONE
    );
    assert_eq!(
        outcome(&mut desk.workspace, &failed, "Failed", Some("Iris")),
        FIX
    );
    // A person who takes the outcome made no Agent's check.
    assert_eq!(outcome(&mut desk.workspace, &mine, "Passed", None), REVIEW);
}

#[test]
fn a_review_can_always_ask_also_in_a_plan_reviewed_once() {
    let mut desk = desk(true);
    let ticket = at_check(&mut desk, "Security fix");
    let review = choose_once(&mut desk, "once");
    assert_eq!(review.open[0].once, OnceFor::AlwaysAsks);

    assert_eq!(
        outcome(&mut desk.workspace, &ticket, "Passed", Some("Iris")),
        REVIEW
    );
}

#[test]
fn newer_work_linked_during_the_check_brings_the_ticket_to_you() {
    let mut desk = desk(false);
    let ticket = at_check(&mut desk, "Moves under the check");
    choose_once(&mut desk, "once");
    sleep(Duration::from_millis(5));
    desk.workspace
        .add_evidence(&ticket, commit("abc123"))
        .unwrap();

    assert_eq!(
        outcome(&mut desk.workspace, &ticket, "Passed", Some("Iris")),
        REVIEW
    );
}

#[test]
fn once_says_what_it_means_for_each_open_ticket() {
    let mut desk = desk(false);
    let checked = at_check(&mut desk, "Has a check");
    let waiting = at_check(&mut desk, "Waits already");
    outcome(&mut desk.workspace, &waiting, "Passed", Some("Iris"));
    let plain = desk.workspace.create_ticket("No check").unwrap().reference;
    desk.workspace
        .set_plan(&plain, Some(&desk.plan), None)
        .unwrap();

    let review = choose_once(&mut desk, "once");

    let meaning: Vec<_> = review
        .open
        .iter()
        .map(|ticket| (ticket.reference.as_str(), ticket.once))
        .collect();
    assert_eq!(
        meaning,
        [
            (checked.as_str(), OnceFor::Closes),
            (waiting.as_str(), OnceFor::Waits),
            (plain.as_str(), OnceFor::Unchecked),
        ]
    );
}

#[test]
fn only_a_person_chooses_and_an_agent_cannot_move_a_ticket_into_a_plan_reviewed_once() {
    let mut desk = desk(false);
    let outside = desk.workspace.create_ticket("Outside").unwrap().reference;
    choose_once(&mut desk, "once");

    let joined = desk.workspace.change_ticket(
        &outside,
        TicketPatch {
            plan_id: Some(Some(desk.plan.clone())),
            editing_agent: Some("Codex".into()),
            ..Default::default()
        },
    );
    assert!(matches!(joined, Err(Error::ProjectStatus(_))), "{joined:?}");
    assert!(
        desk.workspace
            .show_ticket(&outside)
            .is_ok_and(|ticket| ticket.plan_id.is_none())
    );

    desk.workspace
        .set_plan(&outside, Some(&desk.plan), None)
        .expect("a person puts it there");
}

#[test]
fn a_report_needs_every_ticket_closed_and_a_person_accepts_it() {
    let mut desk = desk(false);
    let first = at_check(&mut desk, "First");
    choose_once(&mut desk, "once");
    let early = desk.workspace.report_plan_review(
        "early",
        &desk.plan,
        "Done.",
        Default::default(),
        Some("Iris"),
    );
    assert!(early.is_err(), "{early:?}");
    outcome(&mut desk.workspace, &first, "Passed", Some("Iris"));
    sleep(Duration::from_millis(5));
    desk.workspace
        .add_evidence(&first, commit("abc123"))
        .unwrap();

    let written = desk
        .workspace
        .report_plan_review(
            "report",
            &desk.plan,
            "Both exports open.",
            Default::default(),
            Some("Iris"),
        )
        .unwrap();
    let report = written.report.expect("a report");
    assert!(report.current);
    assert_eq!(report.brief, "Both exports open.");
    assert_eq!(report.tickets[0].closed_by.as_deref(), Some("Iris"));
    assert_eq!(report.version.len(), 1);
    assert_eq!(desk.workspace.waiting_plan_reports().unwrap().len(), 1);

    let before = desk.workspace.show_ticket(&first).unwrap();
    let accept = PlanReviewChange::Accept {
        report: report.id.clone(),
    };
    let accepted = desk
        .workspace
        .change_plan_review("accept", &desk.plan, accept.clone())
        .unwrap();
    assert_eq!(
        accepted.accepted.as_ref().map(|answer| &answer.version),
        Some(&report.version)
    );
    assert_eq!(accepted.changed, None);
    assert_eq!(desk.workspace.show_ticket(&first).unwrap(), before);
    assert!(desk.workspace.waiting_plan_reports().unwrap().is_empty());
    // The same request again adds nothing.
    assert_eq!(
        desk.workspace
            .change_plan_review("accept", &desk.plan, accept)
            .unwrap(),
        accepted
    );

    // Newer work, then a ticket that opens: the decision stays and says so.
    sleep(Duration::from_millis(5));
    desk.workspace
        .add_evidence(&first, commit("def456"))
        .unwrap();
    let newer = desk.workspace.plan_review(&desk.plan).unwrap();
    assert!(newer.accepted.is_some());
    assert!(newer.changed.is_some_and(|changed| changed.newer_work));
    desk.workspace
        .change_ticket(
            &first,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    let opened = desk.workspace.plan_review(&desk.plan).unwrap();
    assert_eq!(
        opened.changed.expect("changed").opened,
        std::slice::from_ref(&first)
    );
    assert!(opened.report.is_some_and(|report| !report.current));
}

#[test]
fn a_report_counts_only_for_the_tickets_it_saw() {
    let mut desk = desk(false);
    let first = at_check(&mut desk, "First");
    choose_once(&mut desk, "once");
    outcome(&mut desk.workspace, &first, "Passed", Some("Iris"));
    let report = desk
        .workspace
        .report_plan_review(
            "report",
            &desk.plan,
            "One export.",
            Default::default(),
            Some("Iris"),
        )
        .unwrap()
        .report
        .expect("a report")
        .id;
    let late = desk.workspace.create_ticket("Late").unwrap().reference;
    desk.workspace
        .set_plan(&late, Some(&desk.plan), None)
        .unwrap();

    let refused = desk.workspace.change_plan_review(
        "accept",
        &desk.plan,
        PlanReviewChange::Accept { report },
    );

    assert!(refused.is_err(), "{refused:?}");
    assert!(desk.workspace.waiting_plan_reports().unwrap().is_empty());
}

#[test]
fn the_choice_and_the_answer_stay_in_activity_until_undone() {
    let mut desk = desk(false);
    choose_once(&mut desk, "once");
    let chosen = |workspace: &Workspace, plan: &str| {
        workspace
            .plan_record_feed(plan, 10, 0, false)
            .unwrap()
            .into_iter()
            .filter_map(|entry| match entry {
                PlanFeedEntry::Automatic { event } => Some((event.id, event.change)),
                PlanFeedEntry::Authored { .. } => None,
            })
            .collect::<Vec<_>>()
    };
    let shown = chosen(&desk.workspace, &desk.plan);
    assert_eq!(shown[0].1, PlanEventChange::PlanReviewChosen { once: true });
    assert_eq!(
        desk.workspace.plan_record(&desk.plan).unwrap().event_count,
        1
    );

    let undone = desk
        .workspace
        .change_plan_review(
            "undo",
            &desk.plan,
            PlanReviewChange::Undo {
                fact: shown[0].0.clone(),
            },
        )
        .unwrap();

    assert!(!undone.once);
    assert!(chosen(&desk.workspace, &desk.plan).is_empty());
}

#[test]
fn backup_restore_and_export_carry_the_review_and_its_switch() {
    let mut desk = desk(true);
    choose_once(&mut desk, "once");
    let expected = desk.workspace.plan_review(&desk.plan).unwrap();
    let export = desk.workspace.export().unwrap();
    assert_eq!(
        export["plan_review_facts"].as_array().map(Vec::len),
        Some(1)
    );
    let backup = desk.directory.path().join("backup.sqlite3");
    desk.workspace.backup(&backup).unwrap();
    let path = desk.directory.path().join("restored.sqlite3");
    Workspace::restore(&path, &backup).unwrap();

    let restored = Workspace::open(&path).unwrap();

    assert_eq!(restored.plan_review(&desk.plan).unwrap(), expected);
    let setup = serde_json::to_value(restored.workflow_setup().unwrap()).unwrap();
    assert!(setup.to_string().contains("\"always_asks\":true"));
}

#[test]
fn another_computer_reads_the_same_review_report_and_answer() {
    let mut peers = Devices::new(&["Studio", "Road"]);
    configure(&mut peers.workspaces[0], true);
    let studio = &mut peers.workspaces[0];
    let plan = studio.create_plan("CSV export").unwrap().id;
    let ticket = studio.create_ticket("Export").unwrap().reference;
    studio.set_plan(&ticket, Some(&plan), None).unwrap();
    studio
        .change_ticket(
            &ticket,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    studio
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: None,
            },
        )
        .unwrap();
    let report = studio
        .report_plan_review(
            "report",
            &plan,
            "It exports.",
            Default::default(),
            Some("Iris"),
        )
        .unwrap()
        .report
        .expect("a report")
        .id;
    studio
        .change_plan_review("accept", &plan, PlanReviewChange::Accept { report })
        .unwrap();
    for peer in [0, 1, 0, 1] {
        peers.sync(peer);
    }

    let here = peers.workspaces[0].plan_review(&plan).unwrap();
    let there = peers.workspaces[1].plan_review(&plan).unwrap();

    assert_eq!(there.report, here.report);
    assert_eq!(there.accepted, here.accepted);
    assert_eq!(there.changed, None);
    let setup = serde_json::to_value(peers.workspaces[1].workflow_setup().unwrap()).unwrap();
    assert!(setup.to_string().contains("\"always_asks\":true"));
}

/// A Plan reviewed once with one Done ticket and Folio chosen to report.
fn due(desk: &mut Desk) -> (String, String) {
    let folio = desk
        .workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    let ticket = at_check(desk, "Broken export");
    desk.workspace
        .change_plan_review(
            "choose-folio",
            &desk.plan,
            PlanReviewChange::Choose {
                once: true,
                agent: Some(folio.clone()),
            },
        )
        .unwrap();
    outcome(&mut desk.workspace, &ticket, "Passed", Some("Iris"));
    (ticket, folio)
}

fn reported(desk: &mut Desk, request: &str) -> String {
    desk.workspace
        .report_plan_review(
            request,
            &desk.plan,
            "Both exports open.",
            Default::default(),
            None,
        )
        .unwrap()
        .report
        .expect("a report")
        .id
}

fn ask(report: &str, target: PlanChangeTarget) -> PlanReviewChange {
    PlanReviewChange::Ask {
        report: report.into(),
        words: "Use the separator of the region.\nGerman Excel shows one column.".into(),
        target,
    }
}

#[test]
fn asking_for_a_change_makes_a_ticket_in_the_plan_and_the_next_report_answers_it() {
    let mut desk = desk(false);
    due(&mut desk);
    let report = reported(&mut desk, "first");
    let new = PlanChangeTarget::New {
        ticket_type: Some("Bug".into()),
    };
    let route = desk.workspace.plan_change_route(&desk.plan, &new).unwrap();
    assert_eq!(route.step.as_deref(), Some("Triage"));
    let unchanged = desk.workspace.plan_review(&desk.plan).unwrap();
    assert_eq!((unchanged.done, unchanged.open.len()), (1, 0));

    let review = desk
        .workspace
        .change_plan_review("ask", &desk.plan, ask(&report, new))
        .unwrap();

    let request = review.request.expect("a request");
    let ticket = desk.workspace.show_ticket(&request.reference).unwrap();
    assert_eq!(ticket.title, "Use the separator of the region.");
    assert_eq!(ticket.plan_id.as_deref(), Some(desk.plan.as_str()));
    assert!(!review.report.unwrap().current);

    desk.workspace
        .change_ticket(
            &request.reference,
            TicketPatch {
                project_status: Some(CHECK.into()),
                ..Default::default()
            },
        )
        .unwrap();
    outcome(
        &mut desk.workspace,
        &request.reference,
        "Passed",
        Some("Iris"),
    );
    let next = desk
        .workspace
        .report_plan_review(
            "second",
            &desk.plan,
            "It follows the region now.",
            Default::default(),
            None,
        )
        .unwrap();

    assert!(next.request.is_none());
    let answered = next.report.unwrap().asked.expect("what it answers");
    assert_eq!(answered.reference, request.reference);
}

#[test]
fn undo_of_a_request_puts_everything_back() {
    let mut desk = desk(false);
    let (done, _) = due(&mut desk);
    let report = reported(&mut desk, "first");
    for (request, target) in [
        ("new", PlanChangeTarget::New { ticket_type: None }),
        (
            "reopen",
            PlanChangeTarget::Reopen {
                reference: done.clone(),
            },
        ),
    ] {
        let asked = desk
            .workspace
            .change_plan_review(request, &desk.plan, ask(&report, target))
            .unwrap()
            .request
            .expect("a request");

        let review = desk
            .workspace
            .change_plan_review(
                &format!("undo-{request}"),
                &desk.plan,
                PlanReviewChange::Undo { fact: asked.id },
            )
            .unwrap();

        assert!(review.request.is_none(), "{request}");
        // The same tickets at the same stays: the report counts again.
        assert!(review.report.unwrap().current, "{request}");
        assert!(review.open.is_empty(), "{request}");
    }
    let ticket = desk.workspace.show_ticket(&done).unwrap();
    assert_eq!(ticket.status, Status::Done);
}

#[test]
fn only_a_person_asks_for_a_change_and_starts_a_report() {
    let mut desk = desk(false);
    due(&mut desk);
    let report = reported(&mut desk, "first");
    let mut agent = Workspace::open(desk.directory.path().join("workspace.sqlite3")).unwrap();
    agent.act_for_automation().unwrap();

    let asked = agent.change_plan_review(
        "ask",
        &desk.plan,
        ask(&report, PlanChangeTarget::New { ticket_type: None }),
    );
    let started = agent.start_plan_report("start", &desk.plan);

    assert!(matches!(asked, Err(Error::ProjectStatus(_))), "{asked:?}");
    assert!(
        matches!(started, Err(Error::ProjectStatus(_))),
        "{started:?}"
    );
    let unchanged = desk.workspace.plan_review(&desk.plan).unwrap();
    assert_eq!((unchanged.done, unchanged.open.len()), (1, 0));
}

#[test]
fn work_linked_after_you_accepted_shows_as_changed_and_your_yes_stays() {
    let mut desk = desk(false);
    let (done, _) = due(&mut desk);
    let report = reported(&mut desk, "first");
    desk.workspace
        .change_plan_review("yes", &desk.plan, PlanReviewChange::Accept { report })
        .unwrap();

    desk.workspace
        .add_evidence(&done, commit("a41c9e2"))
        .unwrap();

    let review = desk.workspace.plan_review(&desk.plan).unwrap();
    assert!(review.accepted.is_some());
    assert!(review.changed.expect("changed since").newer_work);
}

#[test]
fn a_started_report_is_written_by_its_own_chat_in_a_folder_of_the_plan() {
    let mut desk = desk(false);
    due(&mut desk);
    let run = desk
        .workspace
        .start_plan_report("start", &desk.plan)
        .unwrap();
    assert!(
        desk.workspace
            .start_plan_report("again", &desk.plan)
            .is_err()
    );
    desk.workspace.start_automation_runs(2).unwrap();
    let RunAction::RunAgent(start) = desk.workspace.advance_automation_run(&run, None).unwrap()
    else {
        panic!("the report's Agent starts");
    };
    let writing = desk
        .workspace
        .plan_review(&desk.plan)
        .unwrap()
        .writing
        .expect("at work");
    assert_eq!(writing.chat_id.as_deref(), Some(start.chat_id.as_str()));
    // The Chat shows under its Agent, as the Chat of a step does.
    let agents = desk.workspace.agent_chats().unwrap();
    assert!(
        agents
            .iter()
            .any(|agent| agent.name == "Folio" && agent.chat_ids.contains(&start.chat_id)),
        "{agents:?}"
    );

    let mut chat = Workspace::open(desk.directory.path().join("workspace.sqlite3")).unwrap();
    chat.act_for_chat_call(&start.chat_id, None).unwrap();
    let written = chat
        .report_plan_review(
            "report",
            &desk.plan,
            "Both exports open.",
            Default::default(),
            None,
        )
        .unwrap();

    let report = written.report.expect("a report");
    assert!(report.current);
    assert_eq!(report.agent.as_deref(), Some("Folio"));
    assert!(written.writing.is_none());
    assert_eq!(
        desk.workspace
            .advance_automation_run(&run, Some(StepOutcome::Completed))
            .unwrap(),
        RunAction::End(RunEnd::Completed)
    );
}

#[test]
fn a_report_that_stops_without_one_says_so_and_can_start_again() {
    let mut desk = desk(false);
    due(&mut desk);
    let run = desk
        .workspace
        .start_plan_report("start", &desk.plan)
        .unwrap();
    desk.workspace.start_automation_runs(2).unwrap();
    desk.workspace.advance_automation_run(&run, None).unwrap();
    // One reminder, then it stops.
    for _ in 0..2 {
        desk.workspace
            .advance_automation_run(&run, Some(StepOutcome::Completed))
            .unwrap();
    }

    let writing = desk
        .workspace
        .plan_review(&desk.plan)
        .unwrap()
        .writing
        .expect("why it stopped");
    assert!(writing.stopped.is_some());
    desk.workspace
        .start_plan_report("again", &desk.plan)
        .unwrap();
}

#[test]
fn closing_the_last_ticket_starts_the_report_once_where_it_is_switched_on() {
    let mut desk = desk(false);
    let (ticket, _) = due(&mut desk);

    assert!(desk.workspace.plan_review(&desk.plan).unwrap().starts_here);
    assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 1);
    assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 0);
    let writing = desk.workspace.plan_review(&desk.plan).unwrap().writing;
    let writing = writing.expect("a report in line");
    assert!(writing.starting, "Undo can still keep it from starting");
    let run = writing.run;
    // It waits as long as Undo shows, then starts like any run.
    std::thread::sleep(std::time::Duration::from_millis(5100));
    desk.workspace.start_automation_runs(2).unwrap();
    assert!(matches!(
        desk.workspace.advance_automation_run(&run, None).unwrap(),
        RunAction::RunAgent(_)
    ));

    // A ticket that opens and closes again is a new list, and a new report.
    for step in [CHECK, DONE] {
        desk.workspace
            .change_ticket(
                &ticket,
                TicketPatch {
                    project_status: Some(step.into()),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 1);
}

#[test]
fn the_report_starts_however_the_last_open_ticket_stops_being_open() {
    type Close = fn(&mut Workspace, &str);
    let ways: [(&str, Close); 4] = [
        ("canceled", |workspace, ticket| {
            let patch = TicketPatch {
                status: Some(Status::Canceled),
                ..Default::default()
            };
            workspace.change_ticket(ticket, patch).unwrap();
        }),
        ("duplicate", |workspace, ticket| {
            let original = workspace.create_ticket("Said before").unwrap().reference;
            workspace.mark_duplicate(ticket, &original, None).unwrap();
        }),
        ("trashed", |workspace, ticket| {
            workspace.set_trashed(ticket, true, None).unwrap();
        }),
        ("taken out of the Plan", |workspace, ticket| {
            workspace.set_plan(ticket, None, None).unwrap();
        }),
    ];
    for (way, close) in ways {
        let mut desk = desk(false);
        due(&mut desk);
        let last = at_check(&mut desk, "Still open");
        assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 0, "{way}");

        close(&mut desk.workspace, &last);
        desk.workspace.queue_step_arrivals().unwrap();

        let writing = desk.workspace.plan_review(&desk.plan).unwrap().writing;
        assert!(writing.is_some_and(|writing| writing.starting), "{way}");
        assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 0, "{way}");
    }
}

#[test]
fn a_plan_reviewed_ticket_by_ticket_again_starts_no_report() {
    let mut desk = desk(false);
    due(&mut desk);
    desk.workspace
        .change_plan_review(
            "back",
            &desk.plan,
            PlanReviewChange::Choose {
                once: false,
                agent: None,
            },
        )
        .unwrap();

    assert!(!desk.workspace.plan_review(&desk.plan).unwrap().starts_here);
    assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 0);
}

/// A report's Agent at work: its run, and the Workspace as its Chat opens it.
fn writing(desk: &mut Desk) -> Workspace {
    let run = desk
        .workspace
        .start_plan_report("start", &desk.plan)
        .unwrap();
    desk.workspace.start_automation_runs(2).unwrap();
    let RunAction::RunAgent(start) = desk.workspace.advance_automation_run(&run, None).unwrap()
    else {
        panic!("the report's Agent starts");
    };
    let mut chat = Workspace::open(desk.directory.path().join("workspace.sqlite3")).unwrap();
    chat.act_for_chat_call(&start.chat_id, None).unwrap();
    chat
}

#[test]
fn work_linked_while_the_report_is_written_shows_as_newer() {
    let mut desk = desk(false);
    let (ticket, _) = due(&mut desk);
    let mut chat = writing(&mut desk);
    desk.workspace
        .add_evidence(&ticket, commit(&"a".repeat(40)))
        .unwrap();

    let report = chat
        .report_plan_review("report", &desk.plan, "Holds.", Default::default(), None)
        .unwrap()
        .report
        .expect("a report")
        .id;
    let accepted = desk
        .workspace
        .change_plan_review("accept", &desk.plan, PlanReviewChange::Accept { report })
        .unwrap();

    assert!(accepted.changed.expect("newer work").newer_work);
}

#[test]
fn a_report_is_not_taken_for_tickets_its_agent_never_saw() {
    let mut desk = desk(false);
    due(&mut desk);
    let mut chat = writing(&mut desk);
    let late = desk
        .workspace
        .create_ticket("Added later")
        .unwrap()
        .reference;
    desk.workspace
        .change_ticket(
            &late,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    desk.workspace
        .set_plan(&late, Some(&desk.plan), None)
        .unwrap();

    let given = chat.report_plan_review("report", &desk.plan, "Holds.", Default::default(), None);

    assert!(given.is_err(), "{given:?}");
}

#[test]
fn a_ticket_another_computer_opened_and_closed_stops_the_report_here() {
    let mut devices = Devices::new(&["Studio", "Desk"]);
    let (studio, other) = (0, 1);
    configure(&mut devices.workspaces[studio], false);
    let plan = devices.workspaces[studio]
        .create_plan("CSV export")
        .unwrap()
        .id;
    let folio = devices.workspaces[studio]
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    let ticket = devices.workspaces[studio]
        .create_ticket_with_patch(
            "Broken export",
            None,
            Some(&plan),
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference;
    move_to(&mut devices.workspaces[studio], &ticket, DONE);
    devices.workspaces[studio]
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: Some(folio),
            },
        )
        .unwrap();
    devices.sync(studio);
    devices.sync(other);
    let workspace = &mut devices.workspaces[studio];
    let run = workspace.start_plan_report("start", &plan).unwrap();
    workspace.start_automation_runs(2).unwrap();
    workspace.advance_automation_run(&run, None).unwrap();
    workspace.queue_step_arrivals().unwrap();

    move_to(&mut devices.workspaces[other], &ticket, CHECK);
    move_to(&mut devices.workspaces[other], &ticket, DONE);
    devices.sync(other);
    devices.sync(studio);
    devices.workspaces[studio].queue_step_arrivals().unwrap();

    let writing = devices.workspaces[studio]
        .plan_review(&plan)
        .unwrap()
        .writing;
    assert!(
        writing.as_ref().is_none_or(|run| run.stopped.is_some()),
        "{writing:?}"
    );
}

#[test]
fn a_restored_backup_keeps_this_computers_report_switch_and_starts_nothing() {
    let mut desk = desk(false);
    due(&mut desk);
    assert_eq!(desk.workspace.queue_step_arrivals().unwrap(), 1);
    let backup = desk.directory.path().join("saved.ticketd-backup");
    desk.workspace.backup(&backup).unwrap();
    desk.workspace
        .switch_plan_report(&desk.plan, false)
        .unwrap();
    let path = desk.directory.path().join("workspace.sqlite3");
    let (plan, directory) = (desk.plan, desk.directory);
    drop(desk.workspace);

    Workspace::restore(&path, &backup).unwrap();

    let mut restored = Workspace::open(&path).unwrap();
    assert!(!restored.plan_review(&plan).unwrap().starts_here);
    assert!(
        restored
            .start_automation_runs_at(2, Some("2999-01-01T00:00:00.000Z"))
            .unwrap()
            .is_empty()
    );
    drop(directory);
}

#[test]
fn the_report_switch_is_listed_and_only_a_person_turns_it() {
    let mut desk = desk(false);
    due(&mut desk);

    let listed = desk.workspace.plan_report_switches().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].on && listed[0].agent == "Folio", "{listed:?}");

    let mut agent = Workspace::open(desk.directory.path().join("workspace.sqlite3")).unwrap();
    agent.act_for_automation().unwrap();
    assert!(agent.switch_plan_report(&desk.plan, false).is_err());

    desk.workspace
        .switch_plan_report(&desk.plan, false)
        .unwrap();
    assert!(!desk.workspace.plan_report_switches().unwrap()[0].on);
}

#[test]
fn accepting_the_result_dates_the_plans_worktree_and_undo_takes_the_date_back() {
    let mut desk = desk(false);
    due(&mut desk);
    let report = reported(&mut desk, "report");
    let dated = || -> Option<i64> {
        rusqlite::Connection::open(desk.directory.path().join("workspace.sqlite3"))
            .unwrap()
            .query_row(
                "SELECT accepted_at FROM disk_storage_plan_times WHERE id = ?1",
                [&desk.plan],
                |row| row.get(0),
            )
            .unwrap_or_default()
    };
    let path = desk.directory.path().join("workspace.sqlite3");

    let accepted = desk
        .workspace
        .change_plan_review("accept", &desk.plan, PlanReviewChange::Accept { report })
        .unwrap()
        .accepted
        .unwrap()
        .id;
    let after = dated();
    assert!(after.is_some(), "{path:?}");
    let plan = desk.plan.clone();
    desk.workspace
        .change_plan_review("undo", &plan, PlanReviewChange::Undo { fact: accepted })
        .unwrap();
    assert_eq!(
        rusqlite::Connection::open(&path)
            .unwrap()
            .query_row(
                "SELECT accepted_at FROM disk_storage_plan_times WHERE id = ?1",
                [&plan],
                |row| row.get::<_, Option<i64>>(0),
            )
            .unwrap(),
        None
    );
}

#[test]
fn a_point_may_show_a_file_of_the_plan_and_no_other() {
    let mut desk = desk(false);
    due(&mut desk);
    let proof = |file: &str| ReportProof {
        points: vec![ReportPoint {
            met: PointMet::Met,
            asked: "Keeps the order".into(),
            proof: "Before and now".into(),
            ticket: None,
            file: Some(file.into()),
        }],
        not_tried: Vec::new(),
    };

    let refused = desk.workspace.report_plan_review(
        "none",
        &desk.plan,
        "Holds.",
        proof("no-such-file"),
        None,
    );

    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn an_agent_a_person_drives_cannot_be_chosen_to_report() {
    let mut desk = desk(false);
    let driven = desk
        .workspace
        .create_agent(AgentChanges {
            name: Some("Anti".into()),
            runs_with: Some(RunsWith {
                harness: "antigravity".parse().unwrap(),
                model: None,
            }),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;

    let refused = desk.workspace.change_plan_review(
        "choose",
        &desk.plan,
        PlanReviewChange::Choose {
            once: true,
            agent: Some(driven),
        },
    );

    assert!(
        refused
            .as_ref()
            .is_err_and(|error| error.to_string().contains("can't write a report")),
        "{refused:?}"
    );
}

fn refresh(workspace: &mut Workspace, engine: &Engine) -> Vec<String> {
    let report = workspace
        .refresh_sources(engine, &RefreshOptions::default())
        .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    report.updated
}

#[test]
fn a_ticket_github_closed_gives_the_same_list_on_two_computers() {
    let fake = FakeSource::default();
    let mut engine = Engine::new();
    engine.register_source(Box::new(fake.clone())).unwrap();
    // Road never asks the source: it learns of the closure by sync alone.
    let mut devices = Devices::new(&["Studio", "Desk", "Road"]);
    let config = json!({"repositories": ["o/r"]})
        .as_object()
        .unwrap()
        .clone();
    configure(&mut devices.workspaces[0], false);
    devices.workspaces[0]
        .save_source(&engine, "fake", &config)
        .unwrap();
    {
        let mut remote = fake.0.lock().unwrap();
        remote.matching.push(1);
        remote.issues.insert(1, issue(1, "Broken export"));
    }
    refresh(&mut devices.workspaces[0], &engine);
    let ticket = devices.workspaces[0]
        .list_tickets()
        .unwrap()
        .pop()
        .unwrap()
        .reference;
    let plan = devices.workspaces[0].create_plan("CSV export").unwrap().id;
    devices.workspaces[0]
        .set_plan(&ticket, Some(&plan), None)
        .unwrap();
    devices.workspaces[0]
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: None,
            },
        )
        .unwrap();
    for peer in [0, 1, 2] {
        devices.sync(peer);
    }
    devices.workspaces[1]
        .save_source(&engine, "fake", &config)
        .unwrap();

    {
        let mut remote = fake.0.lock().unwrap();
        remote.conversations.insert(
            1,
            ticketd_core::source::Conversation {
                comments: Vec::new(),
                events: vec![ExternalEvent {
                    id: "closed".into(),
                    kind: ExternalEventKind::Closed(StateCategory::Completed),
                    actor: Some("octo".into()),
                    subject: None,
                    created_at: "2026-03-01T00:00:00Z".into(),
                }],
            },
        );
        let closed = remote.issues.get_mut(&1).unwrap();
        closed.state = ExternalState::named(StateCategory::Completed, "Closed");
        closed.updated_at = "2026-03-01T00:00:00Z".into();
    }
    assert_eq!(refresh(&mut devices.workspaces[0], &engine).len(), 1);
    // The issue changes again before the second computer looks.
    fake.0
        .lock()
        .unwrap()
        .issues
        .get_mut(&1)
        .unwrap()
        .updated_at = "2026-03-02T00:00:00Z".into();
    assert_eq!(refresh(&mut devices.workspaces[1], &engine).len(), 1);
    devices.workspaces[0]
        .report_plan_review(
            "report",
            &plan,
            "It exports.",
            Default::default(),
            Some("Iris"),
        )
        .unwrap();
    for peer in [0, 1, 2, 0, 1, 2] {
        devices.sync(peer);
    }

    for workspace in &devices.workspaces {
        let review = workspace.plan_review(&plan).unwrap();
        assert_eq!((review.done, review.open.len()), (1, 0));
        let report = review.report.expect("the report arrived");
        assert!(report.current, "{report:?}");
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
}

/// An older ticketd skips a kind of record it does not know, so what it reads of a
/// review is what the review changed in every other file.
#[test]
fn an_older_ticketd_reads_what_a_review_leaves_and_takes_nothing_from_it() {
    let mut devices = Devices::new(&["Studio", "Older"]);
    let studio = &mut devices.workspaces[0];
    let plan = studio.create_plan("CSV export").unwrap().id;
    let ticket = studio.create_ticket("Export").unwrap().reference;
    studio.set_plan(&ticket, Some(&plan), None).unwrap();
    studio
        .change_ticket(
            &ticket,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    configure(studio, false);
    devices.sync(0);
    let before = devices.versions();

    let studio = &mut devices.workspaces[0];
    studio
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: None,
            },
        )
        .unwrap();
    let report = studio
        .report_plan_review(
            "report",
            &plan,
            "It exports.",
            Default::default(),
            Some("Iris"),
        )
        .unwrap()
        .report
        .expect("a report")
        .id;
    studio
        .change_plan_review("accept", &plan, PlanReviewChange::Accept { report })
        .unwrap();
    devices.sync(0);

    let after = devices.versions();
    let changed: Vec<&RemoteKey> = after
        .iter()
        .filter(|(key, version)| before.get(key) != Some(version))
        .map(|(key, _)| key)
        .collect();
    // Besides its own kind, only the Plan's file changes: it gains the report as an
    // ordinary update of the Plan, in a format an older ticketd reads.
    let others: Vec<&RemoteKey> = changed
        .iter()
        .copied()
        .filter(|key| key.kind != RemoteKind::PlanReview)
        .collect();
    assert_eq!(changed.len() - others.len(), 3, "{changed:?}");
    let plan_key = RemoteKey::new(RemoteKind::Plan, &plan);
    assert_eq!(others, [&plan_key]);
    let text = String::from_utf8(devices.desks.file(&plan_key).1).unwrap();
    assert!(text.contains("It exports."), "{text}");
    assert!(
        text.lines()
            .filter_map(|line| line.strip_prefix("format: "))
            .all(|format| format.parse::<i64>().unwrap() < 25),
        "{text}"
    );
    assert!(before.keys().all(|key| after.contains_key(key)));

    // An older ticketd writes the Plan's file again, knowing nothing of the review.
    let (version, bytes) = devices.desks.file(&plan_key);
    let renamed = String::from_utf8(bytes)
        .unwrap()
        .replace("CSV export", "Renamed by an older desktop");
    let folder = devices.desks.folder();
    devices
        .desks
        .remote
        .write(
            &folder,
            &plan_key,
            "Renamed by an older desktop.md",
            Some(&version),
            &mut Cursor::new(renamed.into_bytes()),
        )
        .unwrap();
    devices.sync(0);

    let studio = &devices.workspaces[0];
    assert_eq!(
        studio.show_plan(&plan).unwrap().plan.name,
        "Renamed by an older desktop"
    );
    let review = studio.plan_review(&plan).unwrap();
    assert!(review.once);
    assert!(review.accepted.is_some());
}

/// A Plan whose two Done tickets each have a commit on a branch of their own, writing
/// `first` and `second`; and the report's start.
fn report_over_two_branches(first: &str, second: &str) -> (Desk, RunAction) {
    let mut desk = desk(false);
    let source = desk.directory.path().join("project");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-b", "main"]);
    git(&source, &["config", "user.name", "Fixture"]);
    git(&source, &["config", "user.email", "fixture@example.test"]);
    git(&source, &["config", "commit.gpgSign", "false"]);
    // Git on Windows would otherwise check files out with other line ends.
    git(&source, &["config", "core.autocrlf", "false"]);
    git(&source, &["commit", "--allow-empty", "-m", "Project base"]);
    let project = desk
        .workspace
        .create_project("Export", source.to_str().unwrap())
        .unwrap()
        .id;
    for (number, file) in [first, second].into_iter().enumerate() {
        let branch = format!("work-{number}");
        git(&source, &["checkout", "-b", &branch, "main"]);
        std::fs::write(source.join(file), format!("work of ticket {number}\n")).unwrap();
        git(&source, &["add", file]);
        git(&source, &["commit", "-m", &branch]);
        let sha = git(&source, &["rev-parse", "HEAD"]);
        git(&source, &["checkout", "main"]);
        let ticket = desk
            .workspace
            .create_ticket_in_project(&branch, Some(&project))
            .unwrap()
            .reference;
        desk.workspace
            .set_plan(&ticket, Some(&desk.plan), None)
            .unwrap();
        desk.workspace.add_evidence(&ticket, commit(&sha)).unwrap();
        desk.workspace
            .change_ticket(
                &ticket,
                TicketPatch {
                    status: Some(Status::Done),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let folio = desk
        .workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    desk.workspace
        .change_plan_review(
            "choose-folio",
            &desk.plan,
            PlanReviewChange::Choose {
                once: true,
                agent: Some(folio),
            },
        )
        .unwrap();
    let run = desk
        .workspace
        .start_plan_report("start", &desk.plan)
        .unwrap();
    desk.workspace.start_automation_runs(2).unwrap();
    let action = desk.workspace.advance_automation_run(&run, None).unwrap();
    (desk, action)
}

#[test]
fn the_plans_folder_holds_the_work_of_every_done_ticket() {
    let (desk, action) = report_over_two_branches("list.txt", "titles.txt");

    assert!(matches!(action, RunAction::RunAgent(_)), "{action:?}");
    let folder = desk.workspace.managed_worktrees().unwrap().remove(0).path;
    assert_eq!(
        std::fs::read_to_string(folder.join("list.txt")).unwrap(),
        "work of ticket 0\n"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("titles.txt")).unwrap(),
        "work of ticket 1\n"
    );
}

#[test]
fn a_report_does_not_start_when_the_work_of_two_tickets_clashes() {
    let (desk, action) = report_over_two_branches("list.txt", "list.txt");

    let RunAction::End(RunEnd::NeedsAttention { reason }) = action else {
        panic!("the start stops: {action:?}");
    };
    assert!(reason.contains("don't clash"), "{reason}");
    let writing = desk
        .workspace
        .plan_review(&desk.plan)
        .unwrap()
        .writing
        .expect("it says why it stopped");
    assert_eq!(writing.stopped.as_deref(), Some(reason.as_str()));
}
