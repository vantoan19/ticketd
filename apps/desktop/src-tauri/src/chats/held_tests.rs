#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

//! What the window is told about the messages a handoff left waiting.

use serde_json::json;
use ticketd_chat_host::ChatLive;
use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, ChatDispatch, ChatObservation, ChatSessionOrigin,
    ChatSubmissionIntent, ContinueHandover, HandoverTiming, HandoverTo, NewChat, RunsWith,
    SendHandover,
};

use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
}

/// A Chat handed to Reviewer while `waiting` was in its Queue.
fn handed_over(waiting: &str) -> (Fixture, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let reviewer = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("Review it.".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let message = workspace.save_chat_input(None, &chat, waiting).unwrap().id;
    let handover = workspace
        .send_chat_handover(&SendHandover {
            begin: BeginHandover {
                cancel_restart: None,
                request_id: "begin".into(),
                chat_id: chat.clone(),
                to: HandoverTo {
                    agent_id: Some(reviewer),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::Now,
            },
            text: "Take over.".into(),
            files: Vec::new(),
            left_out: Vec::new(),
            edits: Vec::new(),
            account: None,
            links: Vec::new(),
            desktop_access: Default::default(),
        })
        .unwrap()
        .id;
    workspace.record_chat_release(&handover).unwrap();
    let claim = ContinueHandover {
        request_id: "claim".into(),
        ..workspace
            .chat_handover_to_claim(&handover)
            .unwrap()
            .unwrap()
    };
    let opening = workspace
        .claim_chat_handover(&claim)
        .unwrap()
        .message_id
        .unwrap();
    workspace
        .record_chat_dispatch(
            &chat,
            &opening,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat,
            vec![
                ChatObservation::SessionIdentified {
                    native_session_id: "session".into(),
                    origin: ChatSessionOrigin::New,
                    harness: None,
                    turns: Vec::new(),
                },
                ChatObservation::SubmissionAcknowledged {
                    attempt_id: "opening".into(),
                },
            ],
        )
        .unwrap();
    (
        Fixture {
            _dir: dir,
            workspace,
            chat,
        },
        message,
    )
}

#[test]
fn a_held_message_is_shown_for_whom_it_was_written() {
    let (f, message) = handed_over("publish the branch");

    let held = held_messages(&f.workspace, &f.chat, &ChatLive::idle()).unwrap();

    assert_eq!(
        serde_json::to_value(&held).unwrap(),
        json!([{
            "id": message,
            "text": "publish the branch",
            "editing": false,
            "to": { "harness": { "id": "claude-code", "name": "Claude Code" } },
            "kind": "message",
        }])
    );

    let mut sending = ChatLive::idle();
    sending.sending.push(message);
    assert_eq!(held_messages(&f.workspace, &f.chat, &sending).unwrap(), []);
}

#[test]
fn an_edit_of_a_held_message_is_not_taken_for_a_removal() {
    let (mut f, message) = handed_over("publish the branch");
    f.workspace
        .confirm_chat_queue_edit(&f.chat, &message, "transfer")
        .unwrap();

    assert!(
        still_editing(&f.workspace, &f.chat)
            .unwrap()
            .contains(&message)
    );
}
