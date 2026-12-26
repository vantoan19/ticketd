//! Scratchpad and its notes, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    Error, NewChat, SCRATCHPAD_BOARD_ID, SyncKind, SyncValue, Workspace, WriteRequest, WriteResult,
};

use crate::support::sync_desks::Devices;

fn workspace(directory: &tempfile::TempDir) -> Workspace {
    Workspace::open(directory.path().join("workspace.sqlite")).unwrap()
}

fn seats(workspace: &Workspace) -> Vec<(String, i64, i64)> {
    workspace
        .board_notes(SCRATCHPAD_BOARD_ID)
        .unwrap()
        .into_iter()
        .map(|note| (note.body, note.x, note.y))
        .collect()
}

#[test]
fn a_workspace_has_one_scratchpad_and_captured_notes_fill_it_by_rows() {
    let directory = tempfile::tempdir().unwrap();
    let mut first = workspace(&directory);
    for body in ["One", "Two", "Three", "Four"] {
        first.create_note(body).unwrap();
    }
    assert!(matches!(first.create_note("  \n"), Err(Error::EmptyNote)));
    drop(first);
    let reopened = workspace(&directory);

    let boards = reopened.boards().unwrap();
    assert_eq!(boards.len(), 1);
    assert_eq!(
        (boards[0].id.as_str(), boards[0].name.as_str()),
        (SCRATCHPAD_BOARD_ID, "Scratchpad")
    );
    assert_eq!(
        seats(&reopened),
        [
            ("One".into(), 84, 64),
            ("Two".into(), 348, 64),
            ("Three".into(), 612, 64),
            ("Four".into(), 84, -48),
        ]
    );
}

#[test]
fn a_repeated_request_saves_one_note() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let mut save = || {
        let request = WriteRequest::CreateNote {
            body: "Gift note at checkout?".into(),
        };
        match workspace.write(Some("capture-1"), request).unwrap() {
            WriteResult::Note(note) => note.id,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(save(), save());
    assert_eq!(workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap().len(), 1);
}

#[test]
fn a_picture_in_a_note_is_in_use_and_survives_a_backup_restore() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let file = workspace
        .import_attachment_bytes(
            "image",
            "tide.png",
            b"\x89PNG\r\n\x1a\nnot really",
            |_, _| true,
        )
        .unwrap();
    let body = format!(
        "Only the two boats?\n\n![tide.png]({})",
        workspace.attachment_uri(&file.id).unwrap()
    );
    workspace.create_note("Without a picture").unwrap();
    let note = workspace.create_note(&body).unwrap();

    let usage = workspace.attachment_usage(&file.id).unwrap();
    assert!(!usage.eligible);
    assert_eq!(usage.protections[0].kind, "note_body");
    assert_eq!(usage.protections[0].owner, note.id);

    let backup = directory.path().join("backup.ticketd");
    workspace.backup(&backup).unwrap();
    let restored_path = directory.path().join("restored.sqlite");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(&restored_path).unwrap();
    assert_eq!(
        restored.board_notes(SCRATCHPAD_BOARD_ID).unwrap(),
        workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap()
    );
    assert!(!restored.attachment_usage(&file.id).unwrap().eligible);
}

/// An edit no ticket has made an operation for yet, as a later desktop writes it.
fn edit(devices: &Devices, device: usize, sql: &str) {
    let path = devices.desks.directory.path().join(&devices.names[device]);
    let connection = rusqlite::Connection::open(path).unwrap();
    assert_eq!(connection.execute(sql, []).unwrap(), 1);
}

fn settle(devices: &mut Devices) {
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
}

fn files(workspace: &Workspace) -> Vec<String> {
    [SyncKind::Board, SyncKind::Note]
        .into_iter()
        .flat_map(|kind| {
            workspace
                .sync_record_ids(kind)
                .unwrap()
                .into_iter()
                .map(move |id| (kind, id))
        })
        .map(|(kind, id)| {
            workspace
                .export_sync_record(kind, &id)
                .unwrap()
                .to_markdown()
        })
        .collect()
}

#[test]
fn two_desktops_share_one_scratchpad_and_review_only_text() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let file = devices.workspaces[0]
        .import_attachment_bytes(
            "image",
            "tide.png",
            b"\x89PNG\r\n\x1a\nnot really",
            |_, _| true,
        )
        .unwrap();
    let body = format!(
        "![tide.png]({})",
        devices.workspaces[0].attachment_uri(&file.id).unwrap()
    );
    let picture = devices.workspaces[0].create_note(&body).unwrap();
    let text = devices.workspaces[1].create_note("From B").unwrap();
    settle(&mut devices);

    for workspace in &devices.workspaces {
        assert_eq!(workspace.boards().unwrap().len(), 1);
        assert_eq!(workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap().len(), 2);
    }
    assert_eq!(files(&devices.workspaces[0]), files(&devices.workspaces[1]));
    assert!(
        !devices.workspaces[1]
            .attachment_usage(&file.id)
            .unwrap()
            .eligible
    );

    // Both move the same note differently, and recolor it: no review.
    let id = &picture.id;
    edit(
        &devices,
        0,
        &format!("UPDATE notes SET x = 900, y = 40, color = 'teal' WHERE id = '{id}'"),
    );
    edit(
        &devices,
        1,
        &format!("UPDATE notes SET x = 100, y = 400, width = 288, color = 'red' WHERE id = '{id}'"),
    );
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert!(workspace.sync_conflicts().unwrap().is_empty());
        let note = workspace.show_note(id).unwrap();
        // One place wins whole, never half of each.
        assert_eq!((note.x, note.y, note.width), (100, 400, 288));
        assert_eq!(note.color.as_deref(), Some("teal"));
    }

    // Both change the same text: the first stays on its desktop and waits for a decision.
    let id = &text.id;
    edit(
        &devices,
        0,
        &format!("UPDATE notes SET body = 'Edited on A' WHERE id = '{id}'"),
    );
    edit(
        &devices,
        1,
        &format!("UPDATE notes SET body = 'Edited on B' WHERE id = '{id}'"),
    );
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);
    let conflict = devices.workspaces[1].sync_conflicts().unwrap().remove(0);
    assert_eq!(
        (conflict.kind, conflict.title.as_str()),
        (SyncKind::Note, "Edited on B")
    );
    assert_eq!(
        conflict.fields[0].local,
        Some(SyncValue::Text("Edited on B".into()))
    );
    assert_eq!(
        conflict.fields[0].remote,
        Some(SyncValue::Text("Edited on A".into()))
    );
    assert_eq!(
        devices.workspaces[1].show_note(id).unwrap().body,
        "Edited on B"
    );
}

#[test]
fn a_note_taken_back_is_gone_on_both_desktops_and_can_come_back() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let note = devices.workspaces[0].create_note("Gift note?").unwrap();
    settle(&mut devices);

    let request = |withdrawn| WriteRequest::SetNoteWithdrawn {
        id: note.id.clone(),
        withdrawn,
    };
    devices.workspaces[0]
        .write(Some("undo-1"), request(true))
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert!(
            workspace
                .board_notes(SCRATCHPAD_BOARD_ID)
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            workspace.show_note(&note.id),
            Err(Error::NoteNotFound(_))
        ));
    }

    devices.workspaces[0]
        .write(Some("redo-1"), request(false))
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(workspace.show_note(&note.id).unwrap(), note);
    }
}

#[test]
fn scratchpad_cannot_be_renamed_or_trashed() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    assert!(matches!(
        workspace.rename_board(SCRATCHPAD_BOARD_ID, "Notes"),
        Err(Error::ScratchpadPermanent)
    ));
    assert!(matches!(
        workspace.set_board_trashed(SCRATCHPAD_BOARD_ID, true),
        Err(Error::ScratchpadPermanent)
    ));
    assert_eq!(workspace.boards().unwrap()[0].name, "Scratchpad");
    assert!(matches!(
        workspace.set_board_trashed("missing", true),
        Err(Error::BoardNotFound(_))
    ));
}

fn chat(workspace: &mut Workspace) -> String {
    workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id
}

/// Saves a message with these notes, as the Chat host does when it is queued or sent.
fn say(workspace: &mut Workspace, chat_id: &str, request: &str, notes: &[&str]) -> String {
    let notes: Vec<String> = notes.iter().map(|id| (*id).to_owned()).collect();
    workspace
        .prepare_chat_input_notes(request, chat_id, &notes)
        .unwrap();
    workspace
        .save_chat_input(Some(request), chat_id, "What do you make of these?")
        .unwrap()
        .id
}

#[test]
fn a_message_keeps_its_notes_as_they_were_and_says_when_one_is_gone() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let file = workspace
        .import_attachment_bytes(
            "image",
            "tide.png",
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDRnot really",
            |_, _| true,
        )
        .unwrap();
    let picture = format!("![tide.png]({})", workspace.attachment_uri(&file.id).unwrap());
    let first = workspace.create_note("Sample pack").unwrap();
    let second = workspace.create_note(&picture).unwrap();
    let chat_id = chat(&mut workspace);
    let message = say(&mut workspace, &chat_id, "send-1", &[&first.id, &second.id]);

    let (text, pictures) = workspace
        .chat_input_note_context(&chat_id, &message)
        .unwrap()
        .unwrap();
    for part in ["Scratchpad", SCRATCHPAD_BOARD_ID, &first.id, "Sample pack"] {
        assert!(text.contains(part), "{part} is missing from {text}");
    }
    assert_eq!(pictures.len(), 1);
    assert_eq!(pictures[0].media_type(), "image/png");

    workspace.set_note_withdrawn(&second.id, true).unwrap();
    let shared = workspace.chat_shared_notes(&chat_id).unwrap();
    assert_eq!(shared[0].message_id, message);
    let kept: Vec<_> = shared[0]
        .notes
        .iter()
        .map(|note| (note.body.as_str(), note.changed, note.gone))
        .collect();
    assert_eq!(
        kept,
        [("Sample pack", false, false), (picture.as_str(), false, true)]
    );
    // The snapshot alone keeps the picture in use.
    assert!(
        workspace
            .attachment_usage(&file.id)
            .unwrap()
            .protections
            .iter()
            .any(|protection| protection.kind == "chat_note")
    );
}

#[test]
fn a_message_without_notes_tells_the_harness_nothing_more() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let chat_id = chat(&mut workspace);
    let message = say(&mut workspace, &chat_id, "send-1", &[]);
    assert!(
        workspace
            .chat_input_note_context(&chat_id, &message)
            .unwrap()
            .is_none()
    );
    assert!(workspace.chat_shared_notes(&chat_id).unwrap().is_empty());
}
