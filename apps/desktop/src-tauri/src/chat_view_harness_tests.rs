//! A Chat's earlier work reads, and is named, as the Harness that did it.

use serde_json::{Value, json};
use ticketd_chat_host::{ChatLive, ProblemKind, TurnEnding};
use ticketd_core::{
    BackgroundTaskKind, BackgroundTaskState, ChatObservation, ChatSessionOrigin, ChatSnapshot,
    ChatToolState, NewChat, Workspace,
};

use super::{Surroundings, Tracker, chat_state, items};

fn started(turn: &str) -> ChatObservation {
    ChatObservation::TurnStarted {
        turn_id: turn.into(),
        native_turn_id: None,
        origin: None,
        harness: Some("codex".into()),
        native_session_id: Some("thread".into()),
    }
}

fn tool(id: &str, name: &str, input: &str) -> ChatObservation {
    ChatObservation::Tool {
        tool_id: id.into(),
        turn_id: Some("first".into()),
        owner: ticketd_core::ChatOwner::Main,
        name: name.into(),
        input: input.into(),
        state: ChatToolState::Completed,
        output: None,
    }
}

/// What Codex did in a Chat that has since moved to Claude Code.
fn moved_chat() -> (tempfile::TempDir, ChatSnapshot) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let edit = json!({"type": "fileChange", "changes": [{"path": "/work/a.txt", "kind": {"type": "update"}}]});
    workspace
        .record_chat_observations(
            &chat,
            vec![
                ChatObservation::SessionIdentified {
                    native_session_id: "thread".into(),
                    origin: ChatSessionOrigin::FreshSession,
                    harness: Some("codex".into()),
                    turns: Vec::new(),
                },
                started("first"),
                tool("context", super::CONTEXT_RECORD_NAME, "Read the ticket"),
                tool("edit", "Edit /work/a.txt", &edit.to_string()),
                ChatObservation::SubAgentStarted {
                    native_id: "helper".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: Some("first".into()),
                    native_run_id: None,
                    background: false,
                    payload: r#"{"description":"Look around"}"#.into(),
                },
                ChatObservation::BackgroundTaskStarted {
                    native_id: "watch".into(),
                    run_id: None,
                    kind: BackgroundTaskKind::Command,
                    owner: None,
                    tool_id: None,
                    turn_id: Some("first".into()),
                    title: None,
                    command: Some("npm test".into()),
                    output_file: Some("/work/log".into()),
                },
                ChatObservation::BackgroundTaskEnded {
                    native_id: "watch".into(),
                    run_id: None,
                    state: BackgroundTaskState::Completed,
                    stopped_by: None,
                    stop_reason: None,
                    summary: None,
                    detail: None,
                    exit_code: Some(0),
                    output_file: None,
                },
                ChatObservation::TurnModel {
                    turn_id: "first".into(),
                    model: "Model A".into(),
                },
                TurnEnding::ContactLost(Some("pipe closed".into())).observation("first".into()),
                started("second"),
                TurnEnding::Failed {
                    kind: ProblemKind::QuotaExhausted,
                    message: None,
                    resets_at: None,
                }
                .observation("second".into()),
            ],
        )
        .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE chats SET harness = 'claude-code'", [])
        .unwrap();
    let snapshot = workspace.chat_snapshot(&chat, 100).unwrap();
    (dir, snapshot)
}

#[test]
fn each_part_of_the_history_is_read_and_named_by_the_harness_that_did_it() {
    let (_dir, snapshot) = moved_chat();
    let chat = &snapshot.chat;
    let live = ChatLive::idle();
    let mut tracker = Tracker::from_snapshot(&snapshot.items, &snapshot.sub_agents)
        .with_turn_harnesses(&snapshot.turn_harnesses)
        .with_background_tasks(&snapshot.background_tasks);
    tracker.tally_steps(chat);

    let rows: Vec<Value> = snapshot
        .items
        .iter()
        .flat_map(|record| items(record, chat, &live, None, &tracker))
        .map(|item| serde_json::to_value(item).unwrap())
        .collect();
    let steps: Vec<&Value> = rows
        .iter()
        .filter_map(|row| row["steps"].as_array())
        .flatten()
        .collect();
    // Every Turn says who wrote it, the sub-agent's own run too.
    let writers: Vec<&Value> = rows
        .iter()
        .filter(|row| row["kind"] == "turn")
        .map(|row| &row["harness"])
        .collect();
    assert_eq!(writers, vec![&json!({"id": "codex", "name": "Codex"}); 3]);
    // The main Turn names its model too; one that was never told has none.
    let models: Vec<&str> = rows
        .iter()
        .filter(|row| row["kind"] == "turn")
        .filter_map(|row| row["model"].as_str())
        .collect();
    assert_eq!(models, ["Model A"]);
    assert_eq!(steps[0]["target"], "ticketd gave Codex this Chat's context");
    // Only Codex's reader knows this record as a file edit.
    assert_eq!(steps[1]["kind"], "edit");
    let said: Vec<&str> = rows
        .iter()
        .filter_map(|row| row["message"].as_str())
        .collect();
    assert!(
        said.contains(&"Continued in a fresh Codex session."),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|message| message.starts_with("Contact with Codex was lost")),
        "{said:?}"
    );

    let state =
        serde_json::to_value(chat_state(chat, &live, &tracker, &Surroundings::default())).unwrap();
    assert_eq!(state["harness"]["name"], "Claude Code");
    let problem = state["problem"]["title"].as_str().unwrap();
    assert!(problem.starts_with("Codex "), "{problem}");

    // Codex cannot resume a sub-agent and names no log file; Claude Code does both.
    let sub_agent = serde_json::to_value(tracker.sub_agent_views(chat, &live)).unwrap();
    assert_eq!(sub_agent[0]["capabilities"]["resume"], false);
    assert_ne!(
        snapshot.background_tasks[0].state,
        BackgroundTaskState::Running
    );
    let tasks = serde_json::to_value(tracker.background_task_views(chat)).unwrap();
    assert_eq!(tasks[0]["output_source"], "none");
    assert_eq!(tasks[0]["harness_name"], "Codex");
}
