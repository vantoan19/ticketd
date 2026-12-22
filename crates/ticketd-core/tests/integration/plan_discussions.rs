#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions on a Plan, and the spec Document's discussions reached from it.

use ticketd_core::{AnchorState, DiscussionSource, Error, NewSelection, Workspace};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn a_plan_owns_its_own_discussions() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    let source = DiscussionSource::plan(&plan.id);

    let started = workspace
        .start_discussion(&source, None, "Is this the right order?", None)
        .unwrap();

    assert_eq!(started.source, source);
    assert_eq!(started.anchor_state, AnchorState::Whole);
    let page = workspace.discussions(&source, false, 50, 0).unwrap();
    assert_eq!(page.discussions, vec![started.clone()]);
    let resolved = workspace
        .set_discussion_resolved(&started.id, true)
        .unwrap();
    assert!(resolved.resolved_at.is_some());
    assert_eq!(resolved.source, source);
    workspace
        .set_discussion_resolved(&started.id, false)
        .unwrap();
    workspace
        .reply_to_discussion(&started.id, None, "Yes.", None)
        .unwrap();
    assert_eq!(
        workspace
            .discussion(&started.id, 50, 0)
            .unwrap()
            .entries
            .len(),
        2
    );
}

#[test]
fn a_plan_discussion_is_about_the_whole_plan() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    let selection = NewSelection {
        quote: "retries".into(),
        ..Default::default()
    };

    let refused = workspace.start_discussion(
        &DiscussionSource::plan(&plan.id),
        Some(&selection),
        "?",
        None,
    );

    assert!(matches!(refused, Err(Error::SelectionNotFound)));
    let unknown = workspace.start_discussion(&DiscussionSource::plan("nope"), None, "?", None);
    assert!(matches!(unknown, Err(Error::PlanNotFound(_))));
}

#[test]
fn an_archived_plan_keeps_its_discussions_read_only() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    let source = DiscussionSource::plan(&plan.id);
    let started = workspace
        .start_discussion(&source, None, "Why?", None)
        .unwrap();
    workspace.change_plan(&plan.id, None, Some(true)).unwrap();

    for refused in [
        workspace
            .start_discussion(&source, None, "More", None)
            .map(drop),
        workspace
            .reply_to_discussion(&started.id, None, "More", None)
            .map(drop),
        workspace
            .set_discussion_resolved(&started.id, true)
            .map(drop),
    ] {
        assert!(matches!(refused, Err(Error::PlanArchived)), "{refused:?}");
    }
    assert_eq!(
        workspace
            .discussions(&source, false, 50, 0)
            .unwrap()
            .discussions
            .len(),
        1
    );
}
