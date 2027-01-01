use std::collections::HashMap;

use serde_json::json;
use ticketd_chat_host::ChatLive;
use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, Chat, ChatDelivery, ChatItem, ChatMessage,
    ChatOwner, ChatRole, ChatSubmissionAttempt, ChatSubmissionIntent, HandoverDivider,
    HandoverPhase, HandoverSide, HandoverTiming, HandoverTo, NewChat, RunsWith, Workspace,
};

use super::{now, pending, place_before, record_of};
use crate::chat_view::{Item, Tracker, items};

fn chat() -> (tempfile::TempDir, Chat) {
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
        .unwrap();
    (dir, chat)
}

fn said(id: &str, position: i64, handover: Option<HandoverDivider>) -> ChatItem {
    ChatItem::Message(ChatMessage {
        id: id.into(),
        position,
        role: ChatRole::User,
        text: "Check the retry".into(),
        attachments: Vec::new(),
        complete: true,
        turn_id: None,
        owner: ChatOwner::Main,
        native_sub_agent_run_id: None,
        queued: false,
        editing: false,
        requires_link_context: false,
        note: None,
        attempts: vec![ChatSubmissionAttempt {
            id: "attempt".into(),
            intent: ChatSubmissionIntent::NewTurn,
            delivery: ChatDelivery::Acknowledged,
            turn_id: None,
            detail: None,
            decision: None,
            recorded_at: "2027-01-01T00:00:00.000Z".into(),
        }],
        created_at: "2027-01-01T00:00:00.000Z".into(),
        handover: handover.map(Box::new),
        held: false,
    })
}

fn to_reviewer() -> HandoverDivider {
    HandoverDivider {
        handover_id: "h".into(),
        outcome: ticketd_core::HandoverOutcome::Accepted,
        at: "2027-01-01T00:00:01.000Z".into(),
        from: HandoverSide {
            agent_id: None,
            agent_name: None,
            harness: "claude-code".into(),
        },
        to: HandoverSide {
            agent_id: Some("a".into()),
            agent_name: Some("Reviewer".into()),
            harness: "codex".into(),
        },
        sections: 3,
    }
}

fn rows(record: &ChatItem, chat: &Chat) -> Vec<Item> {
    items(record, chat, &ChatLive::idle(), None, &Tracker::default())
}

#[test]
fn the_line_where_the_work_changed_hands_stands_right_before_its_message() {
    let (_dir, chat) = chat();
    let shown = rows(&said("m", 3, Some(to_reviewer())), &chat);

    let [divider, message] = shown.as_slice() else {
        panic!("expected the divider and the message, got {shown:?}");
    };
    assert_eq!(
        serde_json::to_value(divider).unwrap(),
        json!({
            "kind": "handover",
            "id": "handover:m",
            "at": "2027-01-01T00:00:01.000Z",
            "handover_id": "h",
            "from": { "harness": { "id": "claude-code", "name": "Claude Code" } },
            "to": {
                "agent": { "id": "a", "name": "Reviewer" },
                "harness": { "id": "codex", "name": "Codex" },
            },
            "parts": 3,
        })
    );
    assert_eq!(message.id(), "m");
    // Reading through the line reads through the message it belongs to.
    assert_eq!(record_of(divider.id()), "m");
}

#[test]
fn a_message_nobody_can_confirm_says_so_and_gets_no_line() {
    let (_dir, chat) = chat();
    let mut divider = to_reviewer();
    divider.outcome = ticketd_core::HandoverOutcome::SetAside;

    let shown = rows(&said("m", 3, Some(divider)), &chat);

    let [message] = shown.as_slice() else {
        panic!("expected only the message, got {shown:?}");
    };
    let message = serde_json::to_value(message).unwrap();
    assert_eq!(message["handoff"]["set_aside"], true);
    assert_eq!(message["handoff"]["to"]["agent"]["name"], "Reviewer");
}

#[test]
fn an_accepted_message_joins_an_open_view_before_what_already_followed_it() {
    let (_dir, chat) = chat();
    let later = said("later", 9, None);
    let records = HashMap::from([
        ("earlier".to_owned(), said("earlier", 1, None)),
        ("m".to_owned(), said("m", 3, Some(to_reviewer()))),
        ("later".to_owned(), later),
    ]);
    let mut on_show = HashMap::from([("earlier".to_owned(), ()), ("later".to_owned(), ())]);
    let place = |item: &Item, on_show: &HashMap<String, ()>| {
        place_before(item, &records, on_show, |row| rows(row, &chat))
    };

    for item in rows(&records["m"], &chat) {
        assert_eq!(place(&item, &on_show).as_deref(), Some("later"));
        on_show.insert(item.id().to_owned(), ());
        // Once on show, a change to it keeps its place.
        assert_eq!(place(&item, &on_show), None);
    }
    // Any other message is appended as before.
    on_show.remove("earlier");
    let other = rows(&records["earlier"], &chat).remove(0);
    assert_eq!(place(&other, &on_show), None);
}

#[test]
fn an_open_handoff_says_who_has_the_chat_and_who_gets_it() {
    let (dir, chat) = chat();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let reviewer = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("Review it.".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: Some("opus".into()),
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    assert_eq!(pending(&workspace, &chat, &|_| None).unwrap(), None);
    workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "handoff".into(),
            chat_id: chat.id.clone(),
            to: HandoverTo {
                agent_id: Some(reviewer),
                permission: Some("default".into()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::AfterTurn,
        })
        .unwrap();

    let chat = workspace.chat(&chat.id).unwrap();
    let saved = pending(&workspace, &chat, &|_| None).unwrap().unwrap();
    let state = now(&saved, &chat, &ChatLive::idle());

    assert_eq!(
        (state.phase, state.timing),
        (HandoverPhase::Waiting, HandoverTiming::AfterTurn)
    );
    assert!(!state.running);
    assert_eq!((state.ended, state.draft_revision), (None, 0));
    assert_eq!(state.from.agent, None);
    assert_eq!(state.from.harness.name, "Claude Code");
    assert_eq!(state.to.agent.as_ref().unwrap().name, "Reviewer");
    assert_eq!(state.to.model.as_deref(), Some("opus"));
    let permission = state.to.permission.as_ref().unwrap();
    assert_eq!(permission.id, "default");
    assert_ne!(permission.label, "default", "the composer's name for it");
    // Words that were not sent are not on their way.
    assert_eq!(
        (state.instruction.as_deref(), state.sent_at.as_deref()),
        (None, None)
    );
}
