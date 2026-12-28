//! Trash for notes and Whiteboards, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    Error, Group, NewNote, Note, NoteChange, NoteLink, Place, SCRATCHPAD_BOARD_ID, Trashed,
    Workspace, WriteRequest,
};

use crate::support::sync_desks::Devices;

fn workspace(directory: &tempfile::TempDir) -> Workspace {
    Workspace::open(directory.path().join("workspace.sqlite")).unwrap()
}

fn add(workspace: &mut Workspace, board: &str, body: &str) -> Note {
    let place = Place::Free {
        after: None,
        view_width: Some(1200),
    };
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

/// What Trash lists: a note's text or a board's name, then its board and notes.
fn bin(workspace: &Workspace) -> Vec<(String, String, i64)> {
    workspace
        .whiteboard_trash()
        .unwrap()
        .into_iter()
        .map(
            |Trashed {
                 board, note, count, ..
             }| {
                let title = note.map_or_else(|| board.name.clone(), |note| note.body);
                (title, board.name, count)
            },
        )
        .collect()
}

fn bodies(workspace: &Workspace, board: &str) -> Vec<String> {
    workspace
        .board_notes(board)
        .unwrap()
        .into_iter()
        .map(|note| note.body)
        .collect()
}

fn row(title: &str, board: &str, count: i64) -> (String, String, i64) {
    (title.into(), board.into(), count)
}

#[test]
fn notes_go_to_trash_and_come_back_where_they_were() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let first = workspace.create_note("First").unwrap();
    let second = workspace.create_note("Second").unwrap();
    let ids = [first.id.clone(), second.id.clone()];

    assert!(matches!(
        workspace.set_notes_trashed(&[first.id.clone(), "missing".into()], true),
        Err(Error::NoteNotFound(_))
    ));
    assert!(bin(&workspace).is_empty(), "all or none");

    workspace.set_notes_trashed(&ids, true).unwrap();
    assert!(bodies(&workspace, SCRATCHPAD_BOARD_ID).is_empty());
    assert_eq!(bin(&workspace).len(), 2);
    // A note in Trash cannot be rewritten or copied.
    let change = NoteChange {
        id: first.id.clone(),
        x: Some(1),
        ..NoteChange::default()
    };
    assert!(workspace.change_notes(vec![change]).is_err());
    assert!(workspace.duplicate_notes(&ids).is_err());

    workspace.set_notes_trashed(&ids, false).unwrap();
    assert_eq!(workspace.show_note(&first.id).unwrap(), first);
    assert_eq!(workspace.show_note(&second.id).unwrap(), second);
    assert!(bin(&workspace).is_empty());
}

#[test]
fn a_board_takes_its_notes_to_trash_and_restoring_moves_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Winter market").unwrap();
    let gone = add(&mut workspace, &board.id, "Gone first");
    add(&mut workspace, &board.id, "Small prints");
    add(&mut workspace, &board.id, "Card reader");
    workspace
        .set_notes_trashed(std::slice::from_ref(&gone.id), true)
        .unwrap();
    let before = workspace.board_notes(&board.id).unwrap();

    workspace.set_board_trashed(&board.id, true).unwrap();
    assert_eq!(workspace.boards().unwrap().len(), 1);
    assert!(workspace.board_previews().unwrap().is_empty());
    // A board in Trash keeps its notes to itself, and they can still be read.
    assert_eq!(bin(&workspace), [row("Winter market", "Winter market", 2)]);
    assert_eq!(workspace.board_notes(&board.id).unwrap(), before);
    let change = NoteChange {
        id: before[0].id.clone(),
        x: Some(1),
        ..NoteChange::default()
    };
    assert!(workspace.change_notes(vec![change]).is_err());
    assert!(workspace.duplicate_notes(&[before[0].id.clone()]).is_err());
    let ids = std::slice::from_ref(&before[0].id);
    assert!(workspace.tag_notes(ids, "paper", true).is_err());

    workspace.set_board_trashed(&board.id, false).unwrap();
    assert_eq!(workspace.boards().unwrap()[1], board);
    assert_eq!(workspace.board_notes(&board.id).unwrap(), before);
    // The note moved to Trash by itself is still there.
    assert_eq!(bin(&workspace), [row("Gone first", "Winter market", 0)]);
}

#[test]
fn a_trashed_note_leaves_no_connector_or_group_and_gets_them_back() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let first = add(&mut workspace, SCRATCHPAD_BOARD_ID, "First");
    let second = add(&mut workspace, SCRATCHPAD_BOARD_ID, "Second");
    workspace
        .connect_notes(&first.id, &second.id, true)
        .unwrap();
    let group = workspace
        .group_notes(std::slice::from_ref(&second.id))
        .unwrap();
    let ids = std::slice::from_ref(&second.id);

    workspace.set_notes_trashed(ids, true).unwrap();
    assert!(workspace.show_note(&first.id).unwrap().connects.is_empty());
    assert!(
        workspace
            .board_groups(SCRATCHPAD_BOARD_ID)
            .unwrap()
            .is_empty()
    );

    workspace.set_notes_trashed(ids, false).unwrap();
    assert_eq!(
        workspace.show_note(&first.id).unwrap().connects,
        [second.id.as_str()]
    );
    assert_eq!(
        workspace.board_groups(SCRATCHPAD_BOARD_ID).unwrap(),
        [group]
    );
}

#[test]
fn a_board_in_trash_cannot_be_arranged() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Spring").unwrap();
    let first = add(&mut workspace, &board.id, "First");
    let second = add(&mut workspace, &board.id, "Second");
    let group = workspace
        .group_notes(std::slice::from_ref(&first.id))
        .unwrap();
    workspace.set_board_trashed(&board.id, true).unwrap();
    let refused = |result: Result<(), Error>| {
        assert!(matches!(result, Err(Error::BoardNotFound(_))));
    };

    refused(
        workspace
            .group_notes(std::slice::from_ref(&second.id))
            .map(drop),
    );
    refused(workspace.rename_group(&board.id, &group.id, "Later"));
    refused(workspace.connect_notes(&first.id, &second.id, true));
    refused(workspace.connect_notes(&first.id, &second.id, false));
}

#[test]
fn trashing_a_board_again_takes_the_new_time() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Spring").unwrap();
    // As a sync merge can leave a restored board.
    rusqlite::Connection::open(directory.path().join("workspace.sqlite"))
        .unwrap()
        .execute(
            "UPDATE boards SET trashed_at = '2000-01-01T00:00:00.000Z' WHERE id = ?1",
            [&board.id],
        )
        .unwrap();

    workspace.set_board_trashed(&board.id, true).unwrap();
    let at = workspace.whiteboard_trash().unwrap()[0].trashed_at.clone();
    assert!(at.as_str() > "2001", "{at}");
}

#[test]
fn taking_a_note_back_is_not_trash() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = workspace.create_note("Added by mistake").unwrap();
    workspace.set_note_withdrawn(&note.id, true, None).unwrap();
    assert!(bin(&workspace).is_empty());
    assert!(matches!(
        workspace.set_notes_trashed(std::slice::from_ref(&note.id), false),
        Err(Error::NoteNotFound(_))
    ));
}

/// A picture on a note, and whether cleanup may take it.
fn pictured(workspace: &mut Workspace, board: &str) -> (String, Note) {
    let file = workspace
        .import_attachment_bytes(
            "image",
            "tide.png",
            b"\x89PNG\r\n\x1a\nnot really",
            |_, _| true,
        )
        .unwrap();
    let body = format!(
        "![tide.png]({})",
        workspace.attachment_uri(&file.id).unwrap()
    );
    let note = add(workspace, board, &body);
    (file.id, note)
}

fn protected(workspace: &Workspace, file: &str, note: &Note, in_trash: bool) {
    let usage = workspace.attachment_usage(file).unwrap();
    assert!(!usage.eligible);
    let protection = &usage.protections[0];
    assert_eq!(
        (
            protection.kind.as_str(),
            &protection.owner,
            protection.trashed
        ),
        ("note_body", &note.id, in_trash)
    );
}

#[test]
fn a_picture_in_a_trashed_note_cannot_be_cleaned_up() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let (file, note) = pictured(&mut workspace, SCRATCHPAD_BOARD_ID);
    workspace
        .set_notes_trashed(std::slice::from_ref(&note.id), true)
        .unwrap();
    protected(&workspace, &file, &note, true);
}

#[test]
fn a_picture_on_a_trashed_board_cannot_be_cleaned_up() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Winter market").unwrap();
    let (file, note) = pictured(&mut workspace, &board.id);
    workspace.set_board_trashed(&board.id, true).unwrap();
    protected(&workspace, &file, &note, true);
}

#[test]
fn a_picture_that_redo_can_bring_back_cannot_be_cleaned_up() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let (file, note) = pictured(&mut workspace, SCRATCHPAD_BOARD_ID);
    workspace.set_note_withdrawn(&note.id, true, None).unwrap();
    protected(&workspace, &file, &note, false);
}

fn settle(devices: &mut Devices) {
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
}

#[test]
fn trash_and_restore_reach_the_other_desktop_and_a_backup() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let board = devices.workspaces[0].create_board("Gift wrapping").unwrap();
    let kept = add(&mut devices.workspaces[0], &board.id, "Ribbon");
    let slip = devices.workspaces[0].create_note("Order slip").unwrap();
    settle(&mut devices);

    let notes = |trashed| WriteRequest::SetNotesTrashed {
        ids: vec![slip.id.clone()],
        trashed,
    };
    let boards = |trashed| WriteRequest::SetBoardTrashed {
        id: board.id.clone(),
        trashed,
    };
    devices.workspaces[0]
        .write(Some("t1"), notes(true))
        .unwrap();
    devices.workspaces[0]
        .write(Some("t2"), boards(true))
        .unwrap();
    settle(&mut devices);
    let first = devices.workspaces[0].whiteboard_trash().unwrap();
    let other = &mut devices.workspaces[1];
    assert_eq!(other.whiteboard_trash().unwrap(), first);
    assert_eq!(bin(other).len(), 2);

    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("backup.ticketd");
    other.backup(&backup).unwrap();
    let path = directory.path().join("restored.sqlite");
    Workspace::restore(&path, &backup).unwrap();
    assert_eq!(
        Workspace::open(&path).unwrap().whiteboard_trash().unwrap(),
        other.whiteboard_trash().unwrap()
    );

    devices.workspaces[1]
        .write(Some("r1"), notes(false))
        .unwrap();
    devices.workspaces[1]
        .write(Some("r2"), boards(false))
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert!(bin(workspace).is_empty());
        assert_eq!(
            workspace.board_notes(&board.id).unwrap(),
            std::slice::from_ref(&kept)
        );
        assert_eq!(workspace.show_note(&slip.id).unwrap(), slip);
    }
}

#[test]
fn both_desktops_trashing_the_same_thing_needs_no_review() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let board = devices.workspaces[0].create_board("Gift wrapping").unwrap();
    let note = devices.workspaces[0].create_note("Order slip").unwrap();
    settle(&mut devices);

    for workspace in &mut devices.workspaces {
        workspace
            .set_notes_trashed(std::slice::from_ref(&note.id), true)
            .unwrap();
        workspace.set_board_trashed(&board.id, true).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
    assert_eq!(
        devices.workspaces[0].whiteboard_trash().unwrap(),
        devices.workspaces[1].whiteboard_trash().unwrap()
    );
}

#[test]
fn tags_of_a_note_in_trash_are_not_listed_or_counted() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = workspace.create_note("Kraft").unwrap();
    let ids = std::slice::from_ref(&note.id);
    workspace.tag_notes(ids, "paper", true).unwrap();
    // Listed by the filter, used in its menu, counted in Settings.
    let shown = |workspace: &Workspace| {
        (
            workspace.tagged_notes(&["paper".into()]).unwrap().len(),
            workspace.note_tag_choices().unwrap()[0].used,
            workspace.ticket_tag_vocabulary().unwrap().tags[0].note_usage_count,
        )
    };
    assert_eq!(shown(&workspace), (1, true, 1));
    workspace.set_notes_trashed(ids, true).unwrap();
    assert_eq!(shown(&workspace), (0, false, 0));
    assert!(workspace.tag_notes(ids, "paper", false).is_err());
    workspace.set_notes_trashed(ids, false).unwrap();
    assert_eq!(shown(&workspace), (1, true, 1));
}

/// All a board holds, in an order every desktop agrees on.
fn whole(workspace: &Workspace, board: &str) -> (Vec<Note>, Vec<Group>, Vec<NoteLink>) {
    let mut notes = workspace.board_notes(board).unwrap();
    let mut links = workspace.board_note_links(board).unwrap();
    notes.sort_by(|a, z| a.id.cmp(&z.id));
    links.sort_by(|a, z| a.record_id.cmp(&z.record_id));
    (notes, workspace.board_groups(board).unwrap(), links)
}

#[test]
fn a_full_board_comes_back_whole_from_trash_on_another_desktop_and_from_its_backup() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let desk = &mut devices.workspaces[0];
    let board = desk.create_board("Spring collection").unwrap().id;
    let (file, cover) = pictured(desk, &board);
    let pack = add(desk, &board, "Sample pack");
    let size = add(desk, &board, "Size guide");
    let group = desk.group_notes(&[pack.id.clone(), size.id]).unwrap();
    desk.rename_group(&board, &group.id, "Before launch")
        .unwrap();
    desk.connect_notes(&cover.id, &pack.id, true).unwrap();
    desk.tag_notes(std::slice::from_ref(&pack.id), "pricing", true)
        .unwrap();
    desk.change_notes(vec![NoteChange {
        id: cover.id.clone(),
        color: Some("teal".into()),
        ..NoteChange::default()
    }])
    .unwrap();
    let ticket = desk.create_ticket("Order the box").unwrap().reference;
    let document = desk.create_document(Some("Costs"), "200 sheets").unwrap();
    for record in [&ticket, &document.id] {
        desk.set_note_link(&pack.id, record, true).unwrap();
    }
    let before = whole(desk, &board);
    assert_eq!((before.0.len(), before.1.len(), before.2.len()), (3, 1, 2));
    desk.set_board_trashed(&board, true).unwrap();
    settle(&mut devices);

    let other = &mut devices.workspaces[1];
    assert_eq!(bin(other).len(), 1);
    other.set_board_trashed(&board, false).unwrap();
    settle(&mut devices);

    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("backup.ticketd");
    devices.workspaces[1].backup(&backup).unwrap();
    let path = directory.path().join("restored.sqlite");
    Workspace::restore(&path, &backup).unwrap();
    let restored = Workspace::open(&path).unwrap();
    let picture = |workspace: &Workspace| {
        std::fs::read(workspace.attachment_open_path(&file).unwrap()).unwrap()
    };
    for workspace in [&devices.workspaces[0], &devices.workspaces[1], &restored] {
        assert_eq!(whole(workspace, &board), before);
        assert_eq!(picture(workspace), b"\x89PNG\r\n\x1a\nnot really");
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
}
