#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Tickets created from a discussion's conclusion, linked in both directions.

use ticketd_core::{
    AnchorState, DiscussionOutcomeKind, DiscussionSource, DocumentPatch, NewSelection,
    OutcomeTicket, Workspace, WriteRequest, WriteResult,
};

struct Thread {
    dir: tempfile::TempDir,
    workspace: Workspace,
    document: String,
    discussion: String,
}

fn thread() -> Thread {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let document = workspace
        .create_document(
            Some("Payments"),
            "Charges retry automatically after a failure.",
        )
        .unwrap();
    let discussion = workspace
        .start_discussion(
            &DiscussionSource::document(&document.id),
            Some(&NewSelection {
                quote: "retry automatically".into(),
                prefix: "Charges ".into(),
                suffix: " after".into(),
            }),
            "What if the payment succeeded?",
            None,
        )
        .unwrap();
    Thread {
        dir,
        workspace,
        document: document.id,
        discussion: discussion.id,
    }
}

fn outcome(title: &str) -> OutcomeTicket {
    OutcomeTicket {
        title: title.into(),
        body: "Check the charge before retrying.".into(),
        ..Default::default()
    }
}

#[test]
fn a_ticket_is_saved_with_its_contents_and_linked_in_both_directions() {
    let mut t = thread();

    let ticket = t
        .workspace
        .create_ticket_from_discussion("action-1", &t.discussion, &outcome("Guard retries"))
        .unwrap();

    let saved = t.workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(saved.title, "Guard retries");
    assert_eq!(saved.body, "Check the charge before retrying.");

    // From the discussion to the ticket.
    let linked = t
        .workspace
        .discussion(&t.discussion, 50, 0)
        .unwrap()
        .discussion
        .outcomes;
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].id, "action-1");
    assert_eq!(linked[0].kind, DiscussionOutcomeKind::Ticket);
    let target = linked[0].target.as_ref().unwrap();
    assert_eq!(target.reference, ticket.reference);
    assert_eq!(target.title, "Guard retries");
    assert!(!target.trashed);

    // From the ticket back to the discussion and its quote.
    let origins = t
        .workspace
        .ticket_discussion_origins(&ticket.reference)
        .unwrap();
    assert_eq!(origins.len(), 1);
    assert_eq!(
        origins[0].outcome.quote.as_deref(),
        Some("retry automatically")
    );
    assert_eq!(origins[0].discussion.id, t.discussion);
    assert_eq!(origins[0].discussion.source.id, t.document);
    assert_eq!(origins[0].source_title, "Payments");
    assert_eq!(
        origins[0].discussion.first_entry.as_ref().unwrap().body,
        "What if the payment succeeded?"
    );
}

#[test]
fn repeating_an_action_returns_the_first_ticket_and_creates_no_other() {
    let mut t = thread();
    let request = WriteRequest::CreateTicketFromDiscussion {
        action_id: "action-1".into(),
        discussion_id: t.discussion.clone(),
        ticket: outcome("Guard retries"),
    };
    let first = t
        .workspace
        .write(Some("action-1"), request.clone())
        .unwrap();
    assert_eq!(t.workspace.write(Some("action-1"), request).unwrap(), first);
    let WriteResult::Ticket(first) = first else {
        panic!("expected a ticket");
    };

    // The link is its own receipt, so the action stays done without the request record.
    let again = t
        .workspace
        .create_ticket_from_discussion("action-1", &t.discussion, &outcome("Another title"))
        .unwrap();
    assert_eq!(again.id, first.id);
    assert_eq!(t.workspace.list_tickets().unwrap().len(), 1);
    let found = t.workspace.discussion_outcome("action-1").unwrap().unwrap();
    assert_eq!(found.target_id, first.id);
    assert!(
        t.workspace
            .discussion_outcome("action-2")
            .unwrap()
            .is_none()
    );

    // The same action cannot mean a different discussion.
    let other = t
        .workspace
        .start_discussion(
            &DiscussionSource::document(&t.document),
            None,
            "Other",
            None,
        )
        .unwrap();
    let error = t
        .workspace
        .create_ticket_from_discussion("action-1", &other.id, &outcome("Guard retries"))
        .unwrap_err();
    assert_eq!(error.diagnostic_name(), "request_conflict");
}

#[test]
fn a_refused_outcome_saves_neither_ticket_nor_link() {
    let mut t = thread();
    let blank =
        t.workspace
            .create_ticket_from_discussion("action-1", &t.discussion, &outcome("  "));
    assert!(blank.is_err());
    let missing = t.workspace.create_ticket_from_discussion(
        "action-2",
        &t.discussion,
        &OutcomeTicket {
            project_id: Some("no-such-project".into()),
            ..outcome("Guard retries")
        },
    );
    assert!(missing.is_err());
    t.workspace.set_document_trashed(&t.document, true).unwrap();
    let trashed =
        t.workspace
            .create_ticket_from_discussion("action-3", &t.discussion, &outcome("Guard"));
    assert_eq!(trashed.unwrap_err().diagnostic_name(), "document_trashed");

    assert!(t.workspace.list_tickets().unwrap().is_empty());
    for action in ["action-1", "action-2", "action-3"] {
        assert!(t.workspace.discussion_outcome(action).unwrap().is_none());
    }
}

#[test]
fn the_link_survives_a_passage_edit_restart_trash_export_and_backup() {
    let mut t = thread();
    let ticket = t
        .workspace
        .create_ticket_from_discussion("action-1", &t.discussion, &outcome("Guard retries"))
        .unwrap();
    t.workspace
        .change_document(
            &t.document,
            DocumentPatch {
                body: Some("Charges are reviewed by hand.".into()),
                ..Default::default()
            },
        )
        .unwrap();
    t.workspace
        .set_trashed(&ticket.reference, true, None)
        .unwrap();
    let path = t.dir.path().join("workspace.sqlite3");
    drop(t.workspace);
    let mut workspace = Workspace::open(path).unwrap();

    let origins = workspace
        .ticket_discussion_origins(&ticket.reference)
        .unwrap();
    assert_eq!(origins[0].discussion.anchor_state, AnchorState::Missing);
    assert_eq!(
        origins[0].outcome.quote.as_deref(),
        Some("retry automatically")
    );
    assert!(origins[0].outcome.target.as_ref().unwrap().trashed);

    let export = workspace.export().unwrap();
    assert_eq!(export["discussion_outcomes"][0]["id"], "action-1");
    let backup = t.dir.path().join("backup.ticketd-backup");
    workspace.backup(&backup).unwrap();
    let restored_path = t.dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(restored_path).unwrap();
    assert!(restored.discussion_outcome("action-1").unwrap().is_some());
}
