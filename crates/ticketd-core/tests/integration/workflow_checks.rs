//! Checks by another Agent: who may make one, what it counts for, and when it is out of
//! date. The Agents are scripted: each result is given as their Chat gives it.

#![allow(clippy::unwrap_used, clippy::panic)] // Disposable fixtures and assertions.

use std::path::PathBuf;

use tempfile::TempDir;
use ticketd_core::{
    AgentStart, ArtifactOwner, ArtifactPin, ArtifactSource, ArtifactType, AutomationAgentSettings,
    ChatLink, ChatLinkKind, ChatObservation, ChatSessionOrigin, EvidenceInput, EvidenceKind,
    NewArtifact, NewArtifactMember, NewChat, PlaceCheck, PlanReviewChange, PointMet, Reason,
    ReportPoint, ReportProof, RunAction, Standing, StartStep, Status, StepStarted, StepState,
    TakeWorkflowOutcome, TicketPatch, TicketTagColor, Workspace, WriteRequest,
};

const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";
const FIRST: &str = "1111111111111111111111111111111111111111";
const SECOND: &str = "2222222222222222222222222222222222222222";

struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    ticket: String,
    folio: String,
    iris: String,
    fix: String,
    check: String,
    starts: u32,
}

impl Fixture {
    /// "Fix it" is Folio's, "Agent review" is Iris's check. Its "Passed" leads to
    /// "Your review" or, when `closes`, to the end.
    fn new(closes: bool) -> Self {
        Self::with(closes, "read", None)
    }

    fn with(closes: bool, access: &str, project: Option<&str>) -> Self {
        let temp = TempDir::new().unwrap();
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
        let project = project.map(|name| {
            let folder = temp.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            workspace
                .create_project("Project", folder.to_str().unwrap())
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
        let fix = status("Fix it", Status::InProgress);
        let check = status("Agent review", Status::InReview);
        let review = status("Your review", Status::InReview);
        let done = status("Checked", Status::Done);
        let mut agent = |name: &str| {
            workspace
                .create_automation_agent(AutomationAgentSettings {
                    name: name.into(),
                    ..Default::default()
                })
                .unwrap()
                .id
        };
        let folio = agent("Folio");
        let iris = agent("Iris");
        let step = |id: &str| serde_json::json!({"kind": "step", "id": id});
        let owner = |agent: &str, access: &str| serde_json::json!({"kind": "agent", "agent": agent, "starts": "by_hand", "access": access});
        let passed = if closes { &done } else { &review };
        let request = serde_json::from_value(serde_json::json!({ "changes": [
            {"kind": "save_step", "workflow": EVERYDAY, "id": fix, "entries": {
                "who": owner(&folio, "read"),
                "outcomes": [{"id": "00000000-0000-4000-9000-000000000001", "name": "Fixed",
                    "to": step(&check)}]
            }},
            {"kind": "save_step", "workflow": EVERYDAY, "id": check, "entries": {
                "who": owner(&iris, access),
                "outcomes": [
                    {"id": "00000000-0000-4000-9000-000000000002", "name": "Passed",
                        "to": step(passed)},
                    {"id": "00000000-0000-4000-9000-000000000003", "name": "Changes requested",
                        "to": step(&fix)}
                ]
            }},
            {"kind": "save_step", "workflow": EVERYDAY, "id": review, "entries": {
                "who": {"kind": "you"},
                "outcomes": [
                    {"id": "00000000-0000-4000-9000-000000000004", "name": "Accept",
                        "to": step(&done)},
                    {"id": "00000000-0000-4000-9000-000000000005", "name": "Ask for a change",
                        "to": step(&fix)}
                ]
            }}
        ]}))
        .unwrap();
        workspace.change_setup("steps", &request).unwrap();
        let ticket = workspace
            .create_ticket_in_project("Fix the cache", project.as_deref())
            .unwrap()
            .reference;
        let mut fixture = Self {
            temp,
            workspace,
            ticket,
            folio,
            iris,
            fix,
            check,
            starts: 0,
        };
        fixture.move_to(&fixture.fix.clone());
        fixture
    }

    fn move_to(&mut self, step: &str) {
        self.workspace
            .change_ticket(
                &self.ticket,
                TicketPatch {
                    project_status: Some(step.to_owned()),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    fn step(&self) -> String {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        ticket.place.unwrap().step.name
    }

    fn check_here(&self) -> Option<PlaceCheck> {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        ticket.place.unwrap().check
    }

    fn state(&self) -> StepState {
        let mut states = self
            .workspace
            .step_states(std::slice::from_ref(&self.ticket))
            .unwrap();
        states.remove(0)
    }

    fn request(&self, agent: Option<&str>) -> StartStep {
        let ticket = self.workspace.show_ticket(&self.ticket).unwrap();
        StartStep {
            reference: self.ticket.clone(),
            visit: ticket.place.unwrap().visit.unwrap().id,
            agent: agent.map(str::to_owned),
        }
    }

    fn try_start(&mut self, agent: Option<&str>) -> Result<StepStarted, ticketd_core::Error> {
        let request = self.request(agent);
        self.starts += 1;
        self.workspace
            .start_step(&format!("start-{}", self.starts), &request)
    }

    /// Waits out the five seconds and takes the queued run up, as the runner does.
    fn begin(&mut self, started: StepStarted) -> (String, AgentStart) {
        let StepStarted::Runs { run, .. } = started else {
            panic!("a run starts, got {started:?}");
        };
        std::thread::sleep(std::time::Duration::from_millis(5100));
        self.workspace.start_automation_runs(2).unwrap();
        let begun = self.workspace.advance_automation_run(&run, None).unwrap();
        let RunAction::RunAgent(start) = begun else {
            panic!("the Agent is to be run, got {begun:?}");
        };
        self.workspace
            .record_chat_observations(
                &start.chat_id,
                vec![ChatObservation::TurnStarted {
                    harness: None,
                    native_session_id: None,
                    turn_id: format!("turn-{run}"),
                    native_turn_id: None,
                    origin: None,
                }],
            )
            .unwrap();
        (run, start)
    }

    fn running(&mut self, agent: Option<&str>) -> (String, AgentStart) {
        let started = self.try_start(agent).unwrap();
        self.begin(started)
    }

    /// The Workspace as a command of the Agent in this Chat opens it.
    fn as_agent(&self, start: &AgentStart) -> Workspace {
        let path: PathBuf = self.temp.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(path).unwrap();
        workspace.act_for_chat_call(&start.chat_id, None).unwrap();
        workspace
    }

    /// The Agent gives its result and its turn ends.
    fn finish(
        &mut self,
        (run, start): &(String, AgentStart),
        outcome: &str,
    ) -> Result<(), ticketd_core::Error> {
        self.as_agent(start).finish_workflow_work(
            &self.ticket,
            outcome,
            "Tried it on a slow network.",
            None,
        )?;
        self.workspace
            .advance_automation_run(run, Some(ticketd_core::StepOutcome::Completed))?;
        // Its turn is over: until then the next Agent waits for it.
        self.workspace
            .record_chat_observations(
                &start.chat_id,
                vec![ChatObservation::TurnEnded {
                    turn_id: format!("turn-{run}"),
                    state: ticketd_core::ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                }],
            )
            .unwrap();
        Ok(())
    }

    fn link_commit(&mut self, sha: &str) {
        self.workspace
            .add_evidence(&self.ticket, commit(sha))
            .unwrap();
    }

    /// Folio's fix, given and handed to the check.
    fn fixed(&mut self) {
        let folio = self.running(None);
        self.finish(&folio, "Fixed").unwrap();
        assert_eq!(self.step(), "Agent review");
    }
}

fn commit(sha: &str) -> EvidenceInput {
    EvidenceInput {
        kind: EvidenceKind::Commit,
        // One item for each name: the same name again would replace the commit.
        name: format!("Fix {}", &sha[..1]),
        value: sha.into(),
        editing_agent: None,
    }
}

#[test]
fn an_agent_may_not_start_a_check_of_its_own_work_and_may_check_again_and_again() {
    let mut f = Fixture::new(false);
    f.fixed();
    let folio = f.folio.clone();
    assert_eq!(f.state().own_work, vec![folio.clone()]);

    let refused = f.try_start(Some(&folio)).unwrap_err();
    assert!(refused.to_string().contains("can't check it"), "{refused}");

    let iris = f.running(None);
    f.finish(&iris, "Changes requested").unwrap();
    f.fixed();
    // Iris checked it before, which is no work on it.
    let again = f.running(None);
    f.finish(&again, "Passed").unwrap();
    assert_eq!(f.step(), "Your review");
    let check = f.check_here().unwrap();
    assert!(check.passed && !check.outdated);
    assert_eq!(check.agent_id.as_deref(), Some(f.iris.as_str()));
    // A passed check covers the work before it: Folio may look at what comes next.
    f.move_to(&f.check.clone());
    assert!(f.state().own_work.is_empty());
}

#[test]
fn an_agent_put_at_a_check_of_its_work_while_it_works_may_not_pass_it() {
    let mut f = Fixture::new(false);
    f.fixed();
    // Folio is put at the check by hand before the step counts as one: with no way
    // back it is an ordinary step.
    let (check, fix) = (f.check.clone(), f.fix.clone());
    let outcomes = |back: bool| {
        let step = |id: &str| serde_json::json!({"kind": "step", "id": id});
        let mut outcomes = vec![serde_json::json!({
            "id": "00000000-0000-4000-9000-000000000002", "name": "Passed",
            "to": step(&fix)
        })];
        if back {
            outcomes = vec![
                serde_json::json!({"id": "00000000-0000-4000-9000-000000000002",
                    "name": "Passed", "to": {"kind": "duplicate"}}),
                serde_json::json!({"id": "00000000-0000-4000-9000-000000000003",
                    "name": "Changes requested", "to": step(&fix)}),
            ];
        }
        serde_json::from_value(serde_json::json!({ "changes": [{
            "kind": "save_step", "workflow": EVERYDAY, "id": check,
            "entries": {"outcomes": outcomes}
        }]}))
        .unwrap()
    };
    let before = outcomes(false);
    f.workspace.change_setup("no-check", &before).unwrap();
    let folio = f.folio.clone();
    let running = f.running(Some(&folio));
    // Now it is a check, with "Passed" on to your review.
    let review = f
        .workspace
        .workflows(None)
        .unwrap()
        .into_iter()
        .flat_map(|workflow| workflow.steps)
        .find(|step| step.name == "Your review")
        .unwrap()
        .id;
    let request = serde_json::from_value(serde_json::json!({ "changes": [{
        "kind": "save_step", "workflow": EVERYDAY, "id": f.check,
        "entries": {"outcomes": [
            {"id": "00000000-0000-4000-9000-000000000002", "name": "Passed",
                "to": {"kind": "step", "id": review}},
            {"id": "00000000-0000-4000-9000-000000000003", "name": "Changes requested",
                "to": {"kind": "step", "id": f.fix}}
        ]}
    }]}))
    .unwrap();
    f.workspace.change_setup("check", &request).unwrap();

    let refused = f.finish(&running, "Passed").unwrap_err();

    assert!(refused.to_string().contains("can't check it"), "{refused}");
    assert_eq!(f.step(), "Agent review");
}

#[test]
fn a_newer_commit_makes_a_check_out_of_date_and_check_again_goes_back_to_it() {
    let mut f = Fixture::new(false);
    f.fixed();
    f.link_commit(FIRST);
    let iris = f.running(None);
    // What the checking Agent links itself is its proof, not newer work.
    f.as_agent(&iris.1)
        .add_evidence(
            &f.ticket,
            commit("3333333333333333333333333333333333333333"),
        )
        .unwrap();
    f.finish(&iris, "Passed").unwrap();
    let check = f.check_here().unwrap();
    assert!(!check.outdated, "{check:?}");
    assert_eq!(check.revision.as_deref(), Some("3333333"));
    let request = f.request(None);
    assert!(f.workspace.check_again("early", &request).is_err());

    f.link_commit(SECOND);

    assert!(f.check_here().unwrap().outdated);
    let request = f.request(None);
    let started = f.workspace.check_again("again", &request).unwrap();
    assert_eq!(f.workspace.check_again("again", &request).unwrap(), started);
    assert_eq!(f.step(), "Agent review");
    assert_eq!(f.state().agent.as_deref(), Some(f.iris.as_str()));
}

#[test]
fn a_pass_for_an_older_version_does_not_close_the_ticket() {
    let mut f = Fixture::new(true);
    f.fixed();
    let iris = f.running(None);
    f.link_commit(FIRST);

    f.finish(&iris, "Passed").unwrap();

    assert_eq!(f.step(), "Agent review");
    assert_eq!(
        f.state().standing,
        Standing::Waits {
            reason: Reason::Outdated
        }
    );
    let check = f.check_here().unwrap();
    assert!(check.passed && check.outdated, "{check:?}");
    let request = f.request(None);
    let started = f.workspace.check_again("again", &request).unwrap();
    let iris = f.begin(started);
    f.finish(&iris, "Passed").unwrap();
    assert_eq!(f.step(), "Checked");
}

#[test]
fn a_newer_file_or_artifact_version_makes_a_check_out_of_date() {
    let mut f = Fixture::new(false);
    f.fixed();
    let iris = f.running(None);
    f.finish(&iris, "Passed").unwrap();

    let file = f
        .workspace
        .import_attachment_bytes("shot", "shot.txt", b"pixels", |_, _| true)
        .unwrap();
    f.workspace
        .set_ticket_attachment(&f.ticket, &file.id, true)
        .unwrap();
    assert!(f.check_here().unwrap().outdated);
    f.workspace
        .set_ticket_attachment(&f.ticket, &file.id, false)
        .unwrap();
    assert!(!f.check_here().unwrap().outdated);

    let path = f.temp.path().join("report.md");
    std::fs::write(&path, "All good.").unwrap();
    let artifact = f
        .workspace
        .save_artifact(
            "report",
            NewArtifact {
                title: "Report".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: None,
                    role: "report".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    f.workspace
        .link_artifact(
            &artifact.id,
            &ArtifactOwner::Ticket(f.ticket.clone()),
            &ArtifactPin::Default,
            None,
        )
        .unwrap();
    assert!(f.check_here().unwrap().outdated);
}

#[test]
fn a_check_that_goes_on_after_your_answer_counts_what_is_linked_by_then() {
    let mut f = Fixture::new(false);
    f.fixed();
    let (check, fix, iris) = (f.check.clone(), f.fix.clone(), f.iris.clone());
    let setup = f.workspace.workflows(None).unwrap();
    let mut steps = setup.iter().flat_map(|workflow| &workflow.steps);
    let review = &steps.find(|step| step.name == "Your review").unwrap().id;
    let request = serde_json::from_value(serde_json::json!({ "changes": [{
        "kind": "save_step", "workflow": EVERYDAY, "id": check,
        "entries": {"outcomes": [
            {"id": "00000000-0000-4000-9000-000000000002", "name": "Passed",
                "to": {"kind": "step", "id": review}},
            {"id": "00000000-0000-4000-9000-000000000003", "name": "Changes requested",
                "to": {"kind": "step", "id": fix}},
            {"id": "00000000-0000-4000-9000-000000000006", "name": "Missing info",
                "to": {"kind": "needs_info"}}
        ]}
    }]}))
    .unwrap();
    f.workspace.change_setup("may-ask", &request).unwrap();
    let ticket = f.workspace.show_ticket(&f.ticket).unwrap();
    // A Chat the person drives makes the check.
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
                    id: ticket.id.clone(),
                }],
            },
        )
        .unwrap()
        .id;
    let visit = f.request(None).visit;
    f.workspace
        .begin_ticket_start_with_visit("begin", &chat, &ticket.id, &iris, Some(&visit))
        .unwrap();
    f.workspace
        .record_chat_observations(
            &chat,
            vec![
                ChatObservation::SessionIdentified {
                    native_session_id: "session".into(),
                    origin: ChatSessionOrigin::New,
                    harness: None,
                    turns: Vec::new(),
                },
                ChatObservation::TurnStarted {
                    harness: None,
                    native_session_id: None,
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                },
            ],
        )
        .unwrap();
    let finish = |f: &Fixture, outcome: &str, brief: &str| {
        let path = f.temp.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(path).unwrap();
        workspace.act_for_chat_call(&chat, None).unwrap();
        workspace
            .finish_workflow_work(&f.ticket, outcome, brief, None)
            .unwrap();
    };
    finish(&f, "Missing info", "Which version is it?");
    f.link_commit(SECOND);
    let place = f.workspace.show_ticket(&f.ticket).unwrap().place.unwrap();
    f.workspace
        .write(
            Some("answer"),
            WriteRequest::DecideStep {
                reference: f.ticket.clone(),
                decision: TakeWorkflowOutcome {
                    visit: Some(place.visit.unwrap().id),
                    outcome: None,
                    words: Some("The one I just linked.".into()),
                    basis: place.decision_basis,
                },
                duplicate: None,
            },
        )
        .unwrap();
    f.workspace
        .queue_review_handoff(&f.ticket, "answer")
        .unwrap();

    finish(&f, "Passed", "Tried the new one.");

    assert_eq!(f.step(), "Your review");
    let check = f.check_here().unwrap();
    assert!(check.passed && !check.outdated, "{check:?}");
}

#[test]
fn a_check_in_a_folder_without_git_says_that_ticketd_cannot_compare() {
    let mut f = Fixture::with(false, "check", Some("plain"));
    f.move_to(&f.check.clone());

    assert!(f.state().unchecked);
    assert!(!Fixture::new(false).state().unchecked);
}

#[test]
fn the_proof_of_a_check_does_not_bring_a_plan_reviewed_once_back_to_you() {
    let mut f = Fixture::new(false);
    let plan = f.workspace.create_plan("Caching").unwrap().id;
    f.workspace.set_plan(&f.ticket, Some(&plan), None).unwrap();
    f.workspace
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: None,
            },
        )
        .unwrap();
    f.fixed();
    let iris = f.running(None);
    f.as_agent(&iris.1)
        .add_evidence(&f.ticket, commit(FIRST))
        .unwrap();

    f.finish(&iris, "Passed").unwrap();

    assert_eq!(f.step(), "Checked");
}

#[test]
fn a_failed_check_never_stands_in_a_report_as_passed() {
    let mut f = Fixture::new(false);
    let plan = f.workspace.create_plan("Caching").unwrap().id;
    f.workspace.set_plan(&f.ticket, Some(&plan), None).unwrap();
    f.workspace
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: None,
            },
        )
        .unwrap();
    f.fixed();
    let iris = f.running(None);
    f.finish(&iris, "Changes requested").unwrap();
    f.workspace
        .change_ticket(
            &f.ticket,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let point = |met| ReportProof {
        points: vec![ReportPoint {
            met,
            asked: "The cache holds".into(),
            proof: "The check".into(),
            ticket: Some(f.ticket.clone()),
            file: None,
        }],
        not_tried: Vec::new(),
    };

    let claimed =
        f.workspace
            .report_plan_review("met", &plan, "All good.", point(PointMet::Met), None);
    assert!(claimed.is_err(), "{claimed:?}");

    let report = point(PointMet::Failed);
    f.workspace
        .report_plan_review("failed", &plan, "It does not hold.", report, None)
        .unwrap();
}
