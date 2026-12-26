#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions through Workspace sync: two desktops read the same thread, and nothing
//! a sync brings in starts work.

use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteStorage};
use ticketd_core::sync::{SyncChoice, SyncResolution};
use ticketd_core::{
    AnchorState, DiscussionOutcomeKind, DiscussionSource, DiscussionThread, Error, FileLocator,
    NewSelection, OutcomeTicket, SyncKind, SyncValue, Workspace,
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
        .start_discussion(
            &source,
            Some(&retried()),
            "When would this double charge?",
            None,
        )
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
    for table in [
        "chats",
        "chat_messages",
        "chat_turns",
        "chat_submission_attempts",
    ] {
        let rows: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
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
    for (device, body) in [
        (0, "From the first desktop."),
        (1, "From the second desktop."),
    ] {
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
            "kind",
            "format",
            "id",
            "source_kind",
            "source",
            "anchor",
            "created_at",
            "updated_at",
        ]
        .into(),
        "{file}"
    );
    assert!(file.contains("format: 16"), "{file}");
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
        .apply_sync_record(
            &from
                .export_sync_record(SyncKind::Document, &source.id)
                .unwrap(),
        )
        .unwrap();
    other.apply_sync_record(&record).unwrap();

    let question = record.parts[0].id.clone();
    let reply = other
        .reply_to_discussion(&id, Some(&question), "Later.", None)
        .unwrap();

    assert_eq!(thread(&other, &id).entries.last(), Some(&reply));
}

fn file_text(devices: &Devices, id: &str) -> String {
    let key = RemoteKey::new(RemoteKind::Discussion, id);
    String::from_utf8(devices.desks.file(&key).1).unwrap()
}

/// One discussion on each kind of source, on the first desktop.
fn on_every_source(workspace: &mut Workspace) -> Vec<(DiscussionSource, String)> {
    let document = workspace.create_document(Some("Spec"), SPEC).unwrap().id;
    let ticket = workspace.create_ticket("Retries").unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                body: Some(SPEC.into()),
                ..Default::default()
            },
        )
        .unwrap();
    let update = workspace
        .add_activity(&ticket.reference, "Retried once by hand.", None)
        .unwrap()
        .id;
    let file = workspace
        .import_attachment_bytes("screen.png", "screen.png", b"pixels", |_, _| true)
        .unwrap()
        .id;
    let plan = workspace.create_plan("Payments").unwrap().id;
    [
        (DiscussionSource::document(&document), Some(retried())),
        (DiscussionSource::ticket(&ticket.id), Some(retried())),
        (DiscussionSource::ticket_update(&ticket.id, &update), None),
        (DiscussionSource::attachment(&file), None),
        (DiscussionSource::plan(&plan), None),
    ]
    .map(|(source, selection)| {
        let id = workspace
            .start_discussion(&source, selection.as_ref(), "Is this right?", None)
            .unwrap()
            .id;
        (source, id)
    })
    .into()
}

#[test]
fn a_discussion_on_every_kind_of_source_reads_the_same_on_both_desktops() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let made = on_every_source(&mut devices.workspaces[0]);
    devices.sync(0);
    devices.sync(1);

    for (source, id) in &made {
        let [a, b] = [0, 1].map(|at| thread(&devices.workspaces[at], id));
        assert_eq!(a.discussion.source, *source);
        assert_eq!(a.discussion.anchor, b.discussion.anchor, "{source:?}");
        assert_eq!(
            a.discussion.anchor_state, b.discussion.anchor_state,
            "{source:?}"
        );
        let pins = |thread: &DiscussionThread| {
            thread
                .discussion
                .file
                .as_ref()
                .map(|file| (file.pinned.clone(), file.original.clone()))
        };
        assert_eq!(pins(&a), pins(&b), "{source:?}");
        assert_eq!(a.entries, b.entries, "{source:?}");
    }
    for device in [1, 0] {
        assert_eq!(devices.sync(device).uploaded, 0);
    }
}

#[test]
fn a_discussion_that_arrives_before_its_source_is_kept_and_shows_once_it_does() {
    // A File's bytes travel apart from records, so its discussion stays readable and
    // says the File is not here.
    let directory = tempfile::tempdir().unwrap();
    let mut from = Workspace::open(directory.path().join("from")).unwrap();
    let made = on_every_source(&mut from);
    let mut other = Workspace::open(directory.path().join("other")).unwrap();
    for (_, id) in &made {
        let record = from.export_sync_record(SyncKind::Discussion, id).unwrap();
        other.apply_sync_record(&record).unwrap();
    }
    for kind in [SyncKind::Document, SyncKind::Ticket, SyncKind::Plan] {
        for record in from.sync_record_ids(kind).unwrap() {
            let record = from.export_sync_record(kind, &record).unwrap();
            other.apply_sync_record(&record).unwrap();
        }
    }

    for (source, id) in &made {
        let held = thread(&other, id);
        assert_eq!(held.discussion.source, *source);
        assert_eq!(held.entries, thread(&from, id).entries);
        assert_eq!(
            held.discussion.file.map(|file| file.pinned),
            thread(&from, id).discussion.file.map(|file| file.pinned)
        );
    }
}

#[test]
fn an_outcome_that_arrives_before_its_ticket_waits_for_it() {
    let (mut devices, source, id) = discussed();
    let from = &mut devices.workspaces[0];
    let ticket = from
        .create_ticket_from_discussion(
            "action-1",
            &id,
            &OutcomeTicket {
                title: "Guard retries".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let export = |kind, record: &str| from.export_sync_record(kind, record).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut other = Workspace::open(directory.path().join("other")).unwrap();
    other
        .apply_sync_record(&export(SyncKind::Document, &source.id))
        .unwrap();
    other
        .apply_sync_record(&export(SyncKind::Discussion, &id))
        .unwrap();

    let waiting = thread(&other, &id).discussion.outcomes;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, "action-1");
    assert_eq!(waiting[0].target_id, ticket.id);
    assert_eq!(waiting[0].target, None);

    other
        .apply_sync_record(&export(SyncKind::Ticket, &ticket.id))
        .unwrap();
    let outcomes = thread(&other, &id).discussion.outcomes;
    assert_eq!(
        outcomes[0].target.as_ref().unwrap().reference,
        ticket.reference
    );
}

#[test]
fn a_ticket_that_arrives_before_the_record_it_was_discussed_on_shows_no_error() {
    let (mut devices, source, id) = discussed();
    let from = &mut devices.workspaces[0];
    let ticket = from
        .create_ticket_from_discussion(
            "action-1",
            &id,
            &OutcomeTicket {
                title: "Guard retries".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let export = |kind, record: &str| from.export_sync_record(kind, record).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut other = Workspace::open(directory.path().join("other")).unwrap();
    other
        .apply_sync_record(&export(SyncKind::Discussion, &id))
        .unwrap();
    other
        .apply_sync_record(&export(SyncKind::Ticket, &ticket.id))
        .unwrap();

    assert!(
        other
            .ticket_discussion_origins(&ticket.reference)
            .unwrap()
            .is_empty()
    );
    other
        .apply_sync_record(&export(SyncKind::Document, &source.id))
        .unwrap();
    assert_eq!(
        other
            .ticket_discussion_origins(&ticket.reference)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn outcomes_recorded_apart_are_all_kept() {
    let (mut devices, _, id) = discussed();
    devices.workspaces[0]
        .create_ticket_from_discussion(
            "from-a",
            &id,
            &OutcomeTicket {
                title: "Guard retries".into(),
                ..Default::default()
            },
        )
        .unwrap();
    // As a confirmed implementation and a confirmed edit are stored.
    let database = devices.desks.directory.path().join(&devices.names[1]);
    rusqlite::Connection::open(database)
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO discussion_outcomes (id, discussion_id, kind, target_id, revision, partial)
             VALUES ('request-9:abc', '{id}', 'implementation', '/work/payments', 'abc', 1),
                    ('request-8:def', '{id}', 'document', '0b9c51a5-32f0-4b5c-9a39-5f6f2f0b6f10', 'def', 0)"
        ))
        .unwrap();
    for device in [0, 1, 0] {
        assert_eq!(devices.sync(device).conflicts, 0);
    }

    let [a, mut b] = [0, 1].map(|at| thread(&devices.workspaces[at], &id).discussion.outcomes);
    // Only the desktop that confirmed it knows where the folder is.
    let confirmed = b
        .iter_mut()
        .find(|made| made.id == "request-9:abc")
        .unwrap();
    assert_eq!(confirmed.target_id, "/work/payments");
    let built = a.iter().find(|made| made.id == "request-9:abc").unwrap();
    assert_eq!(built.target_id, "payments");
    confirmed.target_id.clone_from(&built.target_id);
    confirmed.target.clone_from(&built.target);
    assert_eq!(a, b);
    assert_eq!(a.len(), 3);
    assert_eq!(built.kind, DiscussionOutcomeKind::Implementation);
    assert_eq!(built.revision.as_deref(), Some("abc"));
    assert!(built.partial);
    assert!(!a.iter().any(|made| made.id != built.id && made.partial));
}

#[test]
fn reopening_wins_over_a_desktop_that_only_replied() {
    let (mut devices, _, id) = discussed();
    devices.workspaces[0]
        .set_discussion_resolved(&id, true)
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    devices.workspaces[0]
        .set_discussion_resolved(&id, false)
        .unwrap();
    devices.workspaces[1]
        .reply_to_discussion(&id, None, "Still open for me.", None)
        .unwrap();
    for device in [0, 1, 0] {
        assert_eq!(devices.sync(device).conflicts, 0);
    }

    let [a, b] = [0, 1].map(|at| thread(&devices.workspaces[at], &id));
    assert_eq!(a, b);
    assert_eq!(a.discussion.resolved_at, None);
    assert_eq!(a.entries.len(), 2);
}

#[test]
fn reopening_against_resolving_again_is_held_for_review() {
    let (mut devices, _, id) = discussed();
    devices.workspaces[0]
        .set_discussion_resolved(&id, true)
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    devices.workspaces[0]
        .set_discussion_resolved(&id, false)
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    for resolved in [false, true] {
        devices.workspaces[1]
            .set_discussion_resolved(&id, resolved)
            .unwrap();
    }
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);

    let review = devices.workspaces[1]
        .sync_conflict(SyncKind::Discussion, &id)
        .unwrap();
    assert_eq!(review.fields[0].field, "resolved_at");
}

#[test]
fn competing_moves_of_a_pin_on_a_file_are_held_for_review() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let ws = &mut devices.workspaces[0];
    let file = ws
        .import_attachment_bytes("screen.png", "screen.png", b"pixels", |_, _| true)
        .unwrap()
        .id;
    let region = |x| FileLocator::ImageRegion {
        x,
        y: 100,
        width: 500,
        height: 500,
    };
    let id = ws
        .start_file_discussion(&file, None, &region(100), None, "This button", None)
        .unwrap()
        .id;
    devices.sync(0);
    devices.sync(1);
    for (device, x) in [(0, 2000), (1, 3000)] {
        devices.workspaces[device]
            .relocate_file_discussion(&id, None, &region(x), None)
            .unwrap();
    }
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);

    let ws = &mut devices.workspaces[1];
    let pinned = |ws: &Workspace| thread(ws, &id).discussion.file.unwrap();
    assert_eq!(pinned(ws).pinned.locator, region(3000));
    let review = ws.sync_conflict(SyncKind::Discussion, &id).unwrap();
    let field = &review.fields[0];
    assert_eq!(field.field, "pinned");
    ws.resolve_sync_conflict(
        SyncKind::Discussion,
        &id,
        &[SyncResolution {
            field: field.field.clone(),
            choice: SyncChoice::Remote,
            detected_at: field.detected_at.clone(),
        }],
    )
    .unwrap();
    assert_eq!(pinned(ws).pinned.locator, region(2000));
    assert_eq!(pinned(ws).original.locator, region(100));
}

/// A location kind this version does not know travels as it is stored.
#[test]
fn a_location_is_carried_without_being_read() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let ws = &mut devices.workspaces[0];
    let file = ws
        .import_attachment_bytes("clip.png", "clip.png", b"pixels", |_, _| true)
        .unwrap()
        .id;
    let id = ws
        .start_file_discussion(&file, None, &FileLocator::Whole, None, "Here", None)
        .unwrap()
        .id;
    let later = r#"{"filename":"clip.mp4","locator":{"kind":"video_moment","at":12}}"#;
    let database = devices.desks.directory.path().join(&devices.names[0]);
    rusqlite::Connection::open(database)
        .unwrap()
        .execute(
            "UPDATE discussion_file_anchors SET pinned = ?1, original = ?1",
            [later],
        )
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let database = devices.desks.directory.path().join(&devices.names[1]);
    let stored: (String, String) = rusqlite::Connection::open(database)
        .unwrap()
        .query_row(
            "SELECT pinned, original FROM discussion_file_anchors WHERE discussion_id = ?1",
            [&id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, (later.to_owned(), later.to_owned()));

    // It reads as a place that cannot be shown, and the File's other discussions open.
    let shown = thread(&devices.workspaces[1], &id).discussion;
    assert_eq!(shown.anchor_state, ticketd_core::AnchorState::Unavailable);
    assert_eq!(shown.file.unwrap().pinned.filename, "clip.mp4");
}

/// An app that reads up to a lower format sees these files as this one sees format 17.
#[test]
fn a_discussion_file_declares_format_16_and_a_higher_one_is_left_alone() {
    let (mut devices, _, id) = discussed();
    let synced = file_text(&devices, &id);
    assert!(synced.contains("format: 16\n"), "{synced}");
    let key = RemoteKey::new(RemoteKind::Discussion, &id);
    let (version, _) = devices.desks.file(&key);
    let newer = synced.replacen("format: 16\n", "format: 17\nmood: \"happy\"\n", 1);
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "newer.md",
            Some(&version),
            &mut std::io::Cursor::new(newer.clone().into_bytes()),
        )
        .unwrap();

    assert_eq!(devices.sync(1).skipped, 1);
    devices.workspaces[1]
        .reply_to_discussion(&id, None, "Written here.", None)
        .unwrap();
    assert_eq!(devices.sync(1).uploaded, 0);
    assert_eq!(file_text(&devices, &id), newer);
}
