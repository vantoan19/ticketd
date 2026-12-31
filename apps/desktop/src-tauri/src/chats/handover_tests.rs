#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

//! What a person is offered and told while handing a Chat off.

use ticketd_chat_host::ChatLive;
use ticketd_core::{AgentChanges, AgentHarness, NewChat, RunsWith};

use super::*;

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
        }
    }

    fn choices(&self) -> HandoverChoices {
        choices(&self.workspace, &self.chat, &ChatLive::idle(), &|_| None).unwrap()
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
    let blocker = elsewhere.blocker.as_ref().unwrap();
    assert_eq!(blocker.code, HandoverBlockerCode::OtherHarness);
    assert!(blocker.sentence.contains("Harness"), "{}", blocker.sentence);
    assert!(reviewer.blocker.is_none());
    assert!(reviewer.to.permission.is_some(), "what it may do is said");
}

#[test]
fn beginning_writes_the_asking_permission_and_can_be_repeated_but_not_doubled() {
    let mut f = fixture();
    let request = begin_request(&f.workspace, f.input("first", None)).unwrap();
    assert_eq!(request.to.permission.as_deref(), Some("default"));
    let chosen = begin_request(&f.workspace, f.input("other", Some("plan"))).unwrap();
    assert_eq!(chosen.to.permission.as_deref(), Some("plan"));
    f.workspace.begin_chat_handover(&request).unwrap();

    // The same click again is the same handoff; another one is refused in words.
    assert_eq!(
        begin_request(&f.workspace, f.input("first", None)).unwrap(),
        request
    );
    let refused = begin_request(&f.workspace, f.input("second", None)).unwrap_err();
    assert!(
        refused.message.contains("Finish or cancel it first"),
        "{refused:?}"
    );

    let id = f.workspace.open_chat_handover(&f.chat).unwrap().unwrap().id;
    f.workspace
        .save_chat_handover_draft(&id, "Check the retry.")
        .unwrap();
    let view = review(&f.workspace, &id, |_| ChatLive::idle(), &|_| None).unwrap();
    assert_eq!(view.draft, "Check the retry.");
    assert_eq!(view.to.agent.unwrap().name, "Reviewer");
    assert!(!view.review.parts.is_empty());
}

#[test]
fn a_review_that_changed_is_answered_with_the_parts_that_did() {
    let changed = continued::<()>(Err(HostError::Core(ticketd_core::Error::HandoverChanged {
        changed: vec!["account".into()],
    })))
    .unwrap();
    assert_eq!(
        serde_json::to_value(changed).unwrap(),
        serde_json::json!({ "outcome": "changed", "changed": ["account"] })
    );
    assert_eq!(continued(Ok(())).unwrap(), HandoverContinued::Sent);
}
