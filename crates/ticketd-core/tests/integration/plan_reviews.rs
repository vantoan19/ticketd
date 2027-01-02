//! A Plan reviewed ticket by ticket or once, through the core interface.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{thread::sleep, time::Duration};

use ticketd_core::{
    AgentChanges, Error, EvidenceInput, EvidenceKind, OnceFor, PlanEventChange, PlanFeedEntry,
    PlanReview, PlanReviewChange, SetupRequest, Status, TicketPatch, Workspace,
};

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
    use crate::support::sync_desks::Devices;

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
