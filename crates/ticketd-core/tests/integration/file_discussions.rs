#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions on a File: the whole File or a region of an image, pinned to the revision
//! and bytes that were reviewed.

use ticketd_core::{
    AnchorState, Attachment, DiscussionSource, FileLocator, HtmlStep, OutcomeTicket, Workspace,
    WriteRequest, WriteResult,
};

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

fn replace(workspace: &mut Workspace, dir: &std::path::Path, file: &Attachment, bytes: &[u8]) {
    let next = dir.join(&file.original_filename);
    std::fs::write(&next, bytes).unwrap();
    workspace
        .update_attachment_content(&file.id, &next, None)
        .unwrap();
}

const REGION: FileLocator = FileLocator::ImageRegion {
    x: 1000,
    y: 2000,
    width: 500,
    height: 250,
};

#[test]
fn a_comment_on_a_file_records_the_reviewed_revision_and_bytes() {
    let (_dir, mut workspace) = workspace();
    let file = file(&mut workspace, "screen.png", b"first");
    let source = DiscussionSource::attachment(&file.id);

    let started = workspace
        .start_discussion(&source, None, "Is this the right screen?", None)
        .unwrap();

    let page = workspace.discussions(&source, false, 50, 0).unwrap();
    assert_eq!(page.discussions[0].id, started.id);
    let shown = &page.discussions[0];
    assert_eq!(shown.anchor_state, AnchorState::Whole);
    let anchor = shown.file.as_ref().unwrap();
    assert_eq!(anchor.pinned.locator, FileLocator::Whole);
    assert_eq!(anchor.pinned.filename, "screen.png");
    assert!(anchor.pinned.revision_id.is_some());
    assert!(anchor.pinned.payload_id.is_some());
    assert!(anchor.reviewed_available);
    assert_eq!(anchor.original, anchor.pinned);
}

#[test]
fn replacement_leaves_the_pin_on_the_reviewed_bytes_until_the_person_relocates_it() {
    let (dir, mut workspace) = workspace();
    let file = file(&mut workspace, "screen.png", b"first");
    let started = workspace
        .start_file_discussion(&file.id, None, &REGION, None, "This button", None)
        .unwrap();
    assert_eq!(
        started.anchor_state,
        AnchorState::Attached { occurrence: 0 }
    );
    let reviewed = started.file.unwrap().pinned;

    replace(&mut workspace, dir.path(), &file, b"second version");

    let changed = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    assert_eq!(changed.anchor_state, AnchorState::Changed);
    assert_eq!(changed.file.as_ref().unwrap().pinned, reviewed);

    let moved_to = FileLocator::ImageRegion {
        x: 3000,
        y: 3000,
        width: 100,
        height: 100,
    };
    let moved = workspace
        .relocate_file_discussion(&started.id, None, &moved_to, None)
        .unwrap();
    assert_eq!(moved.anchor_state, AnchorState::Attached { occurrence: 0 });
    let anchor = moved.file.unwrap();
    assert_eq!(anchor.pinned.locator, moved_to);
    assert_ne!(anchor.pinned.payload_id, reviewed.payload_id);
    assert_eq!(anchor.original, reviewed);
}

#[test]
fn a_region_is_refused_for_the_wrong_file_bounds_or_a_stale_view() {
    let (dir, mut workspace) = workspace();
    let note = file(&mut workspace, "note.txt", b"text");
    let image = file(&mut workspace, "screen.png", b"first");
    let seen = image.locator.clone();

    let not_an_image = workspace.start_file_discussion(&note.id, None, &REGION, None, "?", None);
    assert!(not_an_image.is_err());
    let outside = FileLocator::ImageRegion {
        x: 9_900,
        y: 0,
        width: 200,
        height: 10,
    };
    assert!(
        workspace
            .start_file_discussion(&image.id, None, &outside, None, "?", None)
            .is_err()
    );
    replace(&mut workspace, dir.path(), &image, b"second version");
    assert!(
        workspace
            .start_file_discussion(&image.id, None, &REGION, Some(&seen), "?", None)
            .is_err()
    );
    let source = DiscussionSource::attachment(&image.id);
    assert!(
        workspace
            .discussions(&source, true, 50, 0)
            .unwrap()
            .discussions
            .is_empty()
    );
}

#[test]
fn deleted_or_unreadable_bytes_keep_the_original_reference_and_the_thread() {
    let (dir, mut workspace) = workspace();
    let damaged = file(&mut workspace, "damaged.png", b"first");
    let purged = file(&mut workspace, "purged.png", b"other");
    let mut started = Vec::new();
    for target in [&damaged, &purged] {
        started.push(
            workspace
                .start_file_discussion(&target.id, None, &REGION, None, "Here", None)
                .unwrap(),
        );
    }
    let stored = dir
        .path()
        .join("workspace.sqlite3.attachments")
        .join(&damaged.locator);
    std::fs::write(stored, b"cut").unwrap();
    workspace.quarantine_attachment(&purged.id).unwrap();
    workspace.purge_attachment(&purged.id).unwrap();

    for discussion in started {
        let after = workspace.discussion(&discussion.id, 50, 0).unwrap();
        assert_eq!(after.discussion.anchor_state, AnchorState::Unavailable);
        let anchor = after.discussion.file.unwrap();
        assert_eq!(anchor.pinned, discussion.file.unwrap().pinned);
        assert!(!anchor.reviewed_available);
        assert_eq!(after.entries[0].body, "Here");
        workspace
            .reply_to_discussion(&discussion.id, None, "Still tracked", None)
            .unwrap();
        workspace
            .set_discussion_resolved(&discussion.id, true)
            .unwrap();
        workspace
            .set_discussion_resolved(&discussion.id, false)
            .unwrap();
    }
}

#[test]
fn a_replayed_file_comment_is_saved_once() {
    let (_dir, mut workspace) = workspace();
    let image = file(&mut workspace, "screen.png", b"first");
    let request = WriteRequest::StartFileDiscussion {
        attachment_id: image.id.clone(),
        revision_id: None,
        locator: REGION,
        expected_locator: None,
        body: "Once".into(),
        agent: None,
    };

    let first = workspace.write(Some("r1"), request.clone()).unwrap();
    let again = workspace.write(Some("r1"), request).unwrap();

    let (WriteResult::Discussion(first), WriteResult::Discussion(again)) = (first, again) else {
        unreachable!("a file comment returns its discussion");
    };
    assert_eq!(first.id, again.id);
}

fn pdf_place(page: u32) -> FileLocator {
    FileLocator::PdfRegion {
        page,
        x: 1000,
        y: 2000,
        width: 500,
        height: 250,
        excerpt: "Retry automatically after three failures.".into(),
    }
}

fn html_place() -> FileLocator {
    FileLocator::HtmlPassage {
        page: "index.html".into(),
        selector: "main > p:nth-of-type(2)".into(),
        quote: "Retry automatically".into(),
        heading: "Delivery".into(),
        excerpt: "Retry automatically after three failures.".into(),
        steps: Vec::new(),
    }
}

#[test]
fn a_pdf_and_an_html_location_keep_their_context_when_the_file_changes() {
    let (dir, mut workspace) = workspace();
    let pdf = file(&mut workspace, "plan.pdf", b"%PDF-1.7 first");
    let report = file(&mut workspace, "report.html", b"<p>Retry automatically</p>");
    for (target, place) in [(&pdf, pdf_place(3)), (&report, html_place())] {
        let started = workspace
            .start_file_discussion(&target.id, None, &place, None, "Why?", None)
            .unwrap();
        assert_eq!(
            started.anchor_state,
            AnchorState::Attached { occurrence: 0 }
        );

        replace(&mut workspace, dir.path(), target, b"a different version");

        let after = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
        assert_eq!(after.anchor_state, AnchorState::Changed);
        let anchor = after.file.unwrap();
        assert_eq!(anchor.pinned.locator, place);
        assert_eq!(anchor.original.locator, place);
    }
}

#[test]
fn an_html_location_keeps_the_steps_that_lead_to_it() {
    let (_dir, mut workspace) = workspace();
    let report = file(&mut workspace, "report.html", b"<p>Retry automatically</p>");
    let step = HtmlStep {
        selector: "body > button:nth-of-type(3)".into(),
        value: None,
        checked: None,
    };
    let mut place = html_place();
    let FileLocator::HtmlPassage { steps, .. } = &mut place else {
        unreachable!()
    };
    *steps = vec![step.clone()];
    let started = workspace
        .start_file_discussion(&report.id, None, &place, None, "Why?", None)
        .unwrap();
    let after = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    assert_eq!(after.file.unwrap().pinned.locator, place);

    // Without steps the place is written as it was before steps existed.
    let plain = serde_json::to_value(html_place()).unwrap();
    assert!(plain.get("steps").is_none());
    assert_eq!(
        serde_json::from_value::<FileLocator>(plain).unwrap(),
        html_place()
    );

    let FileLocator::HtmlPassage { steps, .. } = &mut place else {
        unreachable!()
    };
    *steps = vec![step; 31];
    assert!(
        workspace
            .start_file_discussion(&report.id, None, &place, None, "Why?", None)
            .is_err()
    );
}

#[test]
fn a_pdf_or_html_location_is_refused_when_it_cannot_name_a_place() {
    let (_dir, mut workspace) = workspace();
    let pdf = file(&mut workspace, "plan.pdf", b"%PDF-1.7");
    let report = file(&mut workspace, "report.html", b"<p>Hi</p>");
    let mut long = html_place();
    if let FileLocator::HtmlPassage { quote, .. } = &mut long {
        *quote = "x".repeat(2001);
    }
    let empty = FileLocator::HtmlPassage {
        page: "index.html".into(),
        selector: String::new(),
        quote: "Hi".into(),
        heading: String::new(),
        excerpt: String::new(),
        steps: Vec::new(),
    };
    for (target, place) in [
        (&pdf, pdf_place(0)),
        (&report, pdf_place(1)),
        (&pdf, html_place()),
        (&report, long),
        (&report, empty),
    ] {
        assert!(
            workspace
                .start_file_discussion(&target.id, None, &place, None, "?", None)
                .is_err(),
            "{place:?}"
        );
    }
}

#[test]
fn a_ticket_from_a_file_comment_leads_back_to_the_file_even_after_it_is_deleted() {
    let (_dir, mut workspace) = workspace();
    let file = file(&mut workspace, "screen.png", b"first");
    let started = workspace
        .start_file_discussion(&file.id, None, &REGION, None, "Too small", None)
        .unwrap();
    let ticket = workspace
        .create_ticket_from_discussion(
            "action-1",
            &started.id,
            &OutcomeTicket {
                title: "Enlarge the button".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let origin = |workspace: &Workspace| {
        workspace
            .ticket_discussion_origins(&ticket.reference)
            .unwrap()
            .remove(0)
    };

    let shown = origin(&workspace);
    assert_eq!(shown.source_title, "screen.png");
    assert_eq!(
        shown.discussion.source,
        DiscussionSource::attachment(&file.id)
    );
    assert_eq!(shown.discussion.file.unwrap().pinned.locator, REGION);

    workspace.quarantine_attachment(&file.id).unwrap();
    workspace.purge_attachment(&file.id).unwrap();
    let shown = origin(&workspace);
    assert_eq!(shown.source_title, "screen.png");
    assert_eq!(shown.discussion.anchor_state, AnchorState::Unavailable);
}
