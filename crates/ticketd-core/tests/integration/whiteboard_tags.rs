//! Tags on notes, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    Error, NewNote, Note, Place, SCRATCHPAD_BOARD_ID, SyncKind, Workspace, WriteRequest,
    WriteResult,
};

use crate::support::sync_desks::Devices;

fn workspace(directory: &tempfile::TempDir) -> Workspace {
    Workspace::open(directory.path().join("workspace.sqlite")).unwrap()
}

fn tagged(workspace: &mut Workspace, board: &str, body: &str, tags: &[&str]) -> Note {
    workspace
        .add_note(
            board,
            NewNote {
                body: body.into(),
                place: Place::At { x: 84, y: 64 },
                tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
                from: None,
                copy_of: None,
            },
        )
        .unwrap()
}

fn tags(workspace: &Workspace, id: &str) -> Vec<String> {
    workspace.show_note(id).unwrap().tags
}

fn choices(workspace: &Workspace) -> Vec<String> {
    workspace
        .note_tag_choices()
        .unwrap()
        .into_iter()
        .filter(|choice| !choice.grouped)
        .map(|choice| choice.name)
        .collect()
}

#[test]
fn a_note_takes_ungrouped_tags_and_hashtags_in_its_text_stay_text() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let pasted = workspace
        .create_note("# Heading\n- Order #204, not #paper")
        .unwrap();
    assert!(pasted.tags.is_empty());
    assert!(choices(&workspace).is_empty());

    let spring = workspace.create_board("Spring").unwrap();
    let note = tagged(&mut workspace, &spring.id, "Kraft", &["Paper ", "pricing"]);
    assert_eq!(note.tags, ["paper", "pricing"]);
    // Oldest first, as they were made.
    tagged(&mut workspace, &spring.id, "Box", &["packaging"]);
    assert_eq!(choices(&workspace), ["paper", "pricing", "packaging"]);

    // Only the notes that change come back, so Undo takes back just those.
    let both = [note.id.clone(), pasted.id.clone()];
    let changed = workspace.tag_notes(&both, "paper", true).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].tags, ["paper"]);
    assert!(
        workspace
            .tag_notes(&both, "paper", true)
            .unwrap()
            .is_empty()
    );
    workspace.tag_notes(&both, "paper", false).unwrap();
    assert!(tags(&workspace, &pasted.id).is_empty());
    assert_eq!(tags(&workspace, &note.id), ["pricing"]);

    // A copy keeps its tags.
    let copy = workspace
        .duplicate_notes(std::slice::from_ref(&note.id))
        .unwrap();
    assert_eq!(copy[0].tags, ["pricing"]);
}

#[test]
fn a_grouped_tag_is_not_offered_and_settings_counts_notes() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let note = tagged(&mut workspace, SCRATCHPAD_BOARD_ID, "Kraft", &["paper"]);
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();

    assert_eq!(choices(&workspace), ["paper"]);
    assert!(matches!(
        workspace.tag_notes(std::slice::from_ref(&note.id), "bug", true),
        Err(Error::TagBecameGroupChoice)
    ));
    assert_eq!(tags(&workspace, &note.id), ["paper"]);

    let count = |workspace: &Workspace| {
        workspace
            .ticket_tag_vocabulary()
            .unwrap()
            .tags
            .into_iter()
            .find(|tag| tag.name == "paper")
            .unwrap()
            .note_usage_count
    };
    assert_eq!(count(&workspace), 1);
    workspace.set_note_withdrawn(&note.id, true, None).unwrap();
    assert_eq!(count(&workspace), 0);
}

#[test]
fn a_filter_lists_notes_with_every_tag_from_every_board() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let spring = workspace.create_board("Spring").unwrap();
    let gone = workspace.create_board("Gone").unwrap();
    tagged(&mut workspace, SCRATCHPAD_BOARD_ID, "One", &["paper"]);
    tagged(&mut workspace, &spring.id, "Two", &["paper", "pricing"]);
    tagged(&mut workspace, &gone.id, "Three", &["paper"]);
    let taken = tagged(&mut workspace, &spring.id, "Four", &["paper"]);
    workspace.set_note_withdrawn(&taken.id, true, None).unwrap();
    workspace.set_board_trashed(&gone.id, true).unwrap();

    let found = |workspace: &Workspace, tags: &[&str]| {
        let tags: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
        workspace
            .tagged_notes(&tags)
            .unwrap()
            .into_iter()
            .map(|found| (found.note.body, found.board))
            .collect::<Vec<_>>()
    };
    // The last one written first.
    assert_eq!(
        found(&workspace, &["paper"]),
        [
            ("Two".to_owned(), "Spring".to_owned()),
            ("One".to_owned(), "Scratchpad".to_owned())
        ]
    );
    assert_eq!(found(&workspace, &["paper", "pricing"]).len(), 1);
}

#[test]
fn tags_from_two_desktops_are_both_kept_and_survive_a_restore() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let note = devices.workspaces[0].create_note("Kraft").unwrap();
    let settle = |devices: &mut Devices| {
        for device in [0, 1, 0, 1] {
            devices.sync(device);
        }
    };
    settle(&mut devices);

    let ids = std::slice::from_ref(&note.id);
    devices.workspaces[0].tag_notes(ids, "paper", true).unwrap();
    let request = WriteRequest::TagNotes {
        ids: ids.to_vec(),
        tag: "launch".into(),
        present: true,
        restore: false,
    };
    assert!(matches!(
        devices.workspaces[1].write(Some("tag-1"), request).unwrap(),
        WriteResult::Notes(changed) if changed.len() == 1
    ));
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert!(workspace.sync_conflicts().unwrap().is_empty());
        // Each desktop keeps the order it learned them in.
        let mut both = tags(workspace, &note.id);
        both.sort();
        assert_eq!(both, ["launch", "paper"]);
    }
    let file = |workspace: &Workspace| {
        workspace
            .export_sync_record(SyncKind::Note, &note.id)
            .unwrap()
            .to_markdown()
    };
    assert_eq!(file(&devices.workspaces[0]), file(&devices.workspaces[1]));

    devices.workspaces[1]
        .tag_notes(ids, "paper", false)
        .unwrap();
    settle(&mut devices);
    assert_eq!(tags(&devices.workspaces[0], &note.id), ["launch"]);

    let directory = tempfile::tempdir().unwrap();
    let backup = directory.path().join("backup.ticketd");
    devices.workspaces[0].backup(&backup).unwrap();
    let restored = directory.path().join("restored.sqlite");
    Workspace::restore(&restored, &backup).unwrap();
    assert_eq!(
        tags(&Workspace::open(&restored).unwrap(), &note.id),
        ["launch"]
    );
}

#[test]
fn a_tag_that_became_a_group_value_stays_with_copies_and_undo() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = workspace(&directory);
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let removal = workspace.remove_ticket_tag_group(&group.id).unwrap();
    let note = tagged(&mut workspace, SCRATCHPAD_BOARD_ID, "Kraft", &["bug"]);
    let other = tagged(&mut workspace, SCRATCHPAD_BOARD_ID, "Box", &[]);
    workspace.undo_ticket_tag_group_removal(&removal).unwrap();
    let ids = std::slice::from_ref(&note.id);

    assert_eq!(workspace.duplicate_notes(ids).unwrap()[0].tags, ["bug"]);
    // A rewrite saved beside its note.
    let rewrite = NewNote {
        body: "Kraft paper".into(),
        place: Place::At { x: 84, y: 64 },
        tags: vec!["bug".into()],
        from: None,
        copy_of: Some(note.id.clone()),
    };
    let beside = workspace.add_note(SCRATCHPAD_BOARD_ID, rewrite).unwrap();
    assert_eq!(beside.tags, ["bug"]);
    // Taken off, then put back by Undo.
    workspace.tag_notes(ids, "bug", false).unwrap();
    workspace.restore_note_tag(ids, "bug").unwrap();
    assert_eq!(tags(&workspace, &note.id), ["bug"]);
    // Newly chosen, it is still refused.
    assert!(matches!(
        workspace.tag_notes(std::slice::from_ref(&other.id), "bug", true),
        Err(Error::TagBecameGroupChoice)
    ));
}
