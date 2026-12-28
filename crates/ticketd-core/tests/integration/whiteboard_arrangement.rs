//! Groups and connectors on a board, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    MoveTarget, NewNote, Note, NoteChange, Place, SCRATCHPAD_BOARD_ID, SyncKind, SyncRecord,
    Workspace,
};

use crate::support::sync_desks::{Devices, desks};

fn workspace(directory: &tempfile::TempDir) -> Workspace {
    Workspace::open(directory.path().join("workspace.sqlite")).unwrap()
}

fn add(workspace: &mut Workspace, board: &str, body: &str, x: i64, y: i64) -> Note {
    let note = NewNote {
        body: body.into(),
        place: Place::At { x, y },
        from: None,
        copy_of: None,
        tags: Vec::new(),
    };
    workspace.add_note(board, note).unwrap()
}

/// What a board shows: each note's text, its group's name and what it points at, by text:
/// notes made in the same millisecond come in each desktop's own order.
fn arrangement(workspace: &Workspace, board: &str) -> Vec<(String, String, Vec<String>)> {
    let mut notes = workspace.board_notes(board).unwrap();
    notes.sort_by(|a, z| a.body.cmp(&z.body));
    let groups = workspace.board_groups(board).unwrap();
    let text = |id: &String| notes.iter().find(|n| n.id == *id).unwrap().body.clone();
    notes
        .iter()
        .map(|note| {
            let group = note.group.as_ref().map_or(String::new(), |id| {
                groups.iter().find(|g| g.id == *id).unwrap().name.clone()
            });
            (
                note.body.clone(),
                group,
                note.connects.iter().map(text).collect(),
            )
        })
        .collect()
}

fn row(body: &str, group: &str, to: &[&str]) -> (String, String, Vec<String>) {
    (
        body.into(),
        group.into(),
        to.iter().map(|to| (*to).into()).collect(),
    )
}

#[test]
fn connectors_and_groups_leave_with_a_note_and_come_back_with_it() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Spring").unwrap().id;
    let a = add(&mut workspace, &board, "A", 0, 0).id;
    let b = add(&mut workspace, &board, "B", 300, 0).id;
    let c = add(&mut workspace, &board, "C", 600, 0).id;

    workspace.connect_notes(&a, &b, true).unwrap();
    // Drawing it again adds nothing.
    workspace.connect_notes(&a, &b, true).unwrap();
    workspace.connect_notes(&b, &c, true).unwrap();
    let group = workspace.group_notes(&[b.clone(), c.clone()]).unwrap();
    assert_eq!(group.name, "New group");
    workspace
        .rename_group(&board, &group.id, " Launch ")
        .unwrap();

    let whole = [
        row("A", "", &["B"]),
        row("B", "Launch", &["C"]),
        row("C", "Launch", &[]),
    ];
    assert_eq!(arrangement(&workspace, &board), whole);

    workspace.set_note_withdrawn(&b, true, None).unwrap();
    assert_eq!(
        arrangement(&workspace, &board),
        [row("A", "", &[]), row("C", "Launch", &[])]
    );
    workspace.set_note_withdrawn(&c, true, None).unwrap();
    assert!(workspace.board_groups(&board).unwrap().is_empty());
    workspace.set_note_withdrawn(&b, false, None).unwrap();
    workspace.set_note_withdrawn(&c, false, None).unwrap();
    assert_eq!(arrangement(&workspace, &board), whole);

    // Removing a connector and ungrouping free the notes.
    workspace.connect_notes(&a, &b, false).unwrap();
    workspace
        .change_notes(
            [&b, &c]
                .map(|id| NoteChange {
                    id: id.clone(),
                    group: Some(String::new()),
                    ..NoteChange::default()
                })
                .into(),
        )
        .unwrap();
    assert_eq!(
        arrangement(&workspace, &board),
        [row("A", "", &[]), row("B", "", &["C"]), row("C", "", &[])]
    );
    assert!(workspace.board_groups(&board).unwrap().is_empty());
}

fn settle(devices: &mut Devices) {
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
}

fn file(workspace: &Workspace, kind: SyncKind, id: &str) -> String {
    workspace
        .export_sync_record(kind, id)
        .unwrap()
        .to_markdown()
}

/// Both desktops arrange Scratchpad and one named board apart, then sync.
#[test]
fn two_desktops_that_arrange_apart_keep_both_works() {
    for board_name in [None, Some("Spring")] {
        let mut devices = Devices::new(&["Desk A", "Desk B"]);
        let board = board_name.map_or_else(
            || SCRATCHPAD_BOARD_ID.to_owned(),
            |name| devices.workspaces[0].create_board(name).unwrap().id,
        );
        let ids = ["A", "B", "C", "D", "E"]
            .map(|body| add(&mut devices.workspaces[0], &board, body, 0, 0).id);
        let [a, b, c, d, e] = &ids;
        settle(&mut devices);

        let first = &mut devices.workspaces[0];
        first.connect_notes(a, b, true).unwrap();
        let launch = first.group_notes(&[c.clone(), d.clone()]).unwrap();
        first.rename_group(&board, &launch.id, "Launch").unwrap();
        let second = &mut devices.workspaces[1];
        second.connect_notes(a, c, true).unwrap();
        second.group_notes(std::slice::from_ref(e)).unwrap();
        // One moves a note that the other has just grouped.
        second
            .change_notes(vec![NoteChange {
                id: c.clone(),
                x: Some(500),
                ..NoteChange::default()
            }])
            .unwrap();
        settle(&mut devices);

        let expected = [
            row("A", "", &["B", "C"]),
            row("B", "", &[]),
            row("C", "Launch", &[]),
            row("D", "Launch", &[]),
            row("E", "New group", &[]),
        ];
        for workspace in &devices.workspaces {
            assert!(workspace.sync_conflicts().unwrap().is_empty());
            let mut shown = arrangement(workspace, &board);
            for row in &mut shown {
                row.2.sort();
            }
            assert_eq!(shown, expected, "{board_name:?}");
            assert_eq!(workspace.show_note(c).unwrap().x, 500);
        }

        // A true clash: each regroups and renames the same things. Both agree after.
        devices.workspaces[0]
            .rename_group(&board, &launch.id, "March")
            .unwrap();
        devices.workspaces[1]
            .rename_group(&board, &launch.id, "April")
            .unwrap();
        devices.workspaces[0]
            .group_notes(std::slice::from_ref(b))
            .unwrap();
        devices.workspaces[1]
            .group_notes(std::slice::from_ref(b))
            .unwrap();
        settle(&mut devices);
        for workspace in &devices.workspaces {
            assert!(workspace.sync_conflicts().unwrap().is_empty());
        }
        let [one, two] = [0, 1].map(|device| {
            let workspace = &devices.workspaces[device];
            let mut groups = workspace.board_groups(&board).unwrap();
            let mut notes = workspace.board_notes(&board).unwrap();
            // Notes made in the same millisecond come in each desktop's own order.
            groups.sort_by(|a, z| a.id.cmp(&z.id));
            notes.sort_by(|a, z| a.id.cmp(&z.id));
            (groups, notes)
        });
        assert_eq!(one, two);
        assert!(one.0.iter().any(|group| group.name == "March"));
        assert!(
            one.1
                .iter()
                .all(|note| note.body != "B" || note.group.is_some())
        );

        // Ungrouping and disconnecting travel too.
        devices.workspaces[0].connect_notes(a, b, false).unwrap();
        devices.workspaces[0]
            .change_notes(vec![NoteChange {
                id: e.clone(),
                group: Some(String::new()),
                ..NoteChange::default()
            }])
            .unwrap();
        settle(&mut devices);
        let other = &devices.workspaces[1];
        assert_eq!(other.show_note(e).unwrap().group, None);
        assert_eq!(
            other.show_note(a).unwrap().connects,
            std::slice::from_ref(c)
        );
    }
}

/// Scratchpad is not uploaded as it is created, so groups made before the first
/// sync must still take their names along.
#[test]
fn a_scratchpad_group_made_before_sync_reaches_the_other_desktop() {
    let desks = desks();
    let mut first = desks.desk("Desk A");
    let a = add(&mut first, SCRATCHPAD_BOARD_ID, "A", 0, 0).id;
    let group = first.group_notes(&[a]).unwrap();
    let folder = first
        .sync_upload_workspace(&desks.remote, "Test")
        .unwrap()
        .folder
        .unwrap();
    let second = desks.empty_peer("Desk B", &folder);
    let mut devices = Devices {
        remote: desks.remote.clone(),
        folder: desks.folder(),
        desks,
        names: vec!["Desk A".into(), "Desk B".into()],
        workspaces: vec![first, second],
    };
    settle(&mut devices);
    let other = &devices.workspaces[1];
    assert_eq!(other.board_groups(SCRATCHPAD_BOARD_ID).unwrap(), [group]);
}

#[test]
fn arranged_files_round_trip_and_a_backup_keeps_them() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Spring").unwrap().id;
    let a = add(&mut workspace, &board, "A", 0, 0).id;
    let b = add(&mut workspace, &board, "B", 300, 0).id;
    workspace.connect_notes(&a, &b, true).unwrap();
    let group = workspace.group_notes(std::slice::from_ref(&b)).unwrap();
    for (kind, id) in [
        (SyncKind::Note, &a),
        (SyncKind::Note, &b),
        (SyncKind::Board, &board),
    ] {
        let text = file(&workspace, kind, id);
        assert_eq!(SyncRecord::parse(&text).unwrap().to_markdown(), text);
    }

    let backup = directory.path().join("backup.ticketd");
    workspace.backup(&backup).unwrap();
    let path = directory.path().join("restored.sqlite");
    Workspace::restore(&path, &backup).unwrap();
    let restored = Workspace::open(&path).unwrap();
    assert_eq!(restored.board_groups(&board).unwrap(), [group]);
    assert_eq!(
        arrangement(&restored, &board),
        arrangement(&workspace, &board)
    );
}

/// Nothing new lands on a group, whose box is taller than its notes.
#[test]
fn a_new_note_keeps_clear_of_a_group() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Spring").unwrap().id;
    let a = add(&mut workspace, &board, "A", 84, 172).id;
    let mut place = |body: &str| {
        let note = NewNote {
            body: body.into(),
            place: Place::Free {
                after: None,
                view_width: Some(400),
            },
            from: None,
            copy_of: None,
            tags: Vec::new(),
        };
        workspace.add_note(&board, note).unwrap()
    };
    // Room for a 44px note above a note at 172, until its group takes 44px more.
    assert_eq!(place("Above").y, 64);
    workspace.group_notes(&[a]).unwrap();
    let note = NewNote {
        body: "Below".into(),
        place: Place::Free {
            after: None,
            view_width: Some(400),
        },
        from: None,
        copy_of: None,
        tags: Vec::new(),
    };
    assert!(workspace.add_note(&board, note).unwrap().y > 172);
}

/// A move takes notes, their connectors to each other and their identity; it
/// leaves their group and the notes behind them, and comes back whole.
#[test]
fn a_move_takes_notes_to_another_board_and_back() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Spring").unwrap().id;
    let target = workspace.create_board("Gift wrapping").unwrap().id;
    add(&mut workspace, &target, "Ribbon", 84, 64);
    let [a, b, c] = ["A", "B", "C"].map(|body| add(&mut workspace, &board, body, 0, 0).id);
    workspace.connect_notes(&a, &b, true).unwrap();
    workspace.connect_notes(&b, &c, true).unwrap();
    workspace.connect_notes(&c, &a, true).unwrap();
    let group = workspace.group_notes(&[b.clone(), c.clone()]).unwrap();
    workspace.rename_group(&board, &group.id, "Launch").unwrap();
    let before = workspace.board_notes(&board).unwrap();
    let whole = arrangement(&workspace, &board);

    let moved = workspace
        .move_notes(
            &[a.clone(), b.clone()],
            MoveTarget::Board { id: target.clone() },
        )
        .unwrap();

    assert_eq!(
        (moved.board_name.as_str(), moved.created),
        ("Gift wrapping", false)
    );
    // C stays where it was, without its connectors to what left.
    let mut left = before[2].clone();
    left.connects.clear();
    assert_eq!(workspace.board_notes(&board).unwrap(), [left]);
    assert_eq!(
        arrangement(&workspace, &target),
        [
            row("A", "", &["B"]),
            row("B", "", &[]),
            row("Ribbon", "", &[])
        ]
    );
    // The same notes, beside what was there.
    let places = |id: &str| {
        let note = workspace.show_note(id).unwrap();
        (note.board_id, note.x, note.y, note.created_at)
    };
    assert_eq!(
        [places(&a), places(&b)],
        [
            (target.clone(), 348, 64, before[0].created_at.clone()),
            (target.clone(), 612, 64, before[1].created_at.clone()),
        ]
    );

    workspace.set_note_move(&moved, true).unwrap();
    assert_eq!(arrangement(&workspace, &board), whole);
    let undone = workspace.board_notes(&board).unwrap();
    assert_eq!(undone, before);
    workspace.set_note_move(&moved, false).unwrap();
    assert_eq!(workspace.board_notes(&board).unwrap().len(), 1);

    // All or none: one note that is gone moves nothing.
    let error = workspace.move_notes(
        &[c.clone(), "gone".into()],
        MoveTarget::Board { id: target },
    );
    assert!(error.is_err());
    assert_eq!(workspace.board_notes(&board).unwrap().len(), 1);
}

#[test]
fn undoing_a_move_takes_back_the_board_it_made() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = add(&mut workspace, SCRATCHPAD_BOARD_ID, "A thought", 84, 64);
    let moved = workspace
        .move_notes(
            std::slice::from_ref(&note.id),
            MoveTarget::New {
                name: " Autumn ".into(),
            },
        )
        .unwrap();
    assert!(moved.created);
    let names = |workspace: &Workspace| {
        workspace
            .boards()
            .unwrap()
            .into_iter()
            .map(|board| board.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&workspace), ["Scratchpad", "Autumn"]);

    workspace.set_note_move(&moved, true).unwrap();
    assert_eq!(names(&workspace), ["Scratchpad"]);
    workspace.set_note_move(&moved, false).unwrap();
    assert_eq!(names(&workspace), ["Scratchpad", "Autumn"]);

    // A note that reached the board meanwhile keeps it in the gallery.
    add(&mut workspace, &moved.board_id, "Another", 348, 64);
    workspace.set_note_move(&moved, true).unwrap();
    assert_eq!(names(&workspace), ["Scratchpad", "Autumn"]);
}

/// One desktop moves notes while the other rewrites one of them.
#[test]
fn a_move_reaches_the_other_desktop_as_a_move() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let board = devices.workspaces[0].create_board("Spring").unwrap().id;
    let [a, b, c] =
        ["A", "B", "C"].map(|body| add(&mut devices.workspaces[0], &board, body, 0, 0).id);
    devices.workspaces[0].connect_notes(&a, &b, true).unwrap();
    devices.workspaces[0].connect_notes(&b, &c, true).unwrap();
    devices.workspaces[0]
        .group_notes(std::slice::from_ref(&a))
        .unwrap();
    settle(&mut devices);

    let moved = devices.workspaces[0]
        .move_notes(
            &[a.clone(), b.clone()],
            MoveTarget::New {
                name: "Gifts".into(),
            },
        )
        .unwrap();
    devices.workspaces[1]
        .change_notes(vec![NoteChange {
            id: a.clone(),
            body: Some("A, rewritten".into()),
            ..NoteChange::default()
        }])
        .unwrap();
    settle(&mut devices);

    for workspace in &devices.workspaces {
        assert!(workspace.sync_conflicts().unwrap().is_empty());
        assert_eq!(
            arrangement(workspace, &moved.board_id),
            [row("A, rewritten", "", &["B"]), row("B", "", &[])]
        );
        assert_eq!(arrangement(workspace, &board), [row("C", "", &[])]);
    }

    devices.workspaces[0].set_note_move(&moved, true).unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(workspace.boards().unwrap().len(), 2);
        assert_eq!(workspace.board_notes(&board).unwrap().len(), 3);
        assert_eq!(workspace.show_note(&a).unwrap().body, "A, rewritten");
    }
}

#[test]
fn search_looks_at_board_names_and_the_words_of_every_note() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let board = workspace.create_board("Paper names").unwrap().id;
    add(&mut workspace, SCRATCHPAD_BOARD_ID, "Gift note", 84, 64);
    let listed = add(
        &mut workspace,
        &board,
        "**Photos**\n- Paper close-ups",
        0,
        0,
    );
    let gone = add(&mut workspace, &board, "paper, taken back", 0, 100);
    workspace.set_note_withdrawn(&gone.id, true, None).unwrap();
    let trashed = workspace.create_board("Old paper").unwrap().id;
    add(&mut workspace, &trashed, "paper in Trash", 0, 0);
    workspace.set_board_trashed(&trashed, true).unwrap();

    let found = workspace.search_whiteboards(" PAPER ").unwrap();
    assert_eq!(
        found
            .boards
            .iter()
            .map(|b| (b.name.as_str(), b.count))
            .collect::<Vec<_>>(),
        [("Paper names", 1)]
    );
    assert_eq!(
        found
            .notes
            .iter()
            .map(|n| (n.id.as_str(), n.board.as_str(), n.line.as_str()))
            .collect::<Vec<_>>(),
        [(listed.id.as_str(), "Paper names", "Paper close-ups")]
    );
    // Words, not Markdown marks; no words find nothing.
    assert!(workspace.search_whiteboards("**").unwrap().notes.is_empty());
    assert!(
        workspace
            .search_whiteboards("  ")
            .unwrap()
            .boards
            .is_empty()
    );
}

#[test]
fn search_and_moves_leave_trash_alone() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let spring = workspace.create_board("Spring").unwrap().id;
    let gift = workspace.create_board("Gift").unwrap().id;
    let kept = add(&mut workspace, &spring, "paper kept", 0, 0).id;
    let binned = add(&mut workspace, &spring, "paper binned", 0, 200).id;
    workspace
        .set_notes_trashed(std::slice::from_ref(&binned), true)
        .unwrap();
    let found = workspace.search_whiteboards("paper").unwrap();
    assert_eq!(found.notes.len(), 1);
    workspace
        .tag_notes(std::slice::from_ref(&kept), "ideas", true)
        .unwrap();
    let found = workspace.search_whiteboards("paper").unwrap();
    assert_eq!(found.notes[0].tags, ["ideas"]);
    let to_gift = || MoveTarget::Board { id: gift.clone() };
    assert!(workspace.move_notes(&[binned], to_gift()).is_err());

    workspace.set_board_trashed(&gift, true).unwrap();
    assert!(
        workspace
            .search_whiteboards("gift")
            .unwrap()
            .boards
            .is_empty()
    );
    assert!(
        workspace
            .move_notes(std::slice::from_ref(&kept), to_gift())
            .is_err()
    );
    workspace.set_board_trashed(&gift, false).unwrap();
    let moved = workspace
        .move_notes(std::slice::from_ref(&kept), to_gift())
        .unwrap();
    assert_eq!(workspace.board_notes(&gift).unwrap()[0].tags, ["ideas"]);
    workspace.set_board_trashed(&spring, true).unwrap();
    assert!(workspace.set_note_move(&moved, true).is_err());
}
