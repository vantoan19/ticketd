//! The read models answer what the full reads they replace answered, on one seeded
//! Workspace that has every relationship a list row shows.
use ticketd_core::{
    BatchOperation, Chat, ChatLink, ChatLinkKind, ChatListFilter, ChatSuggestion, ChatSummary,
    FolderChat, InboxAttention, InboxEntry, NewChat, PrerequisiteCounts, ReminderState,
    ReviewState, Status, Ticket, TicketFilter, TicketOrder, TicketPatch, TicketRow,
    TicketWithUpdate, Workspace, WorkspaceGuard, WorkspaceSession, WriteRequest, WriteResult,
};

/// Ticket `n` of the seeded Workspace, as listed.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn numbered(tickets: &[Ticket], n: usize) -> Ticket {
    tickets
        .iter()
        .find(|ticket| ticket.title.starts_with(&format!("Ticket {n} ")))
        .unwrap()
        .clone()
}

#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn agent_status(workspace: &mut Workspace, reference: &str, status: Status, agent: Option<&str>) {
    workspace
        .change_ticket(
            reference,
            TicketPatch {
                status: Some(status),
                editing_agent: agent.map(str::to_owned),
                ..Default::default()
            },
        )
        .unwrap();
}

/// What the desktop's Inbox worked out with a read per entry: every page of entries, each
/// reviewed ticket shown and its history read, and each reminder read.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn attention_the_old_way(workspace: &Workspace) -> InboxAttention {
    let mut entries = Vec::new();
    for offset in (0..).step_by(100) {
        let page = workspace.inbox_page(100, offset, false).unwrap();
        let done = page.len() < 100;
        entries.extend(page);
        if done {
            break;
        }
    }
    let is_review = |entry: &InboxEntry| entry.kind == "status" && entry.to_value == "In review";
    let mut reviewed: Vec<String> = entries
        .iter()
        .filter(|entry| is_review(entry))
        .map(|entry| entry.reference.clone())
        .collect();
    reviewed.sort();
    reviewed.dedup();
    let reviews: Vec<ReviewState> = reviewed
        .into_iter()
        .map(|reference| ReviewState {
            project_status: None,
            status: workspace.show_ticket(&reference).unwrap().status,
            status_history_number: None,
            current_review_entry_id: None,
            current_review_transition: None,
            latest_status_change: workspace
                .ticket_history(&reference)
                .unwrap()
                .into_iter()
                .rfind(|entry| entry.kind == "status"),
            reference,
        })
        .collect();
    let mut reminded: Vec<String> = entries
        .iter()
        .filter(|entry| entry.kind == "reminder")
        .map(|entry| entry.reference.clone())
        .collect();
    reminded.sort();
    reminded.dedup();
    let reminders: Vec<ReminderState> = reminded
        .into_iter()
        .filter_map(|reference| {
            workspace
                .reminder(&reference)
                .unwrap()
                .map(|due_at| ReminderState { reference, due_at })
        })
        .collect();
    InboxAttention {
        entries,
        reviews,
        reminders,
        busy_tickets: Vec::new(),
        closed_chat_tickets: Vec::new(),
        closed_today_todos: Vec::new(),
        open_today_ticket_todos: Vec::new(),
        needs_info: Vec::new(),
    }
}

/// Mirrors `needsYou` in the desktop model against raw `InboxAttention` facts at `now`.
fn urgent_entries<'a>(attention: &'a InboxAttention, now: &str) -> Vec<&'a InboxEntry> {
    attention
        .entries
        .iter()
        .filter(|entry| {
            if entry.kind == "status" {
                entry.to_value == "In review"
                    && entry
                        .editing_agent
                        .as_deref()
                        .is_some_and(|agent| agent != "local-person")
                    && attention.reviews.iter().any(|review| {
                        review.reference == entry.reference
                            && review.status == Status::InReview
                            && review.latest_status_change.as_ref().is_some_and(|latest| {
                                latest.to_value == "In review"
                                    && latest.editing_agent == entry.editing_agent
                                    && entry.timestamp >= latest.timestamp
                            })
                    })
            } else if entry.kind == "reminder" {
                attention.reminders.iter().any(|reminder| {
                    reminder.reference == entry.reference
                        && reminder.due_at == entry.to_value
                        && reminder.due_at.as_str() <= now
                })
            } else {
                false
            }
        })
        .collect()
}

fn sorted_attention(mut attention: InboxAttention) -> InboxAttention {
    for entry in &mut attention.entries {
        entry.review_cycle = None;
    }
    // The former reads could not bind the visible transition to its write guard.
    for review in &mut attention.reviews {
        review.status_history_number = None;
        review.current_review_entry_id = None;
        review.current_review_transition = None;
    }
    attention
        .reviews
        .sort_by(|a, b| a.reference.cmp(&b.reference));
    attention
        .reminders
        .sort_by(|a, b| a.reference.cmp(&b.reference));
    attention
}

fn expected_reminder_due(index: usize, total_reminders: usize) -> Option<&'static str> {
    if total_reminders == 2 {
        (index == 1).then_some("2020-01-01T00:00:00Z")
    } else if index.is_multiple_of(3) {
        None
    } else if index % 3 == 1 {
        Some("2099-12-30T00:00:00Z")
    } else {
        Some("2020-01-01T00:00:00Z")
    }
}

#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn seed_inbox_fixture(
    total: usize,
    reviews: usize,
    reminders: usize,
    updates: usize,
    rich_reviews: bool,
) -> (Seeded<WorkspaceGuard>, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.sqlite3");
    drop(Workspace::open(&path).unwrap());
    // Use the desktop's WAL session to avoid thousands of rollback journal files on Windows.
    let mut workspace = WorkspaceSession::for_file(&path)
        .unwrap()
        .workspace()
        .unwrap();
    let mut refs = Vec::with_capacity(total);
    for start in (0..total).step_by(100) {
        let batch = (start..(start + 100).min(total))
            .map(|i| BatchOperation::Create {
                name: format!("t{i}"),
                title: format!("Review ticket {i}"),
                project_id: None,
            })
            .collect();
        refs.extend(
            workspace
                .apply_batch_following(batch, true)
                .unwrap()
                .into_iter()
                .map(|ticket| ticket.reference),
        );
    }
    for (i, reference) in refs.iter().enumerate() {
        if i < reviews {
            agent_status(&mut workspace, reference, Status::InReview, Some("fixture"));
            if rich_reviews && i.is_multiple_of(5) {
                agent_status(&mut workspace, reference, Status::Done, None);
            }
            if rich_reviews && i % 5 == 1 {
                agent_status(
                    &mut workspace,
                    reference,
                    Status::InProgress,
                    Some("previous"),
                );
                agent_status(&mut workspace, reference, Status::InReview, Some("next"));
            }
        }
        if i < reminders {
            workspace
                .set_reminder(reference, Some("2020-01-01T00:00:00Z"))
                .unwrap();
        }
        if i < updates {
            workspace
                .add_activity(reference, "A progress update.", Some("fixture"))
                .unwrap();
        }
    }
    workspace.deliver_due_reminders().unwrap();
    for (i, reference) in refs.iter().take(reminders).enumerate() {
        let target = expected_reminder_due(i, reminders);
        if target != Some("2020-01-01T00:00:00Z") {
            workspace.set_reminder(reference, target).unwrap();
        }
    }
    let entry_ids: Vec<i64> = workspace
        .inbox_attention()
        .unwrap()
        .entries
        .iter()
        .step_by(2)
        .map(|entry| entry.id)
        .collect();
    for chunk in entry_ids.chunks(50) {
        workspace.set_inbox_read(chunk, true).unwrap();
    }
    (
        Seeded {
            workspace,
            _dir: dir,
        },
        refs,
    )
}

#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn assert_inbox_attention_parity(
    workspace: &Workspace,
    refs: &[String],
    reminders: usize,
    expected_entries: usize,
    expected_urgent: usize,
) {
    let attention = workspace.inbox_attention().unwrap();
    let baseline = attention_the_old_way(workspace);
    assert_eq!(attention.entries.len(), expected_entries);
    let entries_without_cycles: Vec<_> = attention
        .entries
        .clone()
        .into_iter()
        .map(|mut entry| {
            entry.review_cycle = None;
            entry
        })
        .collect();
    assert_eq!(entries_without_cycles, baseline.entries);
    assert_eq!(
        sorted_attention(attention.clone()),
        sorted_attention(baseline.clone())
    );

    const CHECK_NOW: &str = "2026-01-01T00:00:00Z";
    let actual_urgent: Vec<i64> = urgent_entries(&attention, CHECK_NOW)
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    let baseline_urgent: Vec<i64> = urgent_entries(&baseline, CHECK_NOW)
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(actual_urgent, baseline_urgent);
    assert_eq!(actual_urgent.len(), expected_urgent);

    for (i, reference) in refs.iter().take(reminders).enumerate() {
        let recorded = attention
            .reminders
            .iter()
            .find(|state| state.reference == *reference)
            .map(|state| state.due_at.as_str());
        assert_eq!(
            recorded,
            expected_reminder_due(i, reminders),
            "reminder state mismatch for {reference}"
        );
    }
}

#[test]
fn inbox_attention_decides_what_needs_the_person_as_the_inbox_did() {
    let Seeded {
        mut workspace,
        _dir,
    } = seeded();
    let listed = workspace.list_tickets().unwrap();
    let reference = |n| numbered(&listed, n).reference;
    for n in [1, 3, 5, 6, 7] {
        workspace.set_following(&reference(n), true).unwrap();
    }
    // Still in review from the agent: needs the person.
    agent_status(
        &mut workspace,
        &reference(1),
        Status::InReview,
        Some("agent"),
    );
    // Moved on by the person since: no longer.
    agent_status(
        &mut workspace,
        &reference(3),
        Status::InReview,
        Some("agent"),
    );
    agent_status(&mut workspace, &reference(3), Status::Done, None);
    // Reviewed twice: only the latest review needs the person.
    agent_status(
        &mut workspace,
        &reference(5),
        Status::InReview,
        Some("agent"),
    );
    let first_review_number = workspace
        .show_ticket(&reference(5))
        .unwrap()
        .status_history_number;
    agent_status(
        &mut workspace,
        &reference(5),
        Status::InProgress,
        Some("agent"),
    );
    agent_status(
        &mut workspace,
        &reference(5),
        Status::InReview,
        Some("agent"),
    );
    workspace
        .add_activity(&reference(1), "Agent note", Some("agent"))
        .unwrap();
    // A due reminder needs the person; one set again after it came due does not.
    for n in [6, 7] {
        workspace
            .set_reminder(&reference(n), Some("2020-01-01T00:00:00Z"))
            .unwrap();
    }
    workspace.deliver_due_reminders().unwrap();
    workspace
        .set_reminder(&reference(7), Some("2099-01-01T00:00:00Z"))
        .unwrap();

    let attention = workspace.inbox_attention().unwrap();
    let badges = workspace.inbox_badge_attention().unwrap();
    let mut badge_entries: Vec<_> = badges
        .entries
        .iter()
        .map(|entry| (entry.reference.clone(), entry.kind.as_str()))
        .collect();
    badge_entries.sort();
    assert_eq!(
        badge_entries,
        [
            (reference(1), "status"),
            (reference(5), "status"),
            (reference(6), "reminder"),
        ],
        "only current review cycles and the still-active delivered reminder belong in badges"
    );
    let second_review = attention
        .reviews
        .iter()
        .find(|review| review.reference == reference(5))
        .unwrap();
    let current_ticket = workspace.show_ticket(&reference(5)).unwrap();
    assert!(current_ticket.status_history_number.is_some());
    assert_ne!(second_review.status_history_number, first_review_number);
    assert_eq!(
        second_review.status_history_number,
        current_ticket.status_history_number
    );
    let old = attention_the_old_way(&workspace);
    assert_eq!(
        sorted_attention(attention.clone()),
        sorted_attention(old.clone())
    );
    let needing: Vec<(String, String)> = urgent_entries(&attention, "2026-01-01T00:00:00Z")
        .into_iter()
        .map(|entry| (entry.reference.clone(), entry.kind.clone()))
        .collect();
    assert_eq!(
        needing,
        [
            (reference(6), "reminder".to_owned()),
            (reference(5), "status".to_owned()),
            (reference(1), "status".to_owned()),
        ]
    );
}

#[test]
#[allow(clippy::unwrap_used)] // A broken fixture fails the test.
fn inbox_attention_binds_only_a_proven_current_review_in_history_number_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review-identity.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let reference = workspace.create_ticket("Review twice").unwrap().reference;
    agent_status(&mut workspace, &reference, Status::InProgress, None);
    workspace.set_following(&reference, true).unwrap();
    agent_status(&mut workspace, &reference, Status::InReview, None);
    let current_review = |workspace: &Workspace| {
        let review = workspace
            .inbox_attention()
            .unwrap()
            .reviews
            .into_iter()
            .find(|state| state.reference == reference)
            .unwrap();
        serde_json::to_value(review).unwrap()
    };
    let initial_id = workspace.inbox_attention().unwrap().entries[0].id;
    assert_eq!(
        current_review(&workspace)["current_review_entry_id"],
        serde_json::json!(initial_id)
    );

    workspace.act_as_local_person().unwrap();
    agent_status(&mut workspace, &reference, Status::InProgress, None);
    agent_status(&mut workspace, &reference, Status::InReview, None);
    let db = rusqlite::Connection::open(&path).unwrap();
    let tied = "2020-01-01T09:00:00Z";
    db.execute(
        "UPDATE ticket_history SET timestamp = ?1 WHERE to_value = 'In review'",
        [tied],
    )
    .unwrap();
    db.execute("UPDATE inbox_entries SET timestamp = ?1", [tied])
        .unwrap();
    assert!(current_review(&workspace)["current_review_entry_id"].is_null());
    assert!(
        current_review(&workspace)["current_review_transition"].is_null(),
        "the indistinguishable raw transitions cannot both identify an Undo"
    );

    agent_status(&mut workspace, &reference, Status::InProgress, None);
    agent_status(&mut workspace, &reference, Status::InReview, Some("agent"));
    db.execute(
        "UPDATE ticket_history SET timestamp = '2019-01-01T09:00:00Z'
         WHERE number = (SELECT MAX(number) FROM ticket_history)",
        [],
    )
    .unwrap();
    let active_id = workspace.inbox_attention().unwrap().entries[0].id;
    assert_eq!(
        current_review(&workspace)["current_review_entry_id"],
        serde_json::json!(active_id)
    );
    assert_eq!(
        current_review(&workspace)["status_history_number"],
        serde_json::json!(
            workspace
                .show_ticket(&reference)
                .unwrap()
                .status_history_number
        )
    );
    db.execute(
        "DELETE FROM ticket_history WHERE number = (
            SELECT MIN(number) FROM ticket_history WHERE to_value = 'In review'
         )",
        [],
    )
    .unwrap();
    assert_ne!(
        current_review(&workspace)["current_review_entry_id"],
        serde_json::json!(initial_id)
    );
}

#[test]
#[allow(clippy::unwrap_used)] // A broken fixture fails the test.
fn inbox_attention_can_prove_a_current_review_after_following_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("followed-review.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let reference = workspace.create_ticket("Followed later").unwrap().reference;
    agent_status(
        &mut workspace,
        &reference,
        Status::InProgress,
        Some("agent"),
    );
    agent_status(&mut workspace, &reference, Status::InReview, Some("agent"));
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE ticket_history SET timestamp = '2020-01-01T09:00:00Z'",
        [],
    )
    .unwrap();
    agent_status(
        &mut workspace,
        &reference,
        Status::InProgress,
        Some("agent"),
    );
    workspace.set_following(&reference, true).unwrap();
    agent_status(&mut workspace, &reference, Status::InReview, Some("agent"));
    let attention = workspace.inbox_attention().unwrap();
    assert_eq!(attention.entries.len(), 1);
    let entry = attention.entries[0].id;
    assert_eq!(attention.reviews[0].current_review_entry_id, Some(entry));

    // Both cycles may share a timestamp or the earlier cycle may have a later clock.
    for earlier in ["2020-01-01T09:00:00Z", "2021-01-01T09:00:00Z"] {
        db.execute(
            "UPDATE ticket_history SET timestamp = CASE WHEN number < 3 THEN ?1 ELSE '2020-01-01T09:00:00Z' END",
            [earlier],
        )
        .unwrap();
        db.execute(
            "UPDATE workspace_events SET at = CASE WHEN id < 4 THEN ?1 ELSE '2020-01-01T09:00:00Z' END",
            [earlier],
        )
        .unwrap();
        db.execute(
            "UPDATE inbox_entries SET timestamp = '2020-01-01T09:00:00Z'",
            [],
        )
        .unwrap();
        let attention = workspace.inbox_attention().unwrap();
        assert_eq!(attention.reviews[0].current_review_entry_id, Some(entry));
    }

    let events = workspace.workspace_events_after(0, 20).unwrap();
    assert_eq!(
        events.last().unwrap().current,
        Some(serde_json::json!({"status": "In review"}))
    );
    db.execute("DELETE FROM workspace_events", []).unwrap();
    let attention = workspace.inbox_attention().unwrap();
    let active = attention.reviews[0].current_review_entry_id.unwrap();
    assert_ne!(
        active, entry,
        "the current status origin is no longer bound to a followed notification"
    );
    assert!(
        attention
            .entries
            .iter()
            .any(|entry| entry.id == active && entry.review_cycle.is_some())
    );
}

#[test]
fn inbox_attention_report_survives_undo_send_back() {
    assert_inbox_attention_report_survives_undo(true);
}

#[test]
fn inbox_attention_report_survives_undo_done() {
    assert_inbox_attention_report_survives_undo(false);
}

#[allow(clippy::unwrap_used)] // A broken fixture fails the test.
fn assert_inbox_attention_report_survives_undo(send_back: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("undo-review.sqlite3")).unwrap();
    let reference = workspace
        .create_ticket("Undo a decision")
        .unwrap()
        .reference;
    let review_number = |workspace: &Workspace| {
        workspace
            .inbox_attention()
            .unwrap()
            .reviews
            .into_iter()
            .find(|review| review.reference == reference)
            .unwrap()
            .status_history_number
            .unwrap()
    };
    let complete = |expected_status_history_number| WriteRequest::ChangeTicket {
        reference: reference.clone(),
        patch: TicketPatch {
            status: Some(Status::Done),
            expected_status: Some(Status::InReview),
            expected_status_history_number: Some(expected_status_history_number),
            ..Default::default()
        },
    };
    workspace.set_following(&reference, true).unwrap();
    agent_status(
        &mut workspace,
        &reference,
        Status::InProgress,
        Some("agent"),
    );
    let report = workspace
        .add_activity_with_details(&reference, "Authored report", Some("agent"), None, None)
        .unwrap();
    agent_status(&mut workspace, &reference, Status::InReview, Some("agent"));
    let original = review_number(&workspace);
    let cycle_id = |workspace: &Workspace| {
        workspace
            .inbox_attention()
            .unwrap()
            .entries
            .into_iter()
            .find_map(|entry| entry.review_cycle)
            .unwrap()
            .id
    };
    let original_cycle = cycle_id(&workspace);
    workspace.act_as_local_person().unwrap();
    let decision = if send_back {
        WriteRequest::SendBack {
            reference: reference.clone(),
            brief: "Decision feedback".into(),
            expected_status_history_number: original,
        }
    } else {
        complete(original)
    };
    let outcome = workspace.write(Some("decision"), decision).unwrap();
    workspace
        .add_activity_with_details(&reference, "After the decision", Some("agent"), None, None)
        .unwrap();
    let undo = match outcome {
        WriteResult::SendBack(_) => WriteRequest::UndoSendBack {
            reference: reference.clone(),
            send_request_id: "decision".into(),
        },
        WriteResult::Ticket(done) => WriteRequest::ChangeTicket {
            reference: reference.clone(),
            patch: TicketPatch {
                status: Some(Status::InReview),
                expected_status: Some(Status::Done),
                expected_status_history_number: done.status_history_number,
                ..Default::default()
            },
        },
        other => unreachable!("unexpected decision: {other:?}"),
    };
    workspace.write(Some("undo"), undo).unwrap();
    let restored = review_number(&workspace);
    assert_ne!(restored, original);
    assert_eq!(cycle_id(&workspace), original_cycle);
    assert!(
        workspace
            .inbox_review_report(&reference, original)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        workspace
            .inbox_review_report(&reference, restored)
            .unwrap()
            .map(|update| update.activity_id),
        Some(report.id),
        "send_back = {send_back}"
    );
    assert!(matches!(
        workspace.write(None, complete(original)),
        Err(ticketd_core::Error::TicketChanged(_))
    ));
    assert!(
        matches!(workspace.write(None, complete(restored)), Ok(WriteResult::Ticket(ticket)) if ticket.status == Status::Done)
    );
}

#[test]
#[allow(clippy::unwrap_used)] // A broken fixture fails the test.
fn inbox_attention_report_uses_the_current_cycle_without_changing_the_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review-report.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let reference = workspace
        .create_ticket("Separate review cycles")
        .unwrap()
        .reference;
    agent_status(
        &mut workspace,
        &reference,
        Status::InProgress,
        Some("old-agent"),
    );
    let earlier = workspace
        .add_activity_with_details(&reference, "Earlier review", Some("old-agent"), None, None)
        .unwrap();
    agent_status(
        &mut workspace,
        &reference,
        Status::InReview,
        Some("old-agent"),
    );
    let first = workspace
        .show_ticket(&reference)
        .unwrap()
        .status_history_number
        .unwrap();
    assert_eq!(
        workspace
            .inbox_review_report(&reference, first)
            .unwrap()
            .unwrap()
            .activity_id,
        earlier.id
    );

    agent_status(
        &mut workspace,
        &reference,
        Status::InProgress,
        Some("new-agent"),
    );
    agent_status(
        &mut workspace,
        &reference,
        Status::InReview,
        Some("new-agent"),
    );
    let second = workspace
        .show_ticket(&reference)
        .unwrap()
        .status_history_number
        .unwrap();
    assert!(
        workspace
            .inbox_review_report(&reference, first)
            .unwrap()
            .is_none()
    );
    assert!(
        workspace
            .inbox_review_report(&reference, second)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        workspace
            .latest_review_report(&reference)
            .unwrap()
            .unwrap()
            .activity_id,
        earlier.id
    );

    let current = workspace
        .add_activity_with_details(
            &reference,
            "This review only",
            Some("new-agent"),
            None,
            None,
        )
        .unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute(
        "UPDATE activities SET reported_at = '2019-01-01T00:00:00Z' WHERE id = ?1",
        [&current.id],
    )
    .unwrap();
    assert_eq!(
        workspace
            .inbox_review_report(&reference, second)
            .unwrap()
            .unwrap()
            .activity_id,
        current.id
    );
}

#[test]
fn inbox_attention_matches_multi_read_parity_across_37_260_and_1040_entries() {
    // 37 entries: 5 reviews + 2 reminders (1 missing/dismissed, 1 active) + 30 updates = 6 urgent.
    let (small, small_refs) = seed_inbox_fixture(50, 5, 2, 30, false);
    assert_inbox_attention_parity(&small.workspace, &small_refs, 2, 37, 6);

    // 260 entries: 100 rich reviews (80 urgent) + 20 reminders (6 active, 7 snoozed, 7 missing) + 80 updates = 86 urgent.
    let (medium, medium_refs) = seed_inbox_fixture(200, 100, 20, 80, true);
    assert_inbox_attention_parity(&medium.workspace, &medium_refs, 20, 260, 86);

    // 1,040 entries: 200 reviews + 40 reminders (13 active, 13 snoozed, 14 missing) + 800 updates = 213 urgent.
    let (large, large_refs) = seed_inbox_fixture(1000, 200, 40, 800, false);
    assert_inbox_attention_parity(&large.workspace, &large_refs, 40, 1040, 213);
}

#[test]
fn inbox_attention_matches_visible_history_after_synced_status_change() {
    let set_latest_status_time = |path: std::path::PathBuf, ts: &str| {
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute(
            "UPDATE ticket_history SET timestamp = ?1
              WHERE number = (SELECT MAX(number) FROM ticket_history WHERE kind = 'status')",
            [ts],
        )
        .unwrap();
        db.execute(
            "UPDATE record_origins SET created_at = ?1
              WHERE id = (SELECT origin_id FROM ticket_history WHERE number = (SELECT MAX(number) FROM ticket_history WHERE kind = 'status'))
                AND kind = 'status'",
            [ts],
        )
        .unwrap();
    };

    let mut devices = crate::support::sync_desks::Devices::with_rollback_journal(&[
        "sender.sqlite3",
        "receiver.sqlite3",
    ]);
    let reference = devices.workspaces[0]
        .create_ticket("Synced review")
        .unwrap()
        .reference;
    devices.sync(0);
    devices.sync(1);

    devices.workspaces[1]
        .set_following(&reference, true)
        .unwrap();
    agent_status(
        &mut devices.workspaces[1],
        &reference,
        Status::InReview,
        Some("agent"),
    );
    set_latest_status_time(
        devices.desks.directory.path().join("receiver.sqlite3"),
        "2026-01-01T00:00:00Z",
    );
    devices.sync(1);

    devices.sync(0);
    agent_status(&mut devices.workspaces[0], &reference, Status::Done, None);
    set_latest_status_time(
        devices.desks.directory.path().join("sender.sqlite3"),
        "2026-01-02T00:00:00Z",
    );
    devices.sync(0);
    devices.sync(1);

    agent_status(
        &mut devices.workspaces[0],
        &reference,
        Status::InReview,
        None,
    );
    set_latest_status_time(
        devices.desks.directory.path().join("sender.sqlite3"),
        "2026-06-01T00:00:00Z",
    );
    devices.sync(0);
    devices.sync(1);

    let receiver = &devices.workspaces[1];
    let public_latest = receiver
        .ticket_history(&reference)
        .unwrap()
        .into_iter()
        .rfind(|entry| entry.kind == "status")
        .unwrap();
    assert_eq!(public_latest.timestamp, "2026-06-01T00:00:00Z");
    assert_eq!(public_latest.to_value, "In review");
    assert!(public_latest.origin.is_some());

    let attention = receiver.inbox_attention().unwrap();
    let review = attention
        .reviews
        .iter()
        .find(|state| state.reference == reference)
        .unwrap();
    assert_eq!(review.status, Status::InReview);
    assert_eq!(review.latest_status_change.as_ref(), Some(&public_latest));
    assert!(review.status_history_number.is_none());
    assert_eq!(
        sorted_attention(attention),
        sorted_attention(attention_the_old_way(receiver))
    );
}

#[test]
fn chat_summaries_are_the_listed_chats_with_the_chats_in_their_folder() {
    let Seeded {
        mut workspace,
        _dir,
    } = seeded();
    let listed = workspace.list_tickets().unwrap();
    let mut chat = |title: &str, folder: &str, ticket: Option<usize>| {
        workspace
            .create_chat(
                None,
                NewChat {
                    title: Some(title.into()),
                    harness: "claude".into(),
                    execution_folder: folder.into(),
                    folder_managed: false,
                    links: ticket
                        .map(|n| ChatLink {
                            kind: ChatLinkKind::Ticket,
                            id: numbered(&listed, n).id,
                        })
                        .into_iter()
                        .collect(),
                },
            )
            .unwrap()
    };
    let first = chat("First", "/work/app", Some(1));
    let second = chat("Second", "/work/app", Some(3));
    let archived = chat("Archived", "/work/app", None);
    let trashed = chat("Trashed", "/work/app", None);
    chat("Elsewhere", "/work/site", Some(1));
    workspace.set_chat_archived(&archived.id, true).unwrap();
    workspace.set_chat_trashed(&trashed.id, true).unwrap();
    workspace.mark_chat_changed(&first.id).unwrap();
    workspace
        .set_chat_title(&second.id, Some("Second, renamed"))
        .unwrap();

    let outside_trash: Vec<Chat> = [ChatListFilter::Active, ChatListFilter::Archived]
        .into_iter()
        .flat_map(|filter| workspace.list_chats(filter).unwrap())
        .collect();
    for filter in [
        ChatListFilter::Active,
        ChatListFilter::Archived,
        ChatListFilter::Trashed,
    ] {
        let expected: Vec<ChatSummary> = workspace
            .list_chats(filter)
            .unwrap()
            .into_iter()
            .map(|chat| ChatSummary {
                folder_chats: outside_trash
                    .iter()
                    .filter(|other| {
                        other.id != chat.id && other.execution_folder == chat.execution_folder
                    })
                    .map(|other| FolderChat {
                        id: other.id.clone(),
                        title: other.title.clone(),
                        archived: other.archived,
                        trashed: other.trashed,
                    })
                    .collect(),
                chat,
            })
            .collect();
        assert_eq!(
            workspace.chat_summaries(filter).unwrap(),
            expected,
            "{filter:?}"
        );
    }
    let active = workspace.chat_summaries(ChatListFilter::Active).unwrap();
    assert_eq!(active.len(), 3);
    assert_eq!(active[0].chat.id, second.id);
    assert_eq!(
        active[0]
            .folder_chats
            .iter()
            .map(|chat| chat.id.as_str())
            .collect::<Vec<_>>(),
        [first.id.as_str(), archived.id.as_str()]
    );
}

#[test]
fn active_tickets_are_the_tickets_changed_last() {
    let Seeded { workspace, _dir } = seeded();
    let mut expected = workspace.list_tickets().unwrap();
    expected.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    for limit in [1, 4, 50] {
        let found: Vec<_> = workspace
            .active_tickets(limit)
            .unwrap()
            .into_iter()
            .map(|ticket| {
                (
                    ticket.reference,
                    ticket.title,
                    ticket.status,
                    ticket.updated_at,
                )
            })
            .collect();
        let wanted: Vec<_> = expected
            .iter()
            .take(limit)
            .map(|ticket| {
                (
                    ticket.reference.clone(),
                    ticket.title.clone(),
                    ticket.status,
                    ticket.updated_at.clone(),
                )
            })
            .collect();
        assert_eq!(found, wanted, "limit {limit}");
    }
}

#[test]
fn chat_suggestions_continue_review_and_triage_from_the_tickets_under_way() {
    let Seeded {
        mut workspace,
        _dir,
    } = seeded();
    let listed = workspace.list_tickets().unwrap();
    let reference = |n| numbered(&listed, n).reference;
    workspace.set_following(&reference(3), true).unwrap();
    workspace
        .add_activity(&reference(3), "Parser done", Some("agent"))
        .unwrap();
    let skip = std::collections::HashSet::from([numbered(&listed, 10).id]);
    let suggested: Vec<String> = workspace
        .chat_suggestions(None, skip)
        .unwrap()
        .into_iter()
        .map(|suggestion| match suggestion {
            ChatSuggestion::Continue { ticket, .. } => format!("continue {}", ticket.reference),
            ChatSuggestion::Review { ticket, .. } => format!("review {}", ticket.reference),
            ChatSuggestion::Triage { count, links, .. } => {
                let links: Vec<_> = links.into_iter().map(|ticket| ticket.reference).collect();
                format!("triage {count} {}", links.join(","))
            }
        })
        .collect();
    assert_eq!(
        suggested,
        [
            format!("continue {}", reference(3)),
            format!("review {}", reference(4)),
            format!("triage 1 {}", reference(3)),
        ]
    );
}

struct Seeded<W = Workspace> {
    workspace: W,
    _dir: tempfile::TempDir,
}

#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn status(workspace: &mut Workspace, ticket: &Ticket, status: Status) {
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(status),
                ..Default::default()
            },
        )
        .unwrap();
}

/// Twelve tickets: tags, a blocker that is Done and one that is not, a parent with two
/// children, a duplicate, Activities, a ticket in a Project, one in Trash, and every
/// status that the list and board group by.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn seeded() -> Seeded {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("models.sqlite3")).unwrap();
    let checkout = dir.path().join("app");
    std::fs::create_dir_all(&checkout).unwrap();
    let project = workspace
        .create_project("App", checkout.to_str().unwrap())
        .unwrap();
    let tickets: Vec<Ticket> = (1..=12)
        .map(|n| {
            workspace
                .create_ticket(&format!("Ticket {n} about the importer"))
                .unwrap()
        })
        .collect();
    let t = |n: usize| &tickets[n - 1];
    workspace.add_tag(&t(1).reference, "ui").unwrap();
    workspace.add_tag(&t(1).reference, "api").unwrap();
    workspace.add_tag(&t(3).reference, "ui").unwrap();
    workspace
        .add_dependency(&t(2).reference, &t(1).reference, None)
        .unwrap();
    workspace
        .add_dependency(&t(3).reference, &t(1).reference, None)
        .unwrap();
    workspace
        .add_dependency(&t(4).reference, &t(5).reference, None)
        .unwrap();
    status(&mut workspace, t(2), Status::Done);
    workspace
        .set_parent(&t(6).reference, Some(&t(5).reference), None)
        .unwrap();
    workspace
        .set_parent(&t(7).reference, Some(&t(5).reference), None)
        .unwrap();
    workspace
        .mark_duplicate(&t(8).reference, &t(9).reference, None)
        .unwrap();
    workspace
        .add_activity(&t(1).reference, "Started on the parser", Some("agent"))
        .unwrap();
    workspace
        .add_activity(&t(1).reference, &"Long brief ".repeat(200), None)
        .unwrap();
    workspace
        .add_activity(&t(10).reference, "Waiting on review", None)
        .unwrap();
    workspace
        .change_ticket(
            &t(10).reference,
            TicketPatch {
                project_id: Some(Some(project.id.clone())),
                body: Some("Räksmörgås for the gateway".into()),
                ..Default::default()
            },
        )
        .unwrap();
    status(&mut workspace, t(3), Status::InProgress);
    status(&mut workspace, t(10), Status::InProgress);
    status(&mut workspace, t(4), Status::InReview);
    status(&mut workspace, t(11), Status::Canceled);
    workspace.set_trashed(&t(12).reference, true, None).unwrap();
    Seeded {
        workspace,
        _dir: dir,
    }
}

/// The filters a list and a board page through.
fn pages() -> Vec<TicketFilter> {
    let mut filters = vec![
        TicketFilter::default(),
        TicketFilter {
            order: TicketOrder::Workflow,
            limit: 5,
            offset: 3,
            ..Default::default()
        },
        TicketFilter {
            query: "importer".into(),
            ..Default::default()
        },
        TicketFilter {
            tags: vec!["ui".into()],
            ..Default::default()
        },
    ];
    for status in [
        Status::Todo,
        Status::InProgress,
        Status::InReview,
        Status::Done,
        Status::Canceled,
        Status::Duplicate,
    ] {
        filters.push(TicketFilter {
            status: Some(status),
            order: TicketOrder::Workflow,
            ..Default::default()
        });
    }
    filters
}

#[test]
fn a_ticket_row_says_what_the_full_ticket_says_without_its_body() {
    let Seeded {
        mut workspace,
        _dir,
    } = seeded();
    for filter in pages() {
        let expected: Vec<TicketRow> = workspace
            .find_tickets_with_updates(&filter)
            .unwrap()
            .into_iter()
            .map(
                |TicketWithUpdate {
                     ticket,
                     latest_update,
                 }| {
                    // The seeded Workspace has no source, so no row names one.
                    assert!(ticket.source.is_none());
                    TicketRow {
                        project_status: None,
                        assigned_agent: None,
                        ticket_type: None,
                        fields: ticket.fields,
                        local_number: ticket.local_number.unwrap(),
                        tags: ticket.tags,
                        latest_update,
                        source: None,
                        duplicate_of: ticket.duplicate_of,
                        prerequisites: PrerequisiteCounts {
                            total: ticket.prerequisites.len(),
                            unresolved: ticket
                                .prerequisites
                                .iter()
                                .filter(|blocker| blocker.unresolved)
                                .count(),
                        },
                        publication_pending: ticket.publication.is_some(),
                        cover_image: None,
                        sort_value: None,
                        first_unresolved: ticket
                            .prerequisites
                            .iter()
                            .find(|blocker| blocker.unresolved)
                            .cloned(),
                        parent: ticket.parent,
                        id: ticket.id,
                        reference: ticket.reference,
                        title: ticket.title,
                        status: ticket.status,
                        trashed: ticket.trashed,
                        project_id: ticket.project_id,
                        plan_id: ticket.plan_id,
                        availability: ticket.availability,
                        updated_at: ticket.updated_at,
                    }
                },
            )
            .collect();
        assert_eq!(workspace.find_ticket_rows(&filter).unwrap(), expected);
    }
    let rows = workspace
        .find_ticket_rows(&TicketFilter::default())
        .unwrap();
    let first = rows
        .iter()
        .find(|row| row.title.starts_with("Ticket 1 "))
        .unwrap();
    assert_eq!(first.tags, ["api", "ui"]);
    assert_eq!(
        first.prerequisites,
        PrerequisiteCounts {
            total: 2,
            unresolved: 1
        }
    );
    let blocker = first.first_unresolved.as_ref().unwrap();
    assert_eq!(
        blocker.reference,
        numbered(&workspace.list_tickets().unwrap(), 3).reference
    );
    let brief = &first.latest_update.as_ref().unwrap().brief;
    assert!(brief.truncated && brief.text.chars().count() == 1024);
    let reference = first.reference.clone();
    let blocker = blocker.reference.clone();
    workspace.set_trashed(&blocker, true, None).unwrap();
    let filter = TicketFilter {
        tags: vec!["api".into()],
        ..Default::default()
    };
    let row = workspace.find_ticket_rows(&filter).unwrap().remove(0);
    let full = workspace.show_ticket(&reference).unwrap();
    assert_eq!(
        row.first_unresolved.as_ref(),
        full.prerequisites.iter().find(|item| item.unresolved)
    );
    assert!(row.first_unresolved.as_ref().unwrap().trashed);

    workspace.set_trashed(&blocker, false, None).unwrap();
    workspace
        .change_ticket(
            &blocker,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let row = workspace.find_ticket_rows(&filter).unwrap().remove(0);
    assert!(row.first_unresolved.is_none());
    assert_eq!(row.availability.as_deref(), Some("Ready"));
}

#[test]
fn a_listed_ticket_is_the_ticket_shown_on_its_own() {
    let Seeded { workspace, _dir } = seeded();
    let listed = workspace.list_tickets().unwrap();
    assert_eq!(listed.len(), 11);
    let numbered = |n: usize| {
        listed
            .iter()
            .find(|ticket| ticket.title.starts_with(&format!("Ticket {n} ")))
            .unwrap()
    };
    assert_eq!(numbered(1).availability.as_deref(), Some("Blocked"));
    assert_eq!(
        numbered(1)
            .prerequisites
            .iter()
            .map(|blocker| (blocker.reference.clone(), blocker.unresolved))
            .collect::<Vec<_>>(),
        [
            (numbered(2).reference.clone(), false),
            (numbered(3).reference.clone(), true)
        ]
    );
    assert_eq!(
        numbered(5)
            .children
            .iter()
            .map(|child| child.reference.clone())
            .collect::<Vec<_>>(),
        [numbered(6).reference.clone(), numbered(7).reference.clone()]
    );
    assert_eq!(
        numbered(6).parent.as_ref().map(|parent| &parent.reference),
        Some(&numbered(5).reference)
    );
    assert_eq!(
        numbered(8).duplicate_of,
        Some(numbered(9).reference.clone())
    );
    assert_eq!(numbered(9).duplicates, [numbered(8).reference.clone()]);
    assert!(numbered(10).latest_update.is_some() && numbered(4).latest_update.is_none());
    for ticket in listed {
        assert_eq!(ticket, workspace.show_ticket(&ticket.reference).unwrap());
    }
    let page = workspace
        .find_tickets(&TicketFilter {
            order: TicketOrder::Workflow,
            ..Default::default()
        })
        .unwrap();
    for ticket in page {
        assert_eq!(ticket, workspace.show_ticket(&ticket.reference).unwrap());
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn an_unfollowed_command_line_review_reaches_the_inbox_and_dismissal_is_per_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("reviews.sqlite3")).unwrap();
    let ticket = workspace
        .create_ticket("Review an unfollowed ticket")
        .unwrap();
    workspace.act_from_command_line().unwrap();
    agent_status(&mut workspace, &ticket.reference, Status::InReview, None);
    let inbox = workspace.inbox_attention().unwrap();
    let entry = inbox
        .entries
        .iter()
        .find(|entry| entry.reference == ticket.reference)
        .unwrap();
    assert_eq!(entry.editing_agent.as_deref(), Some("Command line"));
    assert!(!entry.read);
    let first = entry.review_cycle.as_ref().unwrap().id.clone();
    workspace
        .set_reviews_dismissed(std::slice::from_ref(&first), true)
        .unwrap();
    assert!(
        !workspace
            .inbox_attention()
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.reference == ticket.reference && entry.review_cycle.is_some())
    );
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().status,
        Status::InReview
    );
    agent_status(&mut workspace, &ticket.reference, Status::InProgress, None);
    agent_status(&mut workspace, &ticket.reference, Status::InReview, None);
    let inbox = workspace.inbox_attention().unwrap();
    let next = inbox
        .entries
        .iter()
        .find_map(|entry| entry.review_cycle.as_ref())
        .unwrap();
    assert_ne!(next.id, first);
}
