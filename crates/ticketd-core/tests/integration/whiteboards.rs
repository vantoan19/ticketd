//! Scratchpad and its notes, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    Error, NewChat, NewNote, NoteChange, NoteSource, Place, SCRATCHPAD_BOARD_ID, SyncKind,
    SyncValue, Workspace, WriteRequest, WriteResult,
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
            tags: Vec::new(),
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
        was: None,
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
    let picture = format!(
        "![tide.png]({})",
        workspace.attachment_uri(&file.id).unwrap()
    );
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

    // Over the limit of a message's own attachments, it stays a link in the text.
    let limit = workspace.attachment_upload_limit().unwrap();
    workspace.set_attachment_upload_limit(8).unwrap();
    let (text, pictures) = workspace
        .chat_input_note_context(&chat_id, &message)
        .unwrap()
        .unwrap();
    assert!(text.contains(&picture) && pictures.is_empty());
    assert!(!text.contains("are attached"), "{text}");
    workspace.set_attachment_upload_limit(limit).unwrap();

    workspace
        .set_note_withdrawn(&second.id, true, None)
        .unwrap();
    let shared = workspace.chat_shared_notes(&chat_id).unwrap();
    assert_eq!(shared[0].message_id, message);
    let kept: Vec<_> = shared[0]
        .notes
        .iter()
        .map(|note| (note.body.as_str(), note.changed, note.gone))
        .collect();
    assert_eq!(
        kept,
        [
            ("Sample pack", false, false),
            (picture.as_str(), false, true)
        ]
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

    // An edit keeps what the message shared, even from Trash, and takes a new
    // note as it is now.
    let third = workspace.create_note("Linen swatches").unwrap();
    workspace
        .prepare_edited_input_notes(
            "edit-1",
            &chat_id,
            &[second.id.clone(), third.id.clone()],
            &chat_id,
            std::slice::from_ref(&message),
        )
        .unwrap();
    let edited = workspace
        .save_chat_input(Some("edit-1"), &chat_id, "And these?")
        .unwrap()
        .id;
    let shared = workspace.chat_shared_notes(&chat_id).unwrap();
    let notes = &shared
        .iter()
        .find(|s| s.message_id == edited)
        .unwrap()
        .notes;
    assert_eq!(
        notes
            .iter()
            .map(|note| (note.body.as_str(), note.gone))
            .collect::<Vec<_>>(),
        [(picture.as_str(), true), ("Linen swatches", false)]
    );
}

#[test]
fn a_sent_note_reads_as_gone_while_it_is_in_trash() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = workspace.create_note("Sample pack").unwrap();
    let chat_id = chat(&mut workspace);
    say(&mut workspace, &chat_id, "send-1", &[&note.id]);
    let gone =
        |workspace: &Workspace| workspace.chat_shared_notes(&chat_id).unwrap()[0].notes[0].gone;
    let ids = [note.id.clone()];

    workspace.set_notes_trashed(&ids, true).unwrap();
    assert!(gone(&workspace));
    assert!(matches!(
        workspace.prepare_chat_input_notes("send-2", &chat_id, &ids),
        Err(Error::NoteNotFound(_))
    ));
    workspace.set_notes_trashed(&ids, false).unwrap();
    assert!(!gone(&workspace));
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

fn add(workspace: &mut Workspace, board: &str, body: &str, place: Place) -> ticketd_core::Note {
    workspace
        .add_note(
            board,
            NewNote {
                body: body.into(),
                place,
                tags: Vec::new(),
                from: None,
                copy_of: None,
            },
        )
        .unwrap()
}

fn next(after: Option<&str>) -> Place {
    Place::Free {
        after: after.map(str::to_owned),
        view_width: Some(1200),
    }
}

#[test]
fn a_named_board_fills_in_reading_order_and_moves_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("  Spring collection ").unwrap();
    assert_eq!(board.name, "Spring collection");
    assert!(matches!(
        workspace.create_board(" "),
        Err(Error::EmptyTitle)
    ));

    let placed = add(
        &mut workspace,
        &board.id,
        "Kept",
        Place::At { x: 84, y: 64 },
    );
    let mut last = None;
    let mut seats = Vec::new();
    for body in ["One", "Two", "Three", "Four"] {
        let note = add(&mut workspace, &board.id, body, next(last.as_deref()));
        seats.push((note.x, note.y));
        last = Some(note.id);
    }
    // The first free place, then each after the one before it.
    assert_eq!(seats, [(348, 64), (612, 64), (876, 64), (84, 128)]);
    assert_eq!(workspace.show_note(&placed.id).unwrap(), placed);

    // A narrow view keeps to the columns that fit in it.
    let narrow = add(
        &mut workspace,
        &board.id,
        "Narrow",
        Place::Free {
            after: None,
            view_width: Some(400),
        },
    );
    assert_eq!(narrow.x, 84);
    assert!(narrow.y > 128);

    // Quick Capture's note still goes to Scratchpad.
    assert_eq!(
        workspace.create_note("From outside").unwrap().board_id,
        SCRATCHPAD_BOARD_ID
    );
    assert!(matches!(
        workspace.add_note(
            "missing",
            NewNote {
                body: "x".into(),
                place: next(None),
                tags: Vec::new(),
                from: None,
                copy_of: None,
            }
        ),
        Err(Error::BoardNotFound(_))
    ));
}

#[test]
fn notes_change_together_or_not_at_all() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let first = workspace.create_note("First").unwrap();
    let second = workspace.create_note("Second").unwrap();
    let change = |id: &str| NoteChange {
        id: id.into(),
        ..NoteChange::default()
    };

    let changed = workspace
        .change_notes(vec![
            NoteChange {
                x: Some(900),
                width: Some(2000),
                color: Some("teal".into()),
                ..change(&first.id)
            },
            NoteChange {
                body: Some("Rewritten\n".into()),
                was: Some("Second".into()),
                ..change(&second.id)
            },
        ])
        .unwrap();
    assert_eq!(
        (changed[0].x, changed[0].width, changed[0].color.as_deref()),
        (900, 560, Some("teal"))
    );
    assert_eq!(changed[1].body, "Rewritten");

    // Text that moved on is not overwritten, and nothing else in the batch applies.
    for refused in [
        NoteChange {
            body: Some("Mine".into()),
            was: Some("Second".into()),
            ..change(&second.id)
        },
        NoteChange {
            body: Some("  ".into()),
            ..change(&second.id)
        },
        NoteChange {
            color: Some("pink".into()),
            ..change(&second.id)
        },
    ] {
        workspace
            .change_notes(vec![
                NoteChange {
                    color: Some(String::new()),
                    ..change(&first.id)
                },
                refused,
            ])
            .unwrap_err();
    }
    assert_eq!(
        workspace.show_note(&first.id).unwrap().color.as_deref(),
        Some("teal")
    );

    let copies = workspace
        .duplicate_notes(&[first.id.clone(), second.id.clone()])
        .unwrap();
    assert_eq!(
        (copies[0].x, copies[0].y, copies[0].width),
        (920, first.y + 20, 560)
    );
    assert_eq!(copies[0].color.as_deref(), Some("teal"));
    assert_eq!(copies[1].body, "Rewritten");
    assert_eq!(workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap().len(), 4);
}

#[test]
fn board_previews_carry_no_more_text_than_a_card_shows() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let empty = workspace.create_board("Autumn ideas").unwrap();
    let full = workspace.create_board("Spring collection").unwrap();
    let body = format!(
        "![Boats](ticketd://attachment/w/a)\n\n{}",
        "long thought ".repeat(500)
    );
    add(&mut workspace, &full.id, &body, Place::At { x: 100, y: 50 });
    for y in 1..500 {
        add(
            &mut workspace,
            &full.id,
            "More",
            Place::At { x: 84, y: y * 200 },
        );
    }

    let previews = workspace.board_previews().unwrap();
    // Boards made in the same millisecond come in either order.
    let preview = |id: &str| previews.iter().find(|p| p.board.id == id).unwrap();
    assert_eq!(previews.len(), 2);
    assert_eq!(preview(&empty.id).count, 0);
    let card = preview(&full.id);
    assert_eq!(
        (card.count, card.left, card.top, card.width),
        (500, 84, 50, 256)
    );
    // Only what a card can show comes back, and only the start of each text.
    assert!(card.notes.len() < 10);
    assert_eq!(
        card.notes[0].picture.as_deref(),
        Some("ticketd://attachment/w/a")
    );
    assert!(card.notes[0].text.starts_with("long thought"));
    assert!(
        card.notes
            .iter()
            .all(|note| note.text.chars().count() <= 200)
    );
    assert!(!card.changed_at.is_empty());
}

#[test]
fn a_named_board_and_its_arranged_notes_reach_the_other_desktop_and_a_backup() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let board = devices.workspaces[0].create_board("Gift wrapping").unwrap();
    let note = add(&mut devices.workspaces[0], &board.id, "Ribbon", next(None));
    settle(&mut devices);
    devices.workspaces[0]
        .rename_board(&board.id, "Wrapping")
        .unwrap();
    devices.workspaces[0]
        .change_notes(vec![NoteChange {
            id: note.id.clone(),
            y: Some(300),
            width: Some(320),
            color: Some("red".into()),
            ..NoteChange::default()
        }])
        .unwrap();
    settle(&mut devices);

    let other = &mut devices.workspaces[1];
    assert_eq!(other.boards().unwrap()[1].name, "Wrapping");
    let arrived = other.show_note(&note.id).unwrap();
    assert_eq!((arrived.y, arrived.width), (300, 320));
    assert_eq!(arrived.color.as_deref(), Some("red"));

    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("backup.ticketd");
    other.backup(&backup).unwrap();
    let path = directory.path().join("restored.sqlite");
    Workspace::restore(&path, &backup).unwrap();
    let restored = Workspace::open(&path).unwrap();
    assert_eq!(restored.boards().unwrap(), other.boards().unwrap());
    assert_eq!(restored.board_notes(&board.id).unwrap(), [arrived]);
}

#[test]
fn a_note_kept_from_an_answer_names_its_writer_everywhere_and_its_chat_only_here() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let chat_id = chat(&mut devices.workspaces[0]);
    let kept = devices.workspaces[0]
        .add_note(
            SCRATCHPAD_BOARD_ID,
            NewNote {
                body: "Three papers".into(),
                place: next(None),
                from: Some(NoteSource {
                    author: "codex".into(),
                    chat_id: chat_id.clone(),
                }),
                tags: Vec::new(),
                copy_of: None,
            },
        )
        .unwrap();
    assert_eq!(kept.author.as_deref(), Some("codex"));
    assert_eq!(kept.chat_id.as_deref(), Some(chat_id.as_str()));
    // The Chats it was shared with join the one it came from.
    let other = chat(&mut devices.workspaces[0]);
    say(&mut devices.workspaces[0], &other, "send-1", &[&kept.id]);
    assert_eq!(
        devices.workspaces[0].note_chats(&kept.id).unwrap(),
        [chat_id, other]
    );

    settle(&mut devices);

    let arrived = devices.workspaces[1].show_note(&kept.id).unwrap();
    assert_eq!(arrived.author.as_deref(), Some("codex"));
    assert_eq!(arrived.chat_id, None);
    assert!(
        devices.workspaces[1]
            .note_chats(&kept.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_new_note_clears_the_row_that_names_an_agent() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    // Two lines: 64px, and 92px once an agent's name is under them.
    let body = "Print the edition number on the back, not the front.";
    let agents = |workspace: &mut Workspace, board: &str, place: Place| {
        let chat_id = chat(workspace);
        workspace
            .add_note(
                board,
                NewNote {
                    body: body.into(),
                    place,
                    tags: Vec::new(),
                    from: Some(NoteSource {
                        author: "codex".into(),
                        chat_id,
                    }),
                    copy_of: None,
                },
            )
            .unwrap()
    };
    let first_column = || Place::Free {
        after: None,
        view_width: Some(400),
    };

    let above = workspace.create_board("Under an agent's note").unwrap().id;
    agents(&mut workspace, &above, Place::At { x: 84, y: 64 });
    let below = add(&mut workspace, &above, body, first_column());
    assert!(below.y >= 64 + 92 + 16, "covers the name: y = {}", below.y);

    // The new note's own name counts too.
    let gap = workspace.create_board("Over a note").unwrap().id;
    add(&mut workspace, &gap, body, Place::At { x: 84, y: 144 });
    let note = agents(&mut workspace, &gap, first_column());
    assert_ne!(note.y, 64, "its name would lie on the note below");
}
