#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions on a moment or a range of audio and video, pinned to the reviewed bytes.

use ticketd_core::{AnchorState, Attachment, DiscussionSource, FileLocator, Workspace};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

fn file(workspace: &mut Workspace, name: &str, bytes: &[u8]) -> Attachment {
    workspace
        .import_attachment_bytes(name, name, bytes, |_, _| true)
        .unwrap()
}

const MOMENT: FileLocator = FileLocator::Time {
    start_ms: 83_000,
    end_ms: None,
};
const RANGE: FileLocator = FileLocator::Time {
    start_ms: 83_000,
    end_ms: Some(95_500),
};

#[test]
fn a_moment_and_a_range_survive_reopening_on_audio_and_video() {
    let (dir, mut workspace) = workspace();
    let mut started = Vec::new();
    for (name, locator) in [("call.mp3", MOMENT), ("demo.mp4", RANGE)] {
        let media = file(&mut workspace, name, name.as_bytes());
        let discussion = workspace
            .start_file_discussion(&media.id, None, &locator, None, "Here?", None)
            .unwrap();
        started.push((discussion.id, locator));
    }
    drop(workspace);

    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    for (id, locator) in started {
        let shown = workspace.discussion(&id, 50, 0).unwrap().discussion;
        assert_eq!(shown.anchor_state, AnchorState::Attached { occurrence: 0 });
        let anchor = shown.file.unwrap();
        assert_eq!(anchor.pinned.locator, locator);
        assert_eq!(anchor.original, anchor.pinned);
    }
}

#[test]
fn a_shorter_replacement_leaves_the_time_on_the_reviewed_bytes() {
    let (dir, mut workspace) = workspace();
    let media = file(&mut workspace, "call.mp3", b"a long recording");
    let started = workspace
        .start_file_discussion(&media.id, None, &RANGE, None, "This part", None)
        .unwrap();
    let reviewed = started.file.unwrap().pinned;
    let shorter = dir.path().join("call.mp3");
    std::fs::write(&shorter, b"cut").unwrap();

    workspace
        .update_attachment_content(&media.id, &shorter, None)
        .unwrap();

    let after = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    assert_eq!(after.anchor_state, AnchorState::Changed);
    assert_eq!(after.file.unwrap().pinned, reviewed);

    workspace
        .relocate_file_discussion(&started.id, None, &MOMENT, None)
        .unwrap();
    drop(workspace);
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let moved = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    let anchor = moved.file.unwrap();
    assert_eq!(anchor.pinned.locator, MOMENT);
    assert_eq!(anchor.original, reviewed);
}

#[test]
fn a_time_is_refused_for_other_files_and_backwards_ranges() {
    let (_dir, mut workspace) = workspace();
    let note = file(&mut workspace, "note.txt", b"text");
    let media = file(&mut workspace, "call.mp3", b"sound");

    assert!(
        workspace
            .start_file_discussion(&note.id, None, &MOMENT, None, "?", None)
            .is_err()
    );
    for end in [83_000, 10_000] {
        let backwards = FileLocator::Time {
            start_ms: 83_000,
            end_ms: Some(end),
        };
        assert!(
            workspace
                .start_file_discussion(&media.id, None, &backwards, None, "?", None)
                .is_err()
        );
    }
    let source = DiscussionSource::attachment(&media.id);
    let page = workspace.discussions(&source, true, 50, 0).unwrap();
    assert!(page.discussions.is_empty());
}
