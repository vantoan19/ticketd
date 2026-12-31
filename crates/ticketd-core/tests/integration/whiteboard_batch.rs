//! Batched Whiteboard writes, as the CLI makes them.
#![allow(clippy::unwrap_used, clippy::panic)] // Setup that fails must fail the test.

use ticketd_core::{
    BoardOperation, BoardOperationResult, Chat, ChatAgentChange, ChatObservation,
    ChatSubmissionIntent, ChatTurnState, Error, InstructionMode, InstructionTopic, NewChat,
    NoteChange, NoteMark, RewrittenNote, SCRATCHPAD_BOARD_ID, Status, SyncKind, TicketPatch,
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
                    withdrawn: true,
                    was: None,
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
    let moved = workspace.show_note(&note.id).unwrap();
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

/// A Chat with a connection the command line writes for.
fn chat(directory: &tempfile::TempDir, host: &mut Workspace) -> (Chat, Workspace) {
    let chat = host
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: directory.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let mut command = workspace(directory);
    command.act_for_chat(&chat.id).unwrap();
    (chat, command)
}

fn turn(host: &mut Workspace, chat: &Chat, id: &str, during: impl FnOnce()) {
    let input = host.save_chat_input(None, &chat.id, id).unwrap();
    let attempt = format!("attempt-{id}");
    host.record_chat_submission(&chat.id, &input.id, &attempt, ChatSubmissionIntent::NewTurn)
        .unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::TurnStarted {
                turn_id: id.into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: id.into(),
            },
        ],
    )
    .unwrap();
    during();
    host.record_chat_observations(
        &chat.id,
        vec![ChatObservation::TurnEnded {
            turn_id: id.into(),
            state: ChatTurnState::Completed,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: None,
        }],
    )
    .unwrap();
}

fn run(workspace: &mut Workspace, json: serde_json::Value) -> Vec<BoardOperationResult> {
    match workspace.write_from_cli(None, request(json, None)).unwrap() {
        WriteResult::BoardBatch(results) => results,
        other => panic!("not a board batch: {other:?}"),
    }
}

#[test]
fn a_rewrite_of_a_note_that_changed_goes_beside_it_once() {
    let directory = tempfile::tempdir().unwrap();
    let mut person = workspace(&directory);
    let note = person
        .create_note_tagged("Ask for 300 sheets", vec!["paper".into()])
        .unwrap();
    let batch = serde_json::json!([
        {"operation": "change", "note": note.id, "body": "Get a price", "was": "Ask for 200 sheets"},
    ]);
    let mut agent = workspace(&directory);
    let request = || request(batch.clone(), Some("codex"));
    let WriteResult::BoardBatch(results) = agent.write_from_cli(None, request()).unwrap() else {
        panic!("not a board batch")
    };
    // Again, without a request ID: the note beside is found, not made twice.
    agent.write_from_cli(None, request()).unwrap();

    let notes = person.board_notes(SCRATCHPAD_BOARD_ID).unwrap();
    let [mine, theirs] = notes.as_slice() else {
        panic!("not two notes: {notes:?}")
    };
    assert_eq!(
        (mine.body.as_str(), &mine.author),
        ("Ask for 300 sheets", &None)
    );
    assert_eq!(mine.connects, std::slice::from_ref(&theirs.id));
    assert_eq!(
        (theirs.body.as_str(), theirs.author.as_deref()),
        ("Get a price", Some("codex"))
    );
    assert_eq!(theirs.tags, ["paper"]);
    assert_eq!(results[0].notes[0].id, theirs.id);
    let notice = results[0].notice.as_deref().unwrap();
    assert!(
        notice.contains(&note.id) && notice.contains("beside"),
        "{notice}"
    );
}

#[test]
fn an_agent_says_what_it_rewrote_and_a_persons_edit_takes_its_name_off() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = workspace(&directory);
    let note = host.create_note("Draft").unwrap();
    let (chat, mut command) = chat(&directory, &mut host);
    let change = |body: &str, was: Option<&str>| NoteChange {
        id: note.id.clone(),
        body: Some(body.into()),
        was: was.map(str::to_owned),
        ..Default::default()
    };
    // Every agent path: a command in a Chat cannot overwrite unread text.
    assert!(command.change_notes(vec![change("Blind", None)]).is_err());
    let written = command
        .change_notes(vec![change("Sharper", Some("Draft"))])
        .unwrap();
    assert_eq!(written[0].author.as_deref(), Some("codex"));
    assert_eq!(written[0].chat_id.as_deref(), Some(chat.id.as_str()));
    // Stale through the same path goes beside.
    let two = command
        .change_notes(vec![change("Blunter", Some("Draft"))])
        .unwrap();
    assert_eq!(
        (two[0].body.as_str(), two[1].body.as_str()),
        ("Sharper", "Blunter")
    );

    // Moving it keeps the name; the person's words do not.
    let moved = host
        .change_notes(vec![NoteChange {
            id: note.id.clone(),
            x: Some(500),
            ..Default::default()
        }])
        .unwrap();
    assert_eq!(moved[0].author.as_deref(), Some("codex"));
    let mine = host.change_notes(vec![change("My words", None)]).unwrap();
    assert_eq!(mine[0].author, None);
    assert_eq!(
        host.note_chats(&note.id).unwrap(),
        std::slice::from_ref(&chat.id)
    );
    // Undo gives the text back with its name.
    let back = host
        .change_notes(vec![NoteChange {
            mark: Some(NoteMark {
                author: Some("codex".into()),
                chat_id: Some(chat.id.clone()),
            }),
            ..change("Sharper", Some("My words"))
        }])
        .unwrap();
    assert_eq!(back[0].author.as_deref(), Some("codex"));
}

#[test]
fn an_agents_rewrite_under_the_persons_editor_leaves_their_text_in_place() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = workspace(&directory);
    let note = host.create_note("Draft").unwrap();
    let mut agent = workspace(&directory);
    run_as(
        &mut agent,
        "codex",
        serde_json::json!([
            {"operation": "change", "note": note.id, "body": "Sharper", "was": "Draft"},
        ]),
    );
    let saved = host
        .change_notes(vec![NoteChange {
            id: note.id.clone(),
            body: Some("Mine".into()),
            was: Some("Draft".into()),
            keep_mine: true,
            ..Default::default()
        }])
        .unwrap();
    assert_eq!((saved[0].body.as_str(), &saved[0].author), ("Mine", &None));
    assert_eq!(
        (saved[1].body.as_str(), saved[1].author.as_deref()),
        ("Sharper", Some("codex"))
    );
    assert_eq!(saved[0].connects, [saved[1].id.clone()]);
}

fn run_as(workspace: &mut Workspace, agent: &str, json: serde_json::Value) {
    workspace
        .write_from_cli(None, request(json, Some(agent)))
        .unwrap();
}

#[test]
fn a_turn_says_what_it_added_and_rewrote_on_each_board_after_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = workspace(&directory);
    let note = host.create_note("Long words").unwrap();
    let edited = host.create_note("Moved on").unwrap();
    let (chat, mut command) = chat(&directory, &mut host);
    let mut ids = Vec::new();
    turn(&mut host, &chat, "one", || {
        let added = run(
            &mut command,
            serde_json::json!([
                {"operation": "add", "board": SCRATCHPAD_BOARD_ID, "body": "A"},
                {"operation": "add", "board": SCRATCHPAD_BOARD_ID, "body": "B"},
            ]),
        );
        ids.extend(added.iter().map(|result| result.notes[0].id.clone()));
        // Rewritten in the turn that added it: only added.
        run(
            &mut command,
            serde_json::json!([
                {"operation": "change", "note": ids[0], "body": "A again", "was": "A"},
            ]),
        );
        for (body, was) in [("Short", "Long words"), ("Shorter", "Short")] {
            run(
                &mut command,
                serde_json::json!([
                    {"operation": "change", "note": note.id, "body": body, "was": was},
                ]),
            );
        }
        let kept = run(
            &mut command,
            serde_json::json!([
                {"operation": "change", "note": edited.id, "body": "Mine", "was": "Before"},
            ]),
        );
        ids.push(kept[0].notes[0].id.clone());
    });
    turn(&mut host, &chat, "two", || {});
    // The person writes between two rewrites of one turn.
    turn(&mut host, &chat, "three", || {
        let mut rewrite = |body: &str, was: &str| {
            run(
                &mut command,
                serde_json::json!([
                    {"operation": "change", "note": note.id, "body": body, "was": was},
                ]),
            )
        };
        rewrite("Tight", "Shorter");
        workspace(&directory)
            .change_notes(vec![NoteChange {
                id: note.id.clone(),
                body: Some("My own words".into()),
                ..Default::default()
            }])
            .unwrap();
        rewrite("Own words", "My own words");
    });
    drop((host, command));

    let reopened = workspace(&directory);
    let added = |note_ids: &[String], beside| ChatAgentChange::NotesAdded {
        board_id: SCRATCHPAD_BOARD_ID.into(),
        note_ids: note_ids.to_vec(),
        beside,
    };
    assert_eq!(
        reopened.chat_turn_agent_changes(&chat.id, "one").unwrap(),
        [
            added(&ids[..2], false),
            added(&ids[2..], true),
            ChatAgentChange::NotesRewritten {
                board_id: SCRATCHPAD_BOARD_ID.into(),
                notes: vec![RewrittenNote {
                    id: note.id.clone(),
                    before: "Long words".into(),
                    after: "Shorter".into(),
                    mark: NoteMark::default(),
                }],
            },
        ]
    );
    assert_eq!(
        reopened.chat_turn_agent_changes(&chat.id, "two").unwrap(),
        []
    );
    assert_eq!(
        reopened.chat_turn_agent_changes(&chat.id, "three").unwrap(),
        [ChatAgentChange::NotesRewritten {
            board_id: SCRATCHPAD_BOARD_ID.into(),
            notes: vec![RewrittenNote {
                id: note.id.clone(),
                before: "My own words".into(),
                after: "Own words".into(),
                // The person wrote it; the Chat it came from stays in the menu.
                mark: NoteMark {
                    author: None,
                    chat_id: Some(chat.id.clone()),
                },
            }],
        }]
    );
}

#[test]
fn a_notes_name_reaches_the_other_desktop_and_leaves_it_when_the_person_writes() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let note = devices.workspaces[0].create_note("Draft").unwrap();
    run_as(
        &mut devices.workspaces[0],
        "codex",
        serde_json::json!([
            {"operation": "change", "note": note.id, "body": "Sharper", "was": "Draft"},
        ]),
    );
    let both = |devices: &mut Devices| {
        for device in [0, 1, 0, 1] {
            devices.sync(device);
        }
        devices.workspaces[1].show_note(&note.id).unwrap().author
    };
    assert_eq!(both(&mut devices).as_deref(), Some("codex"));
    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("backup.ticketd");
    devices.workspaces[1].backup(&backup).unwrap();
    let restored = directory.path().join("restored.sqlite");
    Workspace::restore(&restored, &backup).unwrap();
    let kept = Workspace::open(&restored)
        .unwrap()
        .show_note(&note.id)
        .unwrap();
    assert_eq!(kept.author.as_deref(), Some("codex"));
    devices.workspaces[0]
        .change_notes(vec![NoteChange {
            id: note.id.clone(),
            body: Some("Mine".into()),
            ..Default::default()
        }])
        .unwrap();
    assert_eq!(both(&mut devices), None);
}

#[test]
fn a_busy_turn_still_offers_to_restore_what_it_rewrote() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = workspace(&directory);
    let note = host.create_note("Draft").unwrap();
    let tickets: Vec<String> = (0..ticketd_core::CHAT_AGENT_CHANGES_LIMIT)
        .map(|n| {
            host.create_ticket(&format!("Ticket {n}"))
                .unwrap()
                .reference
        })
        .collect();
    let (chat, mut command) = chat(&directory, &mut host);
    turn(&mut host, &chat, "one", || {
        for reference in &tickets {
            command
                .change_ticket(
                    reference,
                    TicketPatch {
                        status: Some(Status::InProgress),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        run(
            &mut command,
            serde_json::json!([
                {"operation": "change", "note": note.id, "body": "Sharper", "was": "Draft"},
            ]),
        );
    });
    let changes = host.chat_turn_agent_changes(&chat.id, "one").unwrap();
    assert_eq!(changes.len(), ticketd_core::CHAT_AGENT_CHANGES_LIMIT);
    assert!(
        matches!(changes.last(), Some(ChatAgentChange::NotesRewritten { .. })),
        "{changes:?}"
    );
}

#[test]
fn a_note_keeps_the_chats_that_wrote_it_and_its_copy_keeps_the_name() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = workspace(&directory);
    let (first, mut one) = chat(&directory, &mut host);
    let added = run(
        &mut one,
        serde_json::json!([
            {"operation": "add", "board": SCRATCHPAD_BOARD_ID, "body": "Draft"},
        ]),
    );
    let id = added[0].notes[0].id.clone();
    let (second, mut two) = chat(&directory, &mut host);
    run(
        &mut two,
        serde_json::json!([
            {"operation": "change", "note": id, "body": "Sharper", "was": "Draft"},
        ]),
    );
    // The one that wrote the current words comes first; the other is still there.
    assert_eq!(
        host.note_chats(&id).unwrap(),
        [second.id.clone(), first.id.clone()]
    );
    assert_eq!(
        host.show_note(&id).unwrap().chat_id.as_ref(),
        Some(&second.id)
    );
    let copy = host.duplicate_notes(std::slice::from_ref(&id)).unwrap();
    assert_eq!(
        (copy[0].author.as_deref(), copy[0].chat_id.as_ref()),
        (Some("codex"), Some(&second.id))
    );
}
