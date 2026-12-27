#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions on a Ticket, on a passage of its description and on one of its updates.

use ticketd_core::{AnchorState, DiscussionSource, NewSelection, TicketPatch, Workspace};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

fn select(quote: &str) -> NewSelection {
    NewSelection {
        quote: quote.into(),
        ..Default::default()
    }
}

fn ticket(workspace: &mut Workspace, body: &str) -> ticketd_core::Ticket {
    let ticket = workspace.create_ticket("Payments").unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some(body.into()),
                ..Default::default()
            },
        )
        .unwrap()
}

#[test]
fn a_passage_of_a_description_is_followed_and_keeps_its_words_when_the_source_changes() {
    let (_dir, mut workspace) = workspace();
    let ticket = ticket(&mut workspace, "Charges are **retried** automatically.");
    let source = DiscussionSource::ticket(&ticket.id);

    let started = workspace
        .start_discussion(
            &source,
            Some(&select("retried automatically")),
            "Why?",
            None,
        )
        .unwrap();
    assert_eq!(started.source, source);
    assert_eq!(
        started.anchor_state,
        AnchorState::Attached { occurrence: 0 }
    );

    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some("Charges are retried by hand.".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let after = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    assert_eq!(after.anchor_state, AnchorState::Missing);
    assert_eq!(
        after.anchor.unwrap().original_quote,
        "retried automatically"
    );
}

#[test]
fn a_comment_on_an_update_keeps_what_the_update_said() {
    let (_dir, mut workspace) = workspace();
    let ticket = ticket(&mut workspace, "Body");
    let update = workspace
        .add_activity(&ticket.reference, "Shipped the **retry** queue.", None)
        .unwrap();
    let source = DiscussionSource::ticket_update(&ticket.id, &update.id);

    let started = workspace
        .start_discussion(&source, None, "Which queue?", None)
        .unwrap();
    assert_eq!(
        started.anchor.as_ref().unwrap().quote,
        "Shipped the retry queue."
    );
    assert_eq!(
        started.anchor_state,
        AnchorState::Attached { occurrence: 0 }
    );

    workspace
        .edit_activity(
            &ticket.reference,
            &update.id,
            ticketd_core::ActivityPatch {
                brief: Some("Reverted the queue.".into()),
                editing_agent: None,
            },
        )
        .unwrap();
    let edited = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    assert_eq!(edited.anchor_state, AnchorState::Missing);

    workspace
        .delete_activity(&ticket.reference, &update.id)
        .unwrap();
    // The thread stays with its Ticket, keeps the words and can still be settled.
    let page = workspace
        .discussions(&DiscussionSource::ticket(&ticket.id), false, 50, 0)
        .unwrap();
    assert_eq!(page.discussions.len(), 1);
    assert_eq!(page.discussions[0].source, source);
    assert_eq!(page.discussions[0].anchor_state, AnchorState::Missing);
    assert_eq!(
        page.discussions[0].anchor.as_ref().unwrap().original_quote,
        "Shipped the retry queue."
    );
    workspace
        .reply_to_discussion(&started.id, None, "Gone now", None)
        .unwrap();
    workspace
        .set_discussion_resolved(&started.id, true)
        .unwrap();
    // It can't be moved onto words that are not the update's.
    assert_eq!(
        workspace
            .relocate_discussion(&started.id, None)
            .unwrap_err()
            .diagnostic_name(),
        "activity_not_found"
    );
}

#[test]
fn a_ticket_lists_its_own_threads_and_those_on_its_updates_and_no_other() {
    let (_dir, mut workspace) = workspace();
    let first = ticket(&mut workspace, "Body");
    let other = ticket(&mut workspace, "Body");
    let update = workspace
        .add_activity(&first.reference, "Done", None)
        .unwrap();
    let on_update = DiscussionSource::ticket_update(&first.id, &update.id);
    workspace
        .start_discussion(&DiscussionSource::ticket(&first.id), None, "A", None)
        .unwrap();
    workspace
        .start_discussion(&on_update, None, "B", None)
        .unwrap();
    workspace
        .start_discussion(&DiscussionSource::ticket(&other.id), None, "C", None)
        .unwrap();

    let bodies = |source: &DiscussionSource| {
        workspace
            .discussions(source, false, 50, 0)
            .unwrap()
            .discussions
            .into_iter()
            .map(|d| d.first_entry.unwrap().body)
            .collect::<Vec<_>>()
    };
    assert_eq!(bodies(&DiscussionSource::ticket(&first.id)), ["A", "B"]);
    assert_eq!(bodies(&on_update), ["B"]);
    // An update belongs to one Ticket.
    assert!(
        workspace
            .start_discussion(
                &DiscussionSource::ticket_update(&other.id, &update.id),
                None,
                "Wrong Ticket",
                None
            )
            .is_err()
    );
}

#[test]
fn commenting_changes_nothing_the_tracker_or_an_agent_could_pick_up() {
    let (_dir, mut workspace) = workspace();
    let ticket = ticket(&mut workspace, "Body");
    workspace
        .add_activity(&ticket.reference, "Authored", None)
        .unwrap();
    let before = workspace.show_ticket(&ticket.reference).unwrap();
    let history = workspace.ticket_history(&ticket.reference).unwrap();

    workspace
        .start_discussion(&DiscussionSource::ticket(&ticket.id), None, "Local", None)
        .unwrap();

    assert_eq!(workspace.show_ticket(&ticket.reference).unwrap(), before);
    assert_eq!(
        workspace.ticket_history(&ticket.reference).unwrap(),
        history
    );
    let export = workspace.export().unwrap();
    assert_eq!(export["activities"].as_array().unwrap().len(), 1);
}

#[test]
fn a_trashed_ticket_keeps_its_threads_read_only() {
    let (_dir, mut workspace) = workspace();
    let ticket = ticket(&mut workspace, "Body");
    let source = DiscussionSource::ticket(&ticket.id);
    let started = workspace
        .start_discussion(&source, None, "Note", None)
        .unwrap();
    workspace
        .set_trashed(&ticket.reference, true, None)
        .unwrap();

    assert_eq!(
        workspace
            .reply_to_discussion(&started.id, None, "No", None)
            .unwrap_err()
            .diagnostic_name(),
        "trashed"
    );
    assert_eq!(
        workspace
            .discussions(&source, false, 50, 0)
            .unwrap()
            .discussions
            .len(),
        1
    );
}
