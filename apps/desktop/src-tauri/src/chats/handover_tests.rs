#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

//! What a person is offered and told while handing a Chat off.

use ticketd_chat_host::{
    ChatLive, HarnessUsage, HostError, Inspection, LoginState, UsageState, UsageWindow,
};
use ticketd_core::{AgentChanges, AgentHarness, NewChat, RunsWith};

use super::*;
use crate::chats::{ChatFailure, harness_status};

#[path = "handover_tests/kinds.rs"]
mod kinds;

struct Fixture {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
    reviewer: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let mut agent = |name: &str, harness| {
        workspace
            .create_agent(AgentChanges {
                name: Some(name.into()),
                instructions: Some("Review it.".into()),
                runs_with: Some(RunsWith {
                    harness,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id
    };
    let reviewer = agent("Reviewer", AgentHarness::ClaudeCode);
    agent("Elsewhere", AgentHarness::Codex);
    Fixture {
        _dir: dir,
        workspace,
        chat,
        reviewer,
    }
}

impl Fixture {
    fn input(&self, request: &str, permission: Option<&str>) -> BeginHandoverInput {
        BeginHandoverInput {
            request_id: request.into(),
            chat_id: self.chat.clone(),
            to: HandoverToInput {
                agent_id: Some(self.reviewer.clone()),
                permission: permission.map(str::to_owned),
                ..HandoverToInput::default()
            },
            timing: HandoverTiming::Now,
            cancel_restart: None,
        }
    }

    fn choices(&self) -> HandoverChoices {
        choices(
            &self.workspace,
            &self.chat,
            &ChatLive::idle(),
            &|_| None,
            &[],
        )
        .unwrap()
    }
}

#[test]
fn every_agent_is_offered_and_one_that_cannot_take_over_says_why() {
    let f = fixture();
    let offered = f.choices();

    assert_eq!(offered.from.agent, None);
    assert_eq!((offered.queued, offered.restart_at), (0, None));
    let [elsewhere, reviewer] = offered.agents.as_slice() else {
        panic!("expected both Agents, got {:?}", offered.agents);
    };
    // An Agent of another Harness takes over on their own.
    assert!(elsewhere.blocker.is_none() && elsewhere.needs.is_none());
    assert_eq!(elsewhere.to.harness.id, "codex");
    assert!(!elsewhere.to.for_this_chat_only);
    assert!(reviewer.blocker.is_none());
    assert!(reviewer.to.permission.is_some(), "what it may do is said");
}

#[test]
fn an_agent_whose_harness_cannot_be_used_says_so_before_anything_stops() {
    let f = fixture();
    let signed_out = [known("codex", signed(LoginState::SignedOut), None)];
    let offered = choices(
        &f.workspace,
        &f.chat,
        &ChatLive::idle(),
        &|_| None,
        &signed_out,
    )
    .unwrap();
    let [elsewhere, reviewer] = offered.agents.as_slice() else {
        panic!("expected both Agents, got {:?}", offered.agents);
    };
    assert_eq!(
        elsewhere.needs.as_ref().unwrap().title,
        "Codex isn't signed in"
    );
    assert!(reviewer.needs.is_none());
}

#[test]
fn beginning_writes_the_asking_permission_and_can_be_repeated_but_not_doubled() {
    let mut f = fixture();
    let request = begin_request(&f.workspace, f.input("first", None), &[]).unwrap();
    assert_eq!(request.to.permission.as_deref(), Some("default"));
    let chosen = begin_request(&f.workspace, f.input("other", Some("plan")), &[]).unwrap();
    assert_eq!(chosen.to.permission.as_deref(), Some("plan"));
    let looked = PreviewHandoverInput {
        chat_id: f.chat.clone(),
        to: f.input("look", None).to,
        links: Vec::new(),
        text: "Review the change.".into(),
        edits: Vec::new(),
    };
    let view = preview(&mut f.workspace, looked, &[], &|_| None, Default::default()).unwrap();
    assert_eq!(view.to.agent.unwrap().name, "Reviewer");
    assert!(!view.sections.is_empty());
    f.workspace.begin_chat_handover(&request).unwrap();

    // The same click again is the same handoff; another one is refused in words.
    assert_eq!(
        begin_request(&f.workspace, f.input("first", None), &[]).unwrap(),
        request
    );
    let refused = begin_request(&f.workspace, f.input("second", None), &[]).unwrap_err();
    assert!(
        refused.message.contains("Finish or cancel it first"),
        "{refused:?}"
    );
}

#[test]
fn a_running_chat_offers_after_the_turn_first_and_keeps_its_queue() {
    let mut f = fixture();
    let offered = f.choices();
    assert_eq!(
        (offered.running, offered.timings),
        (false, vec![HandoverTiming::Now])
    );
    assert!(offered.would_stop.is_none());

    f.workspace
        .record_chat_observations(
            &f.chat,
            vec![ticketd_core::ChatObservation::TurnStarted {
                turn_id: "turn".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    f.workspace
        .save_chat_input(Some("later"), &f.chat, "publish")
        .unwrap();

    let offered = f.choices();

    assert_eq!(
        (offered.running, offered.timings, offered.queued),
        (
            true,
            vec![HandoverTiming::AfterTurn, HandoverTiming::Stop],
            1
        )
    );
    assert!(offered.agents.iter().any(|choice| choice.blocker.is_none()));
    // Said before anything happens, so the person knows what stopping would end.
    let stops = offered.would_stop.unwrap();
    assert_eq!(
        (
            stops.turn,
            stops.sub_agents,
            stops.background_tasks,
            stops.advice,
            stops.stay_running
        ),
        (true, 0, 0, 0, 0)
    );
}

/// What the monitor knows of a Harness, as the new-Chat picker would read it.
fn known(harness: &str, inspection: Option<Inspection>, usage: Option<HarnessUsage>) -> Known {
    let descriptor = ticketd_core::harnesses::descriptor(harness).unwrap();
    Known {
        status: inspection.map(|inspection| harness_status(descriptor, inspection)),
        descriptor,
        usage,
    }
}

fn signed(login: LoginState) -> Option<Inspection> {
    Some(Inspection::Installed {
        executable: "/usr/bin/harness".into(),
        version: Some("1.0.0".into()),
        login,
        capabilities: ticketd_chat_host::Capabilities {
            steering: ticketd_chat_host::Capability::Unknown {
                reason: String::new(),
            },
        },
    })
}

fn used(percent: f64, resets_at: u64) -> Option<HarnessUsage> {
    let mut usage = HarnessUsage::empty(UsageState::Reported);
    usage.windows.push(UsageWindow {
        label: "Week".into(),
        used_percent: percent,
        resets_at: Some(resets_at),
        scope: None,
    });
    Some(usage)
}

/// A reset time far ahead, in Unix seconds.
const LATER: u64 = 4_000_000_000;

#[test]
fn a_plain_chat_is_told_what_each_other_harness_needs_before_anything_stops() {
    let f = fixture();
    let ready = [
        known("claude-code", signed(LoginState::SignedIn), None),
        known("codex", signed(LoginState::SignedIn), used(100.0, LATER)),
        known("antigravity", signed(LoginState::SignedIn), None),
    ];
    let offered = choices(&f.workspace, &f.chat, &ChatLive::idle(), &|_| None, &ready).unwrap();
    let [codex, antigravity] = offered.harnesses.as_slice() else {
        panic!("the other two, got {:?}", offered.harnesses);
    };
    assert!(codex.to.agent.is_none() && codex.blocker.is_none() && codex.needs.is_none());
    assert_eq!(codex.to.permission.as_ref().unwrap().id, "own");
    assert_eq!(
        codex.usage,
        Some(HandoverUsage::LimitReached {
            resets_at: Some(LATER)
        })
    );
    // The mode that asks first, though the Harness starts new Chats with another.
    assert_eq!(antigravity.to.permission.as_ref().unwrap().id, "default");
    assert!(
        antigravity
            .permissions
            .iter()
            .any(|choice| choice.id == "full-access")
    );
    assert_eq!(antigravity.usage, Some(HandoverUsage::Unknown));

    let lacking = [
        known("codex", signed(LoginState::SignedOut), used(5.0, LATER)),
        known("antigravity", Some(Inspection::NotInstalled), None),
    ];
    let offered = choices(
        &f.workspace,
        &f.chat,
        &ChatLive::idle(),
        &|_| None,
        &lacking,
    )
    .unwrap();
    let [codex, antigravity] = offered.harnesses.as_slice() else {
        panic!("both, got {:?}", offered.harnesses);
    };
    let needs = codex.needs.as_ref().unwrap();
    assert_eq!(needs.title, "Codex isn't signed in");
    assert!(needs.command.is_some());
    assert_eq!(codex.usage, None);
    let needs = antigravity.needs.as_ref().unwrap();
    assert_eq!(needs.title, "Antigravity isn't installed");
    assert!(needs.help_url.is_some());
}

#[test]
fn the_preview_marks_the_observation_that_supplied_its_account_name() {
    let mut f = fixture();
    let observed = HarnessUsage {
        account: Some("Sample Codex Account".into()),
        identity: Some("sample-observation".into()),
        ..HarnessUsage::empty(UsageState::NotReported)
    };
    let known = [known("codex", signed(LoginState::SignedIn), Some(observed))];
    let reviewed = preview(
        &mut f.workspace,
        PreviewHandoverInput {
            chat_id: f.chat.clone(),
            to: HandoverToInput {
                harness: Some("codex".into()),
                ..HandoverToInput::default()
            },
            edits: Vec::new(),
            text: "Review the change.".into(),
            links: Vec::new(),
        },
        &known,
        &|_| None,
        HandoverDesktopAccess::default(),
    )
    .unwrap();

    assert_eq!(reviewed.to.account.as_deref(), Some("Sample Codex Account"));
    let marker = reviewed.account_review.unwrap();
    assert_eq!(marker.harness, "codex");
    assert_eq!(marker.identity, "sample-observation");
}

#[test]
fn beginning_a_switch_asks_again_and_never_widens_the_permission() {
    let f = fixture();
    let switch = |harness: &str, permission: Option<&str>| BeginHandoverInput {
        request_id: "switch".into(),
        chat_id: f.chat.clone(),
        to: HandoverToInput {
            harness: Some(harness.into()),
            permission: permission.map(str::to_owned),
            ..HandoverToInput::default()
        },
        timing: HandoverTiming::Now,
        cancel_restart: None,
    };
    let signed_out = [known("codex", signed(LoginState::SignedOut), None)];
    let refused = begin_request(&f.workspace, switch("codex", None), &signed_out).unwrap_err();
    assert_eq!(refused.message, "Codex isn't signed in");

    // A limit is shown, not enforced, and what nobody knows yet is no reason either.
    let limited = [known("antigravity", None, used(100.0, LATER))];
    let request = begin_request(&f.workspace, switch("antigravity", None), &limited).unwrap();
    assert_eq!(request.to.permission.as_deref(), Some("default"));
    let chosen = begin_request(
        &f.workspace,
        switch("antigravity", Some("full-access")),
        &limited,
    )
    .unwrap();
    assert_eq!(chosen.to.permission.as_deref(), Some("full-access"));
}

/// A Chat that stopped at a usage limit, with a restart scheduled, offers the switch
/// like any other; beginning asks about the time first, and neither a reached limit
/// nor an unknown quota on the target is a reason against it.
#[test]
fn a_scheduled_restart_is_asked_about_with_its_time_and_quota_never_refuses() {
    let mut f = fixture();
    let restart = f
        .workspace
        .set_chat_continue_at(&f.chat, Some("2099-01-01T00:00:00Z"))
        .unwrap()
        .continue_at
        .unwrap();
    let limited = [
        known("codex", signed(LoginState::SignedIn), used(100.0, LATER)),
        known("antigravity", signed(LoginState::SignedIn), None),
    ];
    let offered = choices(
        &f.workspace,
        &f.chat,
        &ChatLive::idle(),
        &|_| None,
        &limited,
    )
    .unwrap();
    assert_eq!(offered.restart_at.as_deref(), Some(restart.as_str()));
    assert!(offered.harnesses.iter().all(|to| to.blocker.is_none()));

    for (request, harness) in [("one", "codex"), ("two", "antigravity")] {
        let switch = |cancel_restart: Option<String>| BeginHandoverInput {
            request_id: request.into(),
            chat_id: f.chat.clone(),
            to: HandoverToInput {
                harness: Some(harness.into()),
                ..HandoverToInput::default()
            },
            timing: HandoverTiming::Now,
            cancel_restart,
        };
        let asked = begin_request(&f.workspace, switch(None), &limited).unwrap();
        let refused = ChatFailure::from(HostError::Core(
            f.workspace.begin_chat_handover(&asked).unwrap_err(),
        ));
        assert_eq!(refused.code, "restart_scheduled");
        assert_eq!(refused.restart_at.as_deref(), Some(restart.as_str()));
        let agreed = begin_request(&f.workspace, switch(Some(restart.clone())), &limited).unwrap();
        let handover = f.workspace.begin_chat_handover(&agreed).unwrap();
        f.workspace.cancel_chat_handover(&handover.id).unwrap();
    }
}

#[test]
fn a_discussions_chat_is_offered_and_says_where_answers_go() {
    let mut f = fixture();
    let document = f
        .workspace
        .create_document(Some("Spec"), "Payments retry.")
        .unwrap()
        .id;
    let discussion = f
        .workspace
        .start_discussion(
            &ticketd_core::DiscussionSource::document(&document),
            None,
            "Is this safe?",
            None,
        )
        .unwrap()
        .id;
    f.chat = f
        .workspace
        .request_agent(ticketd_core::NewAgentRequest {
            request_id: "question".into(),
            discussion_id: discussion,
            agent_id: f.reviewer.clone(),
            question: "Can it charge twice?".into(),
            excluded: Vec::new(),
            chat: NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        })
        .unwrap()
        .chat_id;

    let offered = f.choices();

    let elsewhere = &offered.agents[0];
    assert!(elsewhere.blocker.is_none());
    assert_eq!(
        elsewhere.notes,
        [
            "Elsewhere's answers stay in this Chat. To have one in the Discussion, ask \
             Elsewhere there."
        ]
    );
}

#[test]
fn an_advisers_chat_says_where_the_answer_goes_and_who_may_give_it() {
    let mut f = fixture();
    let lead = f
        .workspace
        .create_agent(AgentChanges {
            name: Some("Lead".into()),
            advisers: Some(vec![f.reviewer.clone()]),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let asking = f.chat.clone();
    f.workspace
        .set_chat_participant(&asking, Some(&lead))
        .unwrap();
    let message = f
        .workspace
        .save_chat_input(Some("work"), &asking, "Check retries.")
        .unwrap()
        .id;
    f.workspace
        .record_chat_submission(
            &asking,
            &message,
            "leading",
            ticketd_core::ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    f.workspace
        .record_chat_observations(
            &asking,
            vec![ticketd_core::ChatObservation::TurnStarted {
                turn_id: "turn".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    f.workspace
        .request_advice(ticketd_core::NewAdvice {
            request_id: "advice".into(),
            lead_chat_id: asking,
            adviser: f.reviewer.clone(),
            question: "Is it safe?".into(),
        })
        .unwrap();
    f.chat = f
        .workspace
        .dispatch_advice(chrono::Utc::now().timestamp_millis(), 600_000, |_| false)
        .unwrap()
        .remove(0)
        .chat_id;

    let offered = f.choices();

    let elsewhere = offered
        .agents
        .iter()
        .find(|choice| {
            choice
                .to
                .agent
                .as_ref()
                .is_some_and(|agent| agent.name == "Elsewhere")
        })
        .unwrap();
    assert!(
        serde_json::to_string(&elsewhere.blocker)
            .unwrap()
            .contains("may not ask Elsewhere"),
        "{:?}",
        elsewhere.notes
    );
    assert_eq!(elsewhere.notes, ["The answer still goes back to Lead."]);
}
