//! Tickets and Documents made from a note, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    Error, NoteLinkKind, SCRATCHPAD_BOARD_ID, Status, TicketPatch, TicketTagColor, Workspace,
};

use crate::support::sync_desks::Devices;

/// A note on Scratchpad with a ticket and a Document made from it.
fn linked(workspace: &mut Workspace) -> (String, String, String) {
    let note = workspace.create_note("Sample pack").unwrap();
    let ticket = workspace.create_ticket("Sample pack").unwrap();
    let document = workspace
        .create_document(Some("Paper costs"), "200 sheets")
        .unwrap();
    for record in [&ticket.reference, &document.id] {
        workspace.set_note_link(&note.id, record, true).unwrap();
        // Asking again changes nothing: a repeated request is safe.
        workspace.set_note_link(&note.id, record, true).unwrap();
    }
    (note.id, ticket.reference, document.id)
}

/// What the board shows under the note: each record's kind, name and Trash state.
fn shown(workspace: &Workspace, board: &str) -> Vec<(NoteLinkKind, String, bool)> {
    workspace
        .board_note_links(board)
        .unwrap()
        .into_iter()
        .map(|link| (link.kind, link.label, link.trashed))
        .collect()
}

fn both(reference: &str, trashed: bool) -> Vec<(NoteLinkKind, String, bool)> {
    vec![
        (NoteLinkKind::Ticket, reference.to_owned(), trashed),
        (NoteLinkKind::Document, "Paper costs".to_owned(), trashed),
    ]
}

#[test]
fn links_follow_the_note_and_show_what_is_in_trash() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite");
    let mut workspace = Workspace::open(&path).unwrap();
    let (note, reference, document) = linked(&mut workspace);
    assert_eq!(
        shown(&workspace, SCRATCHPAD_BOARD_ID),
        both(&reference, false)
    );
    assert!(matches!(
        workspace.set_note_link(&note, "T-NOPE", true),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        workspace.set_note_link("missing", &reference, true),
        Err(Error::NoteNotFound(_))
    ));

    // Moving the note to another board.
    let board = workspace.create_board("Spring collection").unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE notes SET board_id = ?1 WHERE id = ?2",
            [&board.id, &note],
        )
        .unwrap();
    assert!(shown(&workspace, SCRATCHPAD_BOARD_ID).is_empty());
    assert_eq!(shown(&workspace, &board.id), both(&reference, false));

    // Taking the note off its board and back, as Undo does.
    workspace.set_note_withdrawn(&note, true, None).unwrap();
    assert!(shown(&workspace, &board.id).is_empty());
    workspace.set_note_withdrawn(&note, false, None).unwrap();

    workspace.set_trashed(&reference, true, None).unwrap();
    workspace.set_document_trashed(&document, true).unwrap();
    assert_eq!(shown(&workspace, &board.id), both(&reference, true));

    let backup = directory.path().join("backup.ticketd");
    workspace.backup(&backup).unwrap();
    let restored_path = directory.path().join("restored.sqlite");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(&restored_path).unwrap();
    assert_eq!(shown(&restored, &board.id), both(&reference, true));

    // A copy of the note is a new thought: it made nothing.
    workspace
        .duplicate_notes(std::slice::from_ref(&note))
        .unwrap();
    assert_eq!(shown(&workspace, &board.id).len(), 2);
}

#[test]
fn a_linked_ticket_shows_its_projects_own_status() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite")).unwrap();
    let (_, reference, _) = linked(&mut workspace);
    let own = |workspace: &Workspace| {
        let links = workspace.board_note_links(SCRATCHPAD_BOARD_ID).unwrap();
        links
            .into_iter()
            .map(|link| (link.status, link.project_status.map(|own| own.name)))
            .collect::<Vec<_>>()
    };
    assert_eq!(own(&workspace), [(Some("Todo".into()), None), (None, None)]);

    let project = workspace
        .create_project("Press kit", directory.path().to_str().unwrap())
        .unwrap()
        .id;
    workspace
        .add_project_status(
            &project,
            "Drafting",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
    let patch = TicketPatch {
        project_id: Some(Some(project)),
        project_status: Some("Drafting".into()),
        ..TicketPatch::default()
    };
    workspace.change_ticket(&reference, patch).unwrap();
    assert_eq!(
        own(&workspace),
        [
            (Some("In progress".into()), Some("Drafting".into())),
            (None, None)
        ]
    );
}

#[test]
fn links_and_their_removal_reach_the_other_desktop() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let (note, reference, _) = linked(&mut devices.workspaces[0]);
    let settle = |devices: &mut Devices| {
        for device in [0, 1, 0, 1] {
            devices.sync(device);
        }
    };
    settle(&mut devices);
    assert_eq!(
        shown(&devices.workspaces[1], SCRATCHPAD_BOARD_ID),
        both(&reference, false)
    );

    devices.workspaces[1]
        .set_note_link(&note, &reference, false)
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert!(workspace.sync_conflicts().unwrap().is_empty());
        assert_eq!(
            shown(workspace, SCRATCHPAD_BOARD_ID),
            both(&reference, false)[1..]
        );
    }
}
