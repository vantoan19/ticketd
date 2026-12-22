#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions attached to Documents and to passages in them.

use ticketd_core::{
    AnchorState, DiscussionSource, NewSelection, Workspace, WriteRequest, WriteResult,
};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn a_comment_on_a_document_is_read_back_from_its_source_without_creating_a_chat() {
    let (dir, mut workspace) = workspace();
    let document = workspace
        .create_document(Some("Spec"), "Payments retry automatically.")
        .unwrap();
    let source = DiscussionSource::document(&document.id);

    let discussion = workspace
        .start_discussion(&source, None, "Is this safe?", None)
        .unwrap();

    let page = workspace.discussions(&source, false, 50, 0).unwrap();
    assert_eq!(page.discussions.len(), 1);
    assert_eq!(page.discussions[0].id, discussion.id);
    assert_eq!(page.discussions[0].anchor_state, AnchorState::Whole);
    let thread = workspace.discussion(&discussion.id, 50, 0).unwrap();
    assert_eq!(thread.entries.len(), 1);
    assert_eq!(thread.entries[0].body, "Is this safe?");
    let chats: i64 = rusqlite::Connection::open(dir.path().join("workspace.sqlite3"))
        .unwrap()
        .query_row("SELECT count(*) FROM chats", [], |row| row.get(0))
        .unwrap();
    assert_eq!(chats, 0);
}

fn select(quote: &str, prefix: &str, suffix: &str) -> NewSelection {
    NewSelection {
        quote: quote.into(),
        prefix: prefix.into(),
        suffix: suffix.into(),
    }
}

const SPEC: &str = "# Payments\n\nA failed charge is **retried** automatically after one hour.\n\nRefunds are manual.";

fn state_after(body: &str) -> (AnchorState, String) {
    let (_dir, mut workspace) = workspace();
    let document = workspace.create_document(None, SPEC).unwrap();
    let source = DiscussionSource::document(&document.id);
    let started = workspace
        .start_discussion(
            &source,
            Some(&select(
                "retried automatically",
                "A failed charge is ",
                " after one hour.",
            )),
            "When would this double charge?",
            None,
        )
        .unwrap();
    assert_eq!(
        started.anchor_state,
        AnchorState::Attached { occurrence: 0 }
    );
    workspace
        .change_document(
            &document.id,
            ticketd_core::DocumentPatch {
                body: Some(body.into()),
                ..Default::default()
            },
        )
        .unwrap();
    let after = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    (after.anchor_state, after.anchor.unwrap().quote)
}

#[test]
fn a_passage_is_followed_only_when_the_match_is_confident() {
    let attached = |occurrence| AnchorState::Attached { occurrence };
    for (body, expected) in [
        // Text added elsewhere; the formatting around the words changed.
        (
            "# Payments\n\nIntro.\n\nA failed charge is retried *automatically* after one hour.",
            attached(0),
        ),
        // A second copy of the words: the one with the old surroundings wins.
        (
            "We never say retried automatically here.\n\nA failed charge is retried automatically after one hour.",
            attached(1),
        ),
        // Reworded passage.
        (
            "# Payments\n\nA failed charge is retried by hand after one hour.",
            AnchorState::Missing,
        ),
        // Deleted passage.
        ("Refunds are manual.", AnchorState::Missing),
        // The words survive only somewhere unrelated.
        (
            "Emails are retried automatically by the queue worker.",
            AnchorState::Ambiguous,
        ),
        // Short words in several unrelated places.
        (
            "Emails: retried automatically. Exports: retried automatically.",
            AnchorState::Ambiguous,
        ),
    ] {
        let (state, quote) = state_after(body);
        assert_eq!(state, expected, "{body}");
        assert_eq!(quote, "retried automatically");
    }
}

#[test]
fn a_changed_passage_can_be_moved_by_hand_and_keeps_the_first_words() {
    let (_dir, mut workspace) = workspace();
    let document = workspace
        .create_document(None, "Retry automatically.")
        .unwrap();
    let source = DiscussionSource::document(&document.id);
    let started = workspace
        .start_discussion(
            &source,
            Some(&select("Retry automatically", "", ".")),
            "Why?",
            None,
        )
        .unwrap();
    workspace
        .change_document(
            &document.id,
            ticketd_core::DocumentPatch {
                body: Some("Retry by hand.".into()),
                ..Default::default()
            },
        )
        .unwrap();

    let moved = workspace
        .relocate_discussion(&started.id, Some(&select("by hand", "", "")))
        .unwrap();

    assert_eq!(moved.anchor_state, AnchorState::Attached { occurrence: 0 });
    let anchor = moved.anchor.unwrap();
    assert_eq!(anchor.quote, "by hand");
    assert_eq!(anchor.original_quote, "Retry automatically");
    let whole = workspace.relocate_discussion(&started.id, None).unwrap();
    assert_eq!(whole.anchor_state, AnchorState::Whole);
}

#[test]
fn a_selection_must_name_one_place_in_the_saved_text() {
    let (_dir, mut workspace) = workspace();
    let document = workspace
        .create_document(None, "Retry once. Retry once.")
        .unwrap();
    let source = DiscussionSource::document(&document.id);
    let mut start = |selection: NewSelection| {
        workspace
            .start_discussion(&source, Some(&selection), "Which?", None)
            .map(|d| d.anchor_state)
    };
    assert_eq!(
        start(select("Retry once", "", ""))
            .unwrap_err()
            .diagnostic_name(),
        "selection_ambiguous"
    );
    assert_eq!(
        start(select("Retry twice", "", ""))
            .unwrap_err()
            .diagnostic_name(),
        "selection_not_found"
    );
    assert_eq!(
        start(select("Retry once", "Retry once. ", ".")).unwrap(),
        AnchorState::Attached { occurrence: 1 }
    );
}

#[test]
fn a_thread_keeps_replies_resolves_reopens_and_pages() {
    let (_dir, mut workspace) = workspace();
    let document = workspace.create_document(None, "Body").unwrap();
    let source = DiscussionSource::document(&document.id);
    let discussion = workspace
        .start_discussion(&source, None, "First", None)
        .unwrap();
    let root = workspace.discussion(&discussion.id, 50, 0).unwrap().entries[0].clone();
    let reply = workspace
        .reply_to_discussion(&discussion.id, Some(&root.id), "Second", Some("claude"))
        .unwrap();
    assert_eq!(reply.parent_id.as_deref(), Some(root.id.as_str()));
    assert_eq!(reply.editing_agent.as_deref(), Some("claude"));
    let other = workspace
        .start_discussion(&source, None, "Other", None)
        .unwrap();
    assert!(
        workspace
            .reply_to_discussion(&other.id, Some(&root.id), "Wrong thread", None)
            .is_err()
    );

    let first = workspace.discussion(&discussion.id, 1, 0).unwrap();
    assert_eq!((first.entries.len(), first.next_offset), (1, Some(1)));
    let rest = workspace.discussion(&discussion.id, 1, 1).unwrap();
    assert_eq!(rest.entries[0].id, reply.id);
    assert_eq!(rest.next_offset, None);

    let resolved = workspace
        .set_discussion_resolved(&discussion.id, true)
        .unwrap();
    assert!(resolved.resolved_at.is_some());
    let open = workspace.discussions(&source, false, 50, 0).unwrap();
    assert_eq!(open.discussions.len(), 1);
    assert_eq!(
        workspace
            .discussions(&source, true, 50, 0)
            .unwrap()
            .discussions
            .len(),
        2
    );
    let reopened = workspace
        .set_discussion_resolved(&discussion.id, false)
        .unwrap();
    assert!(reopened.resolved_at.is_none());
}

#[test]
fn discussions_follow_their_document_through_trash_export_backup_and_linked_tickets() {
    let (dir, mut workspace) = workspace();
    let document = workspace
        .create_document(Some("Spec"), "Body text")
        .unwrap();
    let source = DiscussionSource::document(&document.id);
    for title in ["First", "Second"] {
        let ticket = workspace.create_ticket(title).unwrap();
        workspace
            .write(
                None,
                WriteRequest::SetTicketDocument {
                    reference: ticket.reference,
                    document_id: document.id.clone(),
                    present: true,
                },
            )
            .unwrap();
    }
    let discussion = workspace
        .start_discussion(&source, Some(&select("Body", "", " text")), "Note", None)
        .unwrap();

    workspace.set_document_trashed(&document.id, true).unwrap();
    assert!(
        workspace
            .reply_to_discussion(&discussion.id, None, "No", None)
            .is_err()
    );
    assert_eq!(
        workspace
            .discussions(&source, false, 50, 0)
            .unwrap()
            .discussions
            .len(),
        1
    );
    workspace.set_document_trashed(&document.id, false).unwrap();
    workspace
        .reply_to_discussion(&discussion.id, None, "Yes", None)
        .unwrap();

    let export = workspace.export().unwrap();
    assert_eq!(export["discussions"][0]["quote"], "Body");
    assert_eq!(export["discussion_entries"].as_array().unwrap().len(), 2);

    let backup = dir.path().join("backup.ticketd-backup");
    workspace.backup(&backup).unwrap();
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(restored_path).unwrap();
    assert_eq!(
        restored
            .discussion(&discussion.id, 50, 0)
            .unwrap()
            .entries
            .len(),
        2
    );
}

#[test]
fn a_retried_comment_is_saved_once() {
    let (_dir, mut workspace) = workspace();
    let document = workspace.create_document(None, "Body").unwrap();
    let request = WriteRequest::StartDiscussion {
        source: DiscussionSource::document(&document.id),
        selection: None,
        body: "Once".into(),
        agent: None,
    };
    let first = workspace.write(Some("comment-1"), request.clone()).unwrap();
    assert_eq!(workspace.write(Some("comment-1"), request).unwrap(), first);
    let WriteResult::Discussion(discussion) = first else {
        panic!("expected a discussion");
    };
    let page = workspace
        .discussions(&DiscussionSource::document(&document.id), true, 50, 0)
        .unwrap();
    assert_eq!(page.discussions.len(), 1);
    let reply = WriteRequest::ReplyToDiscussion {
        id: discussion.id.clone(),
        parent_id: None,
        body: "Again".into(),
        agent: None,
    };
    workspace.write(Some("reply-1"), reply.clone()).unwrap();
    workspace.write(Some("reply-1"), reply).unwrap();
    assert_eq!(
        workspace
            .discussion(&discussion.id, 50, 0)
            .unwrap()
            .entries
            .len(),
        2
    );
}
