//! What two desktops settle on their own, and what a note keeps through sync.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    BoardOperation, NewNote, Note, NoteChange, NoteSource, Place, SCRATCHPAD_BOARD_ID, SyncKind,
    Workspace, WriteRequest,
    sync::{SyncChoice, SyncResolution},
};

use crate::support::sync_desks::Devices;

const ORDERS: [[usize; 2]; 2] = [[0, 1], [1, 0]];

fn desks() -> Devices {
    Devices::new(&["Desk A", "Desk B"])
}

fn settle(devices: &mut Devices) {
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
}

fn shared(devices: &mut Devices) -> Note {
    let note = devices.workspaces[0].create_note("Gift note?").unwrap();
    settle(devices);
    note
}

/// The person rewrites the note on one desktop.
fn write(workspace: &mut Workspace, id: &str, body: &str) {
    let change = NoteChange {
        id: id.into(),
        body: Some(body.into()),
        ..NoteChange::default()
    };
    workspace.change_notes(vec![change]).unwrap();
}

/// An agent rewrites it on another.
fn rewrite(workspace: &mut Workspace, id: &str, agent: &str, body: &str) {
    let change = BoardOperation::Change {
        note: id.into(),
        body: Some(body.into()),
        was: Some("Gift note?".into()),
        x: None,
        y: None,
        width: None,
        color: None,
        group: None,
    };
    workspace
        .apply_board_operations(vec![change], Some(agent))
        .unwrap();
}

fn by(workspace: &Workspace, id: &str) -> (String, Option<String>) {
    let note = workspace.show_note(id).unwrap();
    (note.body, note.author)
}

/// Settle the text in review with one side's.
fn choose(workspace: &mut Workspace, id: &str, choice: SyncChoice) {
    let conflict = workspace.sync_conflict(SyncKind::Note, id).unwrap();
    let fields: Vec<_> = conflict.fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(fields, ["body"]);
    let resolution = SyncResolution {
        field: "body".into(),
        detected_at: conflict.fields[0].detected_at.clone(),
        choice,
    };
    workspace
        .resolve_sync_conflict(SyncKind::Note, id, &[resolution])
        .unwrap();
    assert!(workspace.sync_conflicts().unwrap().is_empty());
}

#[test]
fn a_name_goes_only_with_the_words_it_wrote() {
    let person = ("By hand".to_owned(), None);
    let agent = ("By the agent".to_owned(), Some("claude".to_owned()));
    for order in ORDERS {
        for remote in [false, true] {
            let mut devices = desks();
            let id = shared(&mut devices).id;
            write(&mut devices.workspaces[0], &id, &person.0);
            rewrite(&mut devices.workspaces[1], &id, "claude", &agent.0);
            devices.sync(order[0]);
            assert_eq!(devices.sync(order[1]).conflicts, 1);
            let both = [&person, &agent];
            let second = &mut devices.workspaces[order[1]];
            assert_eq!(&by(second, &id), both[order[1]], "the local words wait");
            let choice = if remote {
                SyncChoice::Remote
            } else {
                SyncChoice::Local
            };
            choose(second, &id, choice);
            let chosen = if remote { order[0] } else { order[1] };
            assert_eq!(&by(second, &id), both[chosen], "{order:?}");
        }
    }
}

#[test]
fn two_agents_names_are_never_a_review_of_their_own() {
    for order in ORDERS {
        let mut devices = desks();
        let id = shared(&mut devices).id;
        rewrite(&mut devices.workspaces[0], &id, "claude", "Same words");
        rewrite(&mut devices.workspaces[1], &id, "codex", "Same words");
        devices.sync(order[0]);
        assert_eq!(devices.sync(order[1]).conflicts, 0);
        settle(&mut devices);
        assert_eq!(
            by(&devices.workspaces[0], &id),
            by(&devices.workspaces[1], &id)
        );
    }
}

#[test]
fn a_rewrite_that_syncs_in_leaves_no_chat_of_this_desktop_behind() {
    let mut devices = desks();
    let note = devices.workspaces[0]
        .add_note(
            SCRATCHPAD_BOARD_ID,
            NewNote {
                body: "From a Chat".into(),
                place: Place::At { x: 84, y: 64 },
                tags: Vec::new(),
                from: Some(NoteSource {
                    author: "claude".into(),
                    chat_id: "chat-on-a".into(),
                }),
                copy_of: None,
            },
        )
        .unwrap();
    settle(&mut devices);
    write(&mut devices.workspaces[1], &note.id, "By hand");
    settle(&mut devices);
    let here = devices.workspaces[0].show_note(&note.id).unwrap();
    assert_eq!(
        (here.body.as_str(), here.author, here.chat_id),
        ("By hand", None, None)
    );
}

#[test]
fn a_place_comes_whole_from_one_desktop_when_both_moved_the_note() {
    for order in ORDERS {
        let mut devices = desks();
        let id = shared(&mut devices).id;
        let board = devices.workspaces[0].create_board("Spring").unwrap().id;
        settle(&mut devices);
        let at = |devices: &Devices, device: usize| {
            let note = devices.workspaces[device].show_note(&id).unwrap();
            (note.board_id, note.x, note.y)
        };
        let (_, x, y) = at(&devices, 0);
        // A moves it to another board; B drags it down where it was.
        devices.workspaces[0]
            .move_notes(
                std::slice::from_ref(&id),
                ticketd_core::MoveTarget::Board { id: board.clone() },
            )
            .unwrap();
        devices.workspaces[0]
            .change_notes(vec![NoteChange {
                id: id.clone(),
                x: Some(x + 264),
                y: Some(y),
                ..NoteChange::default()
            }])
            .unwrap();
        devices.workspaces[1]
            .change_notes(vec![NoteChange {
                id: id.clone(),
                y: Some(y + 336),
                ..NoteChange::default()
            }])
            .unwrap();
        let sides = [at(&devices, 0), at(&devices, 1)];
        devices.sync(order[0]);
        devices.sync(order[1]);
        settle(&mut devices);
        assert!(sides.contains(&at(&devices, 0)), "{:?}", at(&devices, 0));
        assert_eq!(at(&devices, 0), at(&devices, 1));
    }
}

#[test]
fn a_change_of_text_beats_an_undo_of_the_note_on_another_desktop() {
    for order in ORDERS {
        let mut devices = desks();
        let id = shared(&mut devices).id;
        devices.workspaces[0]
            .write(
                Some("undo-1"),
                WriteRequest::SetNoteWithdrawn {
                    id: id.clone(),
                    withdrawn: true,
                    was: Some("Gift note?".into()),
                },
            )
            .unwrap();
        write(&mut devices.workspaces[1], &id, "Kept after all");
        devices.sync(order[0]);
        devices.sync(order[1]);
        settle(&mut devices);
        for workspace in &devices.workspaces {
            assert_eq!(
                workspace.show_note(&id).unwrap().body,
                "Kept after all",
                "{order:?}"
            );
        }
    }
}

#[test]
fn undo_does_not_take_back_a_note_that_says_something_else_now() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("w.sqlite")).unwrap();
    let id = workspace.create_note("Gift note?").unwrap().id;
    write(&mut workspace, &id, "Gift note, rewritten");
    assert!(matches!(
        workspace.set_note_withdrawn(&id, true, Some("Gift note?")),
        Err(ticketd_core::Error::NoteChanged)
    ));
    assert_eq!(
        workspace.show_note(&id).unwrap().body,
        "Gift note, rewritten"
    );
}

#[test]
fn a_place_far_off_the_canvas_is_held_where_every_desktop_can_read_it() {
    let mut devices = desks();
    let far = devices.workspaces[0]
        .add_note(
            SCRATCHPAD_BOARD_ID,
            NewNote {
                body: "Far".into(),
                place: Place::At {
                    x: i64::MAX,
                    y: -5_000_000_000,
                },
                tags: Vec::new(),
                from: None,
                copy_of: None,
            },
        )
        .unwrap();
    assert_eq!((far.x, far.y), (1_000_000, -1_000_000));
    devices.workspaces[0]
        .change_notes(vec![NoteChange {
            id: far.id.clone(),
            x: Some(i64::MIN),
            y: Some(i64::MAX),
            ..NoteChange::default()
        }])
        .unwrap();
    // Arranging around it does not overflow.
    devices.workspaces[0].create_note("Near").unwrap();
    devices.workspaces[0]
        .duplicate_notes(std::slice::from_ref(&far.id))
        .unwrap();
    settle(&mut devices);
    let there = devices.workspaces[1].show_note(&far.id).unwrap();
    assert_eq!((there.x, there.y), (-1_000_000, 1_000_000));
}

#[test]
fn a_hand_merged_text_is_saved_for_a_note_that_is_off_its_board() {
    for trashed in [true, false] {
        let mut devices = desks();
        let id = shared(&mut devices).id;
        write(&mut devices.workspaces[0], &id, "By hand");
        write(&mut devices.workspaces[1], &id, "Another way");
        devices.sync(0);
        assert_eq!(devices.sync(1).conflicts, 1);
        let second = &mut devices.workspaces[1];
        if trashed {
            second
                .set_notes_trashed(std::slice::from_ref(&id), true)
                .unwrap();
        } else {
            second.set_note_withdrawn(&id, true, None).unwrap();
        }
        choose(second, &id, SyncChoice::Edited("Both ways".into()));
    }
}

#[test]
fn an_undone_note_stays_undone_when_both_desktops_say_the_same() {
    for order in ORDERS {
        let mut devices = desks();
        let id = shared(&mut devices).id;
        write(&mut devices.workspaces[0], &id, "Agreed words");
        devices.workspaces[0]
            .set_note_withdrawn(&id, true, Some("Agreed words"))
            .unwrap();
        write(&mut devices.workspaces[1], &id, "Agreed words");
        devices.sync(order[0]);
        devices.sync(order[1]);
        settle(&mut devices);
        for workspace in &devices.workspaces {
            assert!(workspace.show_note(&id).is_err(), "{order:?}");
        }
    }
}
