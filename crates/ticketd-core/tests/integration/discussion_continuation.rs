#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! A discussion with Agent replies on a desktop that does not hold their history: after
//! sync, or after a restore. Nothing starts until the person sends, and that send begins
//! a fresh Chat with the visible thread.

use ticketd_core::sync::remote::{RemoteKey, RemoteKind};
use ticketd_core::{
    Addressing, AgentChanges, AgentRequest, AgentRequestState, ChatObservation, ChatOwner,
    ChatSubmissionIntent, ChatTurnState, DiscussionHistory, DiscussionSource, NewAgentRequest,
    NewChat, Workspace,
};

use crate::support::sync_desks::Devices;

const ANSWER: &str = "Saved that preference: [memory](ticketd://memory/8f1c).";
const PREFERENCE: &str = "Always answer in bullets.";

/// A discussion a saved Agent has answered once, on the desktop `workspace`.
struct Answered {
    discussion: String,
    agent: String,
    chat: String,
}

fn draft(id: &str, discussion: &str, agent: &str, question: &str) -> NewAgentRequest {
    NewAgentRequest {
        request_id: id.into(),
        discussion_id: discussion.into(),
        agent_id: agent.into(),
        question: question.into(),
        excluded: Vec::new(),
        chat: NewChat {
            title: None,
            harness: "codex".into(),
            execution_folder: "/work/here".into(),
            folder_managed: false,
            links: Vec::new(),
        },
    }
}

/// What the Chat Host does with a request, returning what it was told to supply.
fn hand_over(workspace: &mut Workspace, request: &AgentRequest, question: &str) -> Addressing {
    let chat = &request.chat_id;
    let message = workspace
        .save_chat_input(Some(&request.id), chat, question)
        .unwrap();
    let addressing = workspace.address_chat_input(chat, &message.id).unwrap();
    if let Addressing::Addressed(input) = &addressing {
        let attempt = format!("attempt-{}", request.id);
        workspace
            .record_chat_submission(chat, &message.id, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        workspace
            .record_chat_context_receipt(chat, &attempt, None, input)
            .unwrap();
    }
    addressing
}

fn answered(workspace: &mut Workspace) -> Answered {
    let document = workspace
        .create_document(Some("Spec"), "Payments retry automatically.")
        .unwrap()
        .id;
    let discussion = workspace
        .start_discussion(
            &DiscussionSource::document(&document),
            None,
            "Is this safe?",
            None,
        )
        .unwrap()
        .id;
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            preferences: Some(PREFERENCE.into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let request = workspace
        .request_agent(draft(
            "request-1",
            &discussion,
            &agent,
            "Can it charge twice?",
        ))
        .unwrap();
    hand_over(workspace, &request, "Can it charge twice?");
    let turn = "turn-1".to_owned();
    workspace
        .record_chat_observations(
            &request.chat_id,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: turn.clone(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt-request-1".into(),
                    turn_id: turn.clone(),
                },
                ChatObservation::AssistantText {
                    message_id: "answer-1".into(),
                    turn_id: Some(turn.clone()),
                    owner: ChatOwner::Main,
                    text: ANSWER.into(),
                    complete: true,
                },
                ChatObservation::TurnEnded {
                    turn_id: turn,
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(workspace.publish_agent_answers().unwrap().len(), 1);
    Answered {
        discussion,
        agent,
        chat: request.chat_id,
    }
}

fn history(workspace: &Workspace, discussion: &str) -> DiscussionHistory {
    workspace.discussion_history(discussion).unwrap()
}

/// The visible thread a send would supply, if any.
fn thread_section(addressing: &Addressing) -> Option<String> {
    let Addressing::Addressed(input) = addressing else {
        panic!("expected an addressed input: {addressing:?}");
    };
    input
        .sections
        .iter()
        .find(|section| section.id.ends_with(":thread"))
        .map(|section| section.body.clone())
}

#[test]
fn a_second_desktop_shows_the_published_reply_and_holds_no_way_to_run_it() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let there = answered(&mut devices.workspaces[0]);
    assert_eq!(
        history(&devices.workspaces[0], &there.discussion),
        DiscussionHistory::Here
    );
    devices.sync(0);
    devices.sync(1);

    let b = &devices.workspaces[1];
    let thread = b.discussion(&there.discussion, 50, 0).unwrap();
    assert_eq!(thread.entries.last().unwrap().body, ANSWER);
    assert_eq!(
        history(b, &there.discussion),
        DiscussionHistory::NotOnThisComputer
    );
    assert_eq!(b.discussion_chat(&there.discussion).unwrap(), None);
    assert!(b.agent_requests(&there.discussion).unwrap().is_empty());
    assert!(
        b.list_chats(ticketd_core::ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );
    let file = String::from_utf8(
        devices
            .desks
            .file(&RemoteKey::new(RemoteKind::Discussion, &there.discussion))
            .1,
    )
    .unwrap();
    for local in [there.chat.as_str(), "request-1", "/work/here", PREFERENCE] {
        assert!(!file.contains(local), "{local}: {file}");
    }
}

#[test]
fn continuing_on_another_desktop_is_an_explicit_send_with_the_visible_thread() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let there = answered(&mut devices.workspaces[0]);
    devices.sync(0);
    devices.sync(1);
    let b = &mut devices.workspaces[1];

    let preview = b
        .preview_agent_context(&there.discussion, &there.agent, "Still true?", &[])
        .unwrap();
    let previewed = preview
        .iter()
        .find(|section| section.id == format!("discussion:{}:thread", there.discussion))
        .expect("the thread is shown before it is sent");
    assert!(
        previewed.body.contains("Is this safe?"),
        "{}",
        previewed.body
    );
    assert!(previewed.body.contains(ANSWER), "{}", previewed.body);

    let request = b
        .request_agent(draft(
            "request-b",
            &there.discussion,
            &there.agent,
            "Still true?",
        ))
        .unwrap();
    assert_ne!(request.chat_id, there.chat);
    let sent = hand_over(b, &request, "Still true?");
    assert_eq!(thread_section(&sent).as_ref(), Some(&previewed.body));
    assert_eq!(history(b, &there.discussion), DiscussionHistory::Here);

    // The new Chat holds the thread now.
    let next = b
        .request_agent(draft(
            "request-c",
            &there.discussion,
            &there.agent,
            "And later?",
        ))
        .unwrap();
    assert_eq!(next.chat_id, request.chat_id);
    assert_eq!(thread_section(&hand_over(b, &next, "And later?")), None);
}

#[test]
fn a_restored_conversation_continues_only_in_a_fresh_chat() {
    let directory = tempfile::tempdir().unwrap();
    let mut before = Workspace::open(directory.path().join("before.sqlite3")).unwrap();
    let there = answered(&mut before);
    let waiting = before
        .request_agent(draft(
            "request-2",
            &there.discussion,
            &there.agent,
            "Refunds?",
        ))
        .unwrap();
    before
        .save_chat_input(Some(&waiting.id), &waiting.chat_id, "Refunds?")
        .unwrap();
    let backup = directory.path().join("backup.ticketd-backup");
    before.backup(&backup).unwrap();
    let restored = directory.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let mut after = Workspace::open(restored).unwrap();

    assert_eq!(
        history(&after, &there.discussion),
        DiscussionHistory::Restored
    );
    // The input saved before the backup is not sent into a session of unknown history.
    let message = after
        .save_chat_input(Some(&waiting.id), &waiting.chat_id, "Refunds?")
        .unwrap();
    assert!(matches!(
        after
            .address_chat_input(&waiting.chat_id, &message.id)
            .unwrap(),
        Addressing::Held { .. }
    ));
    assert_eq!(
        after.agent_requests(&there.discussion).unwrap()[1].state,
        AgentRequestState::Stopped
    );
    assert!(after.publish_agent_answers().unwrap().is_empty());

    let fresh = after
        .request_agent(draft(
            "request-3",
            &there.discussion,
            &there.agent,
            "Again?",
        ))
        .unwrap();
    assert_ne!(fresh.chat_id, there.chat);
    assert!(thread_section(&hand_over(&mut after, &fresh, "Again?")).is_some());
    assert_eq!(history(&after, &there.discussion), DiscussionHistory::Here);
}

#[test]
fn syncing_an_asked_discussion_never_starts_or_repeats_the_request() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let there = answered(&mut devices.workspaces[0]);
    // A second question is still waiting when the discussion leaves this desktop.
    let waiting = devices.workspaces[0]
        .request_agent(draft(
            "request-2",
            &there.discussion,
            &there.agent,
            "Refunds?",
        ))
        .unwrap();
    let local = |devices: &Devices, device: usize| {
        let database = devices.desks.directory.path().join(&devices.names[device]);
        let connection = rusqlite::Connection::open(database).unwrap();
        [
            "agent_requests",
            "discussion_chats",
            "chat_agent_requests",
            "discussion_change_requests",
            "advice_requests",
            "advice_attempts",
            "chat_session_resets",
            "chats",
            "chat_messages",
            "chat_turns",
            "chat_submission_attempts",
            "chat_context_receipts",
        ]
        .map(|table| {
            connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap()
        })
    };
    let before = local(&devices, 0);
    for device in [0, 1, 0, 1] {
        devices.sync(device);
        assert!(
            devices.workspaces[device]
                .publish_agent_answers()
                .unwrap()
                .is_empty()
        );
    }
    devices.workspaces[1]
        .reply_to_discussion(&there.discussion, None, "Seen on the other desktop.", None)
        .unwrap();
    for device in [1, 0] {
        devices.sync(device);
    }

    assert_eq!(local(&devices, 1), [0; 12]);
    assert_eq!(local(&devices, 0), before);
    let asked = devices.workspaces[0]
        .agent_requests(&there.discussion)
        .unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].id, waiting.id);
    assert_eq!(asked[1].state, AgentRequestState::Waiting);
    let file = String::from_utf8(
        devices
            .desks
            .file(&RemoteKey::new(RemoteKind::Discussion, &there.discussion))
            .1,
    )
    .unwrap();
    assert!(!file.contains("request-2"), "{file}");
    assert!(!file.contains(&waiting.chat_id), "{file}");
}

#[test]
fn an_agent_is_given_what_the_discussion_gained_since_it_was_last_asked() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("ticketd.sqlite3")).unwrap();
    let there = answered(&mut workspace);
    let payments = workspace
        .create_agent(AgentChanges {
            name: Some("Payments".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;

    let question = "Who is charged?";
    let preview = workspace
        .preview_agent_context(&there.discussion, &payments, question, &[])
        .unwrap();
    let request = workspace
        .request_agent(draft("request-2", &there.discussion, &payments, question))
        .unwrap();
    assert_eq!(request.chat_id, there.chat, "both run with one Chat app");
    let given = thread_section(&hand_over(&mut workspace, &request, question)).unwrap();
    for said in ["Is this safe?", "Can it charge twice?", ANSWER] {
        assert!(given.contains(said), "{said}: {given}");
    }
    assert!(!given.contains(question), "{given}");
    assert!(preview.iter().any(|section| section.body == given));

    workspace
        .reply_to_discussion(&there.discussion, None, "Only cards.", None)
        .unwrap();
    // Comments are in the order of their times, which a coarse clock can make equal.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let back = workspace
        .request_agent(draft("request-3", &there.discussion, &there.agent, "Now?"))
        .unwrap();
    let given = thread_section(&hand_over(&mut workspace, &back, "Now?")).unwrap();
    for said in [question, "Only cards."] {
        assert!(given.contains(said), "{said}: {given}");
    }
    for known in ["Is this safe?", "Can it charge twice?", ANSWER] {
        assert!(!given.contains(known), "{known}: {given}");
    }
}
