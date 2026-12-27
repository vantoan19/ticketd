//! Batched Whiteboard writes, as the CLI makes them.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    BoardOperation, Error, InstructionMode, InstructionTopic, SCRATCHPAD_BOARD_ID, SyncKind,
    Workspace, WriteRequest, WriteResult,
};

use crate::support::sync_desks::Devices;

fn workspace(directory: &tempfile::TempDir) -> Workspace {
    Workspace::open(directory.path().join("workspace.sqlite")).unwrap()
}

fn operations(json: serde_json::Value) -> Vec<BoardOperation> {
    serde_json::from_value(json).unwrap()
}

fn request(json: serde_json::Value, agent: Option<&str>) -> WriteRequest {
    WriteRequest::BoardBatch {
        operations: operations(json),
        agent: agent.map(str::to_owned),
    }
}

#[test]
fn a_batch_is_saved_whole_once_and_marked_as_the_agents() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let batch = serde_json::json!([
        {"operation": "create_board", "name": "ideas", "title": "Ideas"},
        {"operation": "add", "name": "a", "board": "$ideas", "body": "Kraft paper", "color": "teal", "tags": ["paper"]},
        {"operation": "add", "name": "b", "board": "$ideas", "body": "Ask the mill"},
        {"operation": "group", "name": "g", "notes": ["$a", "$b"], "title": "Stock"},
        {"operation": "add", "name": "c", "board": "$ideas", "body": "Price it", "x": 900, "y": 500},
        {"operation": "change", "note": "$c", "group": "$g"},
        {"operation": "connect", "from": "$a", "to": "$b"},
    ]);
    let first = workspace
        .write_from_cli(Some("batch-1"), request(batch.clone(), Some("claude-code")))
        .unwrap();
    let again = workspace
        .write_from_cli(Some("batch-1"), request(batch, Some("claude-code")))
        .unwrap();
    assert_eq!(first, again);
    let WriteResult::BoardBatch(results) = first else {
        panic!("not a board batch")
    };
    let board = results[0].board.clone().unwrap();
    let notes = workspace.board_notes(&board).unwrap();
    assert_eq!(notes.len(), 3);
    assert!(
        notes
            .iter()
            .all(|note| note.author.as_deref() == Some("claude-code"))
    );
    assert_eq!(notes[0].color.as_deref(), Some("teal"));
    assert_eq!(notes[0].tags, ["paper"]);
    assert_eq!(notes[0].connects, [notes[1].id.clone()]);
    // Free places, side by side, not on top of each other.
    assert_eq!(
        ((notes[0].x, notes[0].y), (notes[1].x, notes[1].y)),
        ((84, 64), (348, 64))
    );
    let groups = workspace.board_groups(&board).unwrap();
    assert_eq!(groups[0].name, "Stock");
    assert!(
        notes
            .iter()
            .all(|note| note.group.as_ref() == Some(&groups[0].id))
    );
}

#[test]
fn a_failing_operation_saves_nothing_and_says_what_to_do() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = workspace.create_note("Old text").unwrap();
    let error = workspace
        .write_from_cli(
            None,
            request(
                serde_json::json!([
                    {"operation": "add", "board": SCRATCHPAD_BOARD_ID, "body": "Another"},
                    {"operation": "change", "note": note.id, "body": "New", "was": "Stale"},
                ]),
                None,
            ),
        )
        .unwrap_err();
    assert_eq!(error.kind(), Error::NoteChanged.kind());
    let message = error.to_string();
    assert!(message.starts_with("batch operation 1:"), "{message}");
    assert!(
        message.contains(&format!("ticketd board note {}", note.id)),
        "{message}"
    );
    assert_eq!(workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap().len(), 1);
}

#[test]
fn trash_restore_and_the_rules_of_a_board_hold() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = workspace.create_note("Keep me").unwrap();
    let id = note.id.clone();
    // As if a Chat had written it first.
    rusqlite::Connection::open(directory.path().join("workspace.sqlite"))
        .unwrap()
        .execute(
            "INSERT INTO note_chat_origins (note_id, chat_id) VALUES (?1, 'chat-x')",
            [&id],
        )
        .unwrap();
    let mut run = |json: serde_json::Value| {
        workspace
            .write_from_cli(None, request(json, Some("codex")))
            .map(|_| workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap())
    };
    assert!(
        run(serde_json::json!([{"operation": "trash", "notes": [id]}]))
            .unwrap()
            .is_empty()
    );
    let restored = run(serde_json::json!([{"operation": "restore", "notes": [id]}])).unwrap();
    // A person's note stays theirs until an agent rewrites its text.
    assert_eq!(restored[0].author, None);
    let moved = run(serde_json::json!([{"operation": "change", "note": id, "x": 5}])).unwrap();
    assert_eq!((moved[0].x, moved[0].author.clone()), (5, None));
    let rewritten = run(
        serde_json::json!([{"operation": "change", "note": id, "body": "Mine", "was": "Keep me"}]),
    )
    .unwrap();
    assert_eq!(rewritten[0].author.as_deref(), Some("codex"));
    // Written outside a Chat, so no Chat wrote it, whatever wrote it before.
    assert_eq!(rewritten[0].chat_id, None);
    for refused in [
        serde_json::json!([]),
        serde_json::json!([{"operation": "add", "board": SCRATCHPAD_BOARD_ID, "body": "x", "x": 1}]),
        serde_json::json!([{"operation": "change", "note": id, "group": "nope"}]),
        serde_json::json!([{"operation": "rename_board", "board": SCRATCHPAD_BOARD_ID, "title": "x"}]),
    ] {
        assert!(run(refused.clone()).is_err(), "{refused}");
    }
    // Undo's own write is not the command line's.
    assert!(
        workspace
            .write_from_cli(
                None,
                WriteRequest::SetNoteWithdrawn {
                    id,
                    withdrawn: true
                }
            )
            .is_err()
    );
}

#[test]
fn a_batch_moves_notes_to_a_board_it_makes() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = workspace.create_note("Going").unwrap();
    let batch = serde_json::json!([
        {"operation": "create_board", "name": "b", "title": "Later"},
        {"operation": "move", "notes": [note.id], "board": "$b"},
    ]);
    let WriteResult::BoardBatch(results) = workspace
        .write_from_cli(None, request(batch, Some("codex")))
        .unwrap()
    else {
        panic!("not a board batch")
    };
    let board = results[0].board.clone().unwrap();
    let moved = workspace.note(&note.id).unwrap();
    assert_eq!(moved.board_id, board);
    // Moving a note is not writing it.
    assert_eq!(moved.author, None);
}

/// Whiteboards is an instructions topic of the Workspace and of a Project, and
/// its file says a format an earlier ticketd leaves alone.
#[test]
fn whiteboard_instructions_reach_the_other_desktop_in_a_format_of_their_own() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let first = &mut devices.workspaces[0];
    let folder = tempfile::tempdir().unwrap();
    let project = first
        .create_project("Website", folder.path().to_str().unwrap())
        .unwrap();
    let topic = InstructionTopic::Whiteboards;
    let WriteResult::Document(shared) = first
        .write(None, WriteRequest::CreateTopicInstructions { topic })
        .unwrap()
    else {
        panic!("not a Document")
    };
    first
        .create_project_topic_instructions(&project.id, topic, "Ours", InstructionMode::Replace)
        .unwrap();
    let file = first
        .export_sync_record(SyncKind::Document, &shared.id)
        .unwrap()
        .to_markdown();
    assert!(file.contains("\nformat: 19\n"), "{file}");
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
    let second = &devices.workspaces[1];
    let effective = second
        .effective_topic_instructions(Some(&project.id), topic)
        .unwrap();
    assert_eq!(effective.project.unwrap().body, "Ours");
    assert_eq!(
        second.topic_instructions(topic).unwrap().unwrap().id,
        shared.id
    );
}
