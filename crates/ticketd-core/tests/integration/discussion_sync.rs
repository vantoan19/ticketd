#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions through Workspace sync: two desktops read the same thread, and nothing
//! a sync brings in starts work.

use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteStorage};
use ticketd_core::sync::{SyncChoice, SyncResolution};
use ticketd_core::{
    AnchorState, DiscussionSource, DiscussionThread, Error, NewSelection, SyncKind, SyncValue,
    Workspace,
};

use crate::support::sync_desks::Devices;

const SPEC: &str = "A failed charge is retried automatically after one hour.";

fn retried() -> NewSelection {
    NewSelection {
        quote: "retried automatically".into(),
        prefix: "A failed charge is ".into(),
        suffix: " after one hour.".into(),
    }
}

/// Two desktops that both hold one Document with a comment on a passage of it.
fn discussed() -> (Devices, DiscussionSource, String) {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let ws = &mut devices.workspaces[0];
    let document = ws.create_document(Some("Spec"), SPEC).unwrap();
    let source = DiscussionSource::document(&document.id);
    let id = ws
        .start_discussion(&source, Some(&retried()), "When would this double charge?", None)
        .unwrap()
        .id;
    devices.sync(0);
    devices.sync(1);
    (devices, source, id)
}

fn thread(workspace: &Workspace, id: &str) -> DiscussionThread {
    workspace.discussion(id, 200, 0).unwrap()
}

/// A sync must not start work: no Chat, message, Turn or attempt to send one.
fn assert_no_work(devices: &Devices, device: usize) {
    let database = devices.desks.directory.path().join(&devices.names[device]);
    let connection = rusqlite::Connection::open(database).unwrap();
    for table in ["chats", "chat_messages", "chat_turns", "chat_submission_attempts"] {
        let rows: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
}

#[test]
fn a_second_desktop_reads_comments_published_replies_and_outcome_links() {
    let (mut devices, source, id) = discussed();
    let ws = &mut devices.workspaces[0];
    let question = thread(ws, &id).entries[0].id.clone();
    ws.reply_to_discussion(
        &id,
        Some(&question),
        "After a timeout.\n\n<!-- ticketd:comment -->\nTracked in [the fix](ticketd://ticket/T-ABC1).",
        Some("reviewer"),
    )
    .unwrap();
    ws.set_discussion_resolved(&id, true).unwrap();
    devices.sync(0);
    devices.sync(1);

    let [a, b] = [0, 1].map(|at| thread(&devices.workspaces[at], &id));
    assert_eq!(a, b);
    assert_eq!(b.entries.len(), 2);
    assert_eq!(b.entries[1].editing_agent.as_deref(), Some("reviewer"));
    assert_eq!(b.entries[1].parent_id.as_deref(), Some(question.as_str()));
    assert!(b.discussion.resolved_at.is_some());
    let listed = devices.workspaces[1]
        .discussions(&source, true, 50, 0)
        .unwrap();
    assert_eq!(listed.discussions.len(), 1);
    assert_no_work(&devices, 1);
}

#[test]
fn replies_added_apart_are_both_kept_in_one_order() {
    let (mut devices, _, id) = discussed();
    for (device, body) in [(0, "From the first desktop."), (1, "From the second desktop.")] {
        devices.workspaces[device]
            .reply_to_discussion(&id, None, body, None)
            .unwrap();
    }
    for device in [0, 1, 0] {
        assert_eq!(devices.sync(device).conflicts, 0);
    }

    let [a, b] = [0, 1].map(|at| thread(&devices.workspaces[at], &id));
    assert_eq!(a, b);
    assert_eq!(a.entries.len(), 3);
}

#[test]
fn resolving_on_both_desktops_needs_no_review() {
    let (mut devices, _, id) = discussed();
    for device in [0, 1] {
        devices.workspaces[device]
            .set_discussion_resolved(&id, true)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for device in [0, 1, 0] {
        assert_eq!(devices.sync(device).conflicts, 0);
    }

    let [a, b] = [0, 1].map(|at| thread(&devices.workspaces[at], &id));
    assert_eq!(a.discussion.resolved_at, b.discussion.resolved_at);
}

#[test]
fn competing_relocations_are_held_for_review() {
    let (mut devices, _, id) = discussed();
    for (device, quote) in [(0, "A failed charge"), (1, "after one hour")] {
        let selection = NewSelection {
            quote: quote.into(),
            ..Default::default()
        };
        devices.workspaces[device]
            .relocate_discussion(&id, Some(&selection))
            .unwrap();
    }
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);

    let ws = &mut devices.workspaces[1];
    let quote = |ws: &Workspace| thread(ws, &id).discussion.anchor.unwrap().quote;
    assert_eq!(quote(ws), "after one hour");
    let review = ws.sync_conflict(SyncKind::Discussion, &id).unwrap();
    let resolution = |choice| SyncResolution {
        field: review.fields[0].field.clone(),
        choice,
        detected_at: review.fields[0].detected_at.clone(),
    };
    assert!(matches!(
        ws.resolve_sync_conflict(
            SyncKind::Discussion,
            &id,
            &[resolution(SyncChoice::Edited("elsewhere".into()))]
        ),
        Err(Error::SyncReviewChanged)
    ));
    ws.resolve_sync_conflict(SyncKind::Discussion, &id, &[resolution(SyncChoice::Remote)])
        .unwrap();
    assert_eq!(quote(ws), "A failed charge");
    for device in [1, 0] {
        devices.sync(device);
    }
    assert_eq!(quote(&devices.workspaces[0]), "A failed charge");
}

#[test]
fn a_synced_discussion_carries_only_what_the_thread_shows() {
    let (devices, _, id) = discussed();
    let file = String::from_utf8(
        devices
            .desks
            .file(&RemoteKey::new(RemoteKind::Discussion, &id))
            .1,
    )
    .unwrap();

    let fields: std::collections::BTreeSet<&str> = file
        .lines()
        .filter(|line| !line.starts_with("<!--") && !line.starts_with('#'))
        .filter_map(|line| line.split_once(':').map(|(name, _)| name))
        .collect();
    assert_eq!(
        fields,
        [
            "kind", "format", "id", "source_kind", "source", "anchor", "created_at", "updated_at",
        ]
        .into(),
        "{file}"
    );
    assert!(file.contains("format: 14"), "{file}");
}

#[test]
fn a_replayed_file_changes_nothing_and_starts_no_work() {
    let (mut devices, _, id) = discussed();
    let before = thread(&devices.workspaces[1], &id);
    let key = RemoteKey::new(RemoteKind::Discussion, &id);
    let (version, bytes) = devices.desks.file(&key);
    // The same thread again, as a new version of the file.
    let replayed = String::from_utf8(bytes)
        .unwrap()
        .replace("synced from: Desk A", "synced from: Desk C")
        .into_bytes();
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "replayed.md",
            Some(&version),
            &mut std::io::Cursor::new(replayed),
        )
        .unwrap();
    devices.sync(1);
    devices.sync(1);

    assert_eq!(thread(&devices.workspaces[1], &id), before);
    assert_no_work(&devices, 1);
}

#[test]
fn a_discussion_that_arrives_before_its_document_waits_for_it() {
    let (devices, source, id) = discussed();
    let from = &devices.workspaces[0];
    let export = |kind, record: &str| from.export_sync_record(kind, record).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut other = Workspace::open(directory.path().join("other")).unwrap();

    other
        .apply_sync_record(&export(SyncKind::Discussion, &id))
        .unwrap();
    assert!(matches!(
        other.discussion(&id, 10, 0),
        Err(Error::DocumentNotFound(_))
    ));
    other
        .apply_sync_record(&export(SyncKind::Document, &source.id))
        .unwrap();

    let held = thread(&other, &id);
    assert_eq!(held.discussion.source, source);
    assert_eq!(
        held.discussion.anchor_state,
        AnchorState::Attached { occurrence: 0 }
    );
}

#[test]
fn a_reply_sorts_after_a_comment_stamped_by_a_faster_clock() {
    let (devices, source, id) = discussed();
    let from = &devices.workspaces[0];
    let mut record = from.export_sync_record(SyncKind::Discussion, &id).unwrap();
    for part in &mut record.parts {
        for field in ["created_at", "updated_at"] {
            part.fields.insert(
                field.into(),
                SyncValue::Text("2999-01-01T00:00:00.000Z".into()),
            );
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let mut other = Workspace::open(directory.path().join("other")).unwrap();
    other
        .apply_sync_record(&from.export_sync_record(SyncKind::Document, &source.id).unwrap())
        .unwrap();
    other.apply_sync_record(&record).unwrap();

    let question = record.parts[0].id.clone();
    let reply = other
        .reply_to_discussion(&id, Some(&question), "Later.", None)
        .unwrap();

    assert_eq!(thread(&other, &id).entries.last(), Some(&reply));
}
