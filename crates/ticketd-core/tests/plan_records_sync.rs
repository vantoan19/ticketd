//! Plan updates, automatic events, Implementation evidence and direct files through Workspace
//! sync: round trips on the fake storage, Google Drive and S3, two desktops adding and editing
//! at once, and what is never sent anywhere else.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use ticketd_core::drive::DriveRemote;
use ticketd_core::s3::{S3Remote, S3Target};
use ticketd_core::sync::remote::*;
use ticketd_core::sync::{AttachmentDownload, S3Binding};
use ticketd_core::{
    ActivityPatch, EvidenceInput, EvidenceKind, PlanEventChange, PlanFeedEntry, SyncKind,
    SyncPartKind, SyncRecord, Workspace,
};

#[path = "support/drive_sim.rs"]
mod drive_sim;
use drive_sim::{DriveSim, Vault};
#[path = "support/s3_sim.rs"]
mod s3_sim;
use s3_sim::{FakeCredentials, S3Sim};
#[path = "support/sync_desks.rs"]
mod sync_desks;
use sync_desks::{BYTES, Devices};

const NAMES: [&str; 3] = ["Desk A", "Desk B", "Desk C"];

fn evidence(name: &str) -> EvidenceInput {
    EvidenceInput {
        kind: EvidenceKind::Verification,
        name: name.into(),
        value: "passed".into(),
        editing_agent: Some("agent".into()),
    }
}

fn updates(workspace: &Workspace, plan: &str) -> Vec<(String, String)> {
    let mut found: Vec<_> = workspace
        .plan_record_feed(plan, 100, 0, true)
        .unwrap()
        .into_iter()
        .filter_map(|entry| match entry {
            PlanFeedEntry::Authored { update } => Some((update.id, update.brief)),
            PlanFeedEntry::Automatic { .. } => None,
        })
        .collect();
    found.sort();
    found
}

fn events(workspace: &Workspace, plan: &str) -> Vec<(String, PlanEventChange)> {
    let mut found: Vec<_> = workspace
        .plan_record_feed(plan, 100, 0, false)
        .unwrap()
        .into_iter()
        .filter_map(|entry| match entry {
            PlanFeedEntry::Automatic { event } => Some((event.id, event.change)),
            PlanFeedEntry::Authored { .. } => None,
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

fn evidence_of(workspace: &Workspace, plan: &str) -> Vec<(String, String)> {
    let mut found: Vec<_> = workspace
        .plan_evidence(plan, 100, 0)
        .unwrap()
        .into_iter()
        .map(|item| (item.id, item.name))
        .collect();
    found.sort();
    found
}

/// A Plan with every kind of record, made on `origin`, and read on an independent Workspace.
fn plan_records_reach_an_independent_workspace(
    origin_remote: &dyn RemoteStorage,
    reader_remote: &dyn RemoteStorage,
    connect: impl Fn(&mut Workspace),
) {
    let directory = tempfile::tempdir().unwrap();
    let desk = |name: &str| {
        let mut workspace = Workspace::open(directory.path().join(name)).unwrap();
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        connect(&mut workspace);
        workspace
    };
    let sync = |workspace: &mut Workspace, remote: &dyn RemoteStorage| {
        let status = workspace.sync_now(remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
    };
    let mut origin = desk("Studio desktop");
    let plan = origin.create_plan("Launch").unwrap().id;
    origin
        .sync_upload_workspace(origin_remote, "Plan records")
        .unwrap();
    sync(&mut origin, origin_remote);
    let folder = reader_remote.folders().unwrap().remove(0).id;
    let (mut reader, _) = desk("Reader desktop")
        .sync_download_workspace(reader_remote, &folder)
        .unwrap();
    sync(&mut reader, reader_remote);

    origin
        .change_plan(&plan, Some("Launch week"), None)
        .unwrap();
    let update = origin
        .add_plan_update(
            &plan,
            "Shipped the **first** slice",
            Some("agent"),
            Some("# Notes\n\nDetails"),
            None,
        )
        .unwrap();
    let proof = origin.add_plan_evidence(&plan, evidence("checks")).unwrap();
    let file = origin
        .import_attachment_bytes("request-1", "notes.txt", BYTES, |_, _| true)
        .unwrap();
    origin.set_plan_attachment(&plan, &file.id, true).unwrap();
    sync(&mut origin, origin_remote);
    sync(&mut reader, reader_remote);

    assert_eq!(
        updates(&reader, &plan),
        [(update.id.clone(), update.brief.clone())]
    );
    let received = reader.plan_update(&plan, &update.id).unwrap();
    let details = received.supporting_document_id.clone().unwrap();
    assert_eq!(
        Some(&details),
        update.supporting_document_id.as_ref(),
        "the Details Document arrives with its update"
    );
    assert_eq!(
        reader.show_document(&details).unwrap().body,
        "# Notes\n\nDetails"
    );
    assert_eq!(evidence_of(&reader, &plan), [(proof.id, "checks".into())]);
    assert_eq!(events(&origin, &plan), events(&reader, &plan));
    assert!(!events(&reader, &plan).is_empty());
    let files = reader.plan_attachments(&plan).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].id, file.id);
    assert_eq!(
        std::fs::read(reader.attachment_open_path(&file.id).unwrap()).unwrap(),
        BYTES
    );
    // Nothing is left to send, and the received events were not made again.
    assert_eq!(reader.dirty_records().unwrap().len(), 0);
    let before = events(&reader, &plan).len();
    sync(&mut reader, reader_remote);
    assert_eq!(events(&reader, &plan).len(), before);

    // A removal travels too.
    origin.delete_plan_update(&plan, &update.id).unwrap();
    origin.set_plan_attachment(&plan, &file.id, false).unwrap();
    sync(&mut origin, origin_remote);
    sync(&mut reader, reader_remote);
    assert_eq!(updates(&reader, &plan), []);
    assert_eq!(reader.plan_attachments(&plan).unwrap(), []);
    assert_eq!(evidence_of(&reader, &plan).len(), 1);
}

#[test]
fn plan_records_round_trip_through_the_fake_storage() {
    let remote = FakeRemote::new();
    plan_records_reach_an_independent_workspace(&remote, &remote.clone(), |workspace| {
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
    });
}

#[test]
fn plan_records_round_trip_through_drive() {
    let sim = DriveSim::default();
    let connection = uuid::Uuid::new_v4().to_string();
    let a = DriveRemote::new(&connection, &Vault, &sim);
    let b = DriveRemote::new(&connection, &Vault, &sim);
    plan_records_reach_an_independent_workspace(&a, &b, |workspace| {
        workspace
            .sync_connect(&connection, "test@example.com")
            .unwrap();
    });
}

#[test]
fn plan_records_round_trip_through_s3() {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let a = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let b = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let target: S3Target = s3_sim::target();
    let binding = S3Binding {
        bucket: target.bucket().into(),
        prefix: "ticketd/".into(),
        profile: "test".into(),
        aws_cli_path: None,
        endpoint: Some(target.endpoint().unwrap_or_default().to_owned()),
    };
    plan_records_reach_an_independent_workspace(&a, &b, |workspace| {
        workspace
            .sync_connect_s3(&binding, "arn:aws:iam::123456789012:user/ticketd")
            .unwrap();
    });
}

fn settle(devices: &mut Devices, order: [usize; 3]) {
    for _ in 0..3 {
        for device in order {
            devices.sync(device);
        }
    }
}

fn shared_plan(devices: &mut Devices) -> String {
    let plan = devices.workspaces[0].create_plan("Launch").unwrap().id;
    settle(devices, [0, 1, 2]);
    plan
}

#[test]
fn updates_evidence_and_events_added_on_different_desktops_all_survive() {
    let mut devices = Devices::new(&NAMES);
    let plan = shared_plan(&mut devices);
    for (device, brief) in [(0, "From A"), (1, "From B"), (2, "From C")] {
        let workspace = &mut devices.workspaces[device];
        workspace
            .add_plan_update(&plan, brief, None, None, None)
            .unwrap();
        workspace
            .add_plan_evidence(&plan, evidence(&format!("check {brief}")))
            .unwrap();
    }
    devices.workspaces[0]
        .set_plan_purpose(&plan, "Ship it")
        .unwrap();
    settle(&mut devices, [2, 0, 1]);
    settle(&mut devices, [0, 1, 2]);

    for workspace in &devices.workspaces {
        let briefs: Vec<_> = updates(workspace, &plan).into_iter().map(|u| u.1).collect();
        let mut briefs = briefs;
        briefs.sort();
        assert_eq!(briefs, ["From A", "From B", "From C"]);
        assert_eq!(evidence_of(workspace, &plan).len(), 3);
        assert_eq!(workspace.sync_conflicts().unwrap(), []);
    }
    let expected = (
        updates(&devices.workspaces[0], &plan),
        events(&devices.workspaces[0], &plan),
        evidence_of(&devices.workspaces[0], &plan),
    );
    // Three evidence events and the purpose event, on every desktop.
    assert_eq!(expected.1.len(), 4);
    for workspace in &devices.workspaces {
        assert_eq!(
            (
                updates(workspace, &plan),
                events(workspace, &plan),
                evidence_of(workspace, &plan)
            ),
            expected
        );
    }
    for device in 0..3 {
        let run = devices.sync(device);
        assert_eq!((run.uploaded, run.pending), (0, 0));
    }
}

#[test]
fn a_brief_edited_on_one_desktop_arrives_and_on_two_keeps_the_local_edit_for_review() {
    let mut devices = Devices::new(&NAMES);
    let plan = shared_plan(&mut devices);
    let update = devices.workspaces[0]
        .add_plan_update(&plan, "First draft", None, None, None)
        .unwrap();
    settle(&mut devices, [0, 1, 2]);
    let edit = |brief: &str| ActivityPatch {
        brief: Some(brief.into()),
        editing_agent: None,
    };

    devices.workspaces[0]
        .edit_plan_update(&plan, &update.id, edit("Edited on A"))
        .unwrap();
    settle(&mut devices, [0, 1, 2]);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.plan_update(&plan, &update.id).unwrap().brief,
            "Edited on A"
        );
    }

    devices.workspaces[0]
        .edit_plan_update(&plan, &update.id, edit("Second from A"))
        .unwrap();
    devices.workspaces[1]
        .edit_plan_update(&plan, &update.id, edit("Second from B"))
        .unwrap();
    devices.sync(0);
    let run = devices.sync(1);
    assert_eq!(run.conflicts, 1);
    assert_eq!(
        devices.workspaces[1]
            .plan_update(&plan, &update.id)
            .unwrap()
            .brief,
        "Second from B"
    );
    let conflicts = devices.workspaces[1].sync_conflicts().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].kind, SyncKind::Plan);
    assert_eq!(conflicts[0].fields[0].field, format!("{}:body", update.id));
    settle(&mut devices, [2, 0, 1]);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.plan_update(&plan, &update.id).unwrap().brief,
            "Second from B"
        );
        assert_eq!(updates(workspace, &plan).len(), 1);
    }
}

#[test]
fn files_linked_to_a_plan_on_one_desktop_appear_on_the_others_and_stay_retained() {
    let mut devices = Devices::new(&NAMES);
    let plan = shared_plan(&mut devices);
    let file = devices.workspaces[0]
        .import_attachment_bytes("request-1", "notes.txt", BYTES, |_, _| true)
        .unwrap();
    devices.workspaces[0]
        .set_plan_attachment(&plan, &file.id, true)
        .unwrap();
    settle(&mut devices, [0, 1, 2]);
    for workspace in &devices.workspaces[1..] {
        let linked = workspace.plan_attachments(&plan).unwrap();
        assert_eq!(linked.iter().map(|f| &f.id).collect::<Vec<_>>(), [&file.id]);
        assert_eq!(
            std::fs::read(workspace.attachment_open_path(&file.id).unwrap()).unwrap(),
            BYTES
        );
    }
    // Another desktop attaching a second file and this one detaching nothing: a set merge.
    let second = devices.workspaces[1]
        .import_attachment_bytes("request-2", "more.txt", b"more", |_, _| true)
        .unwrap();
    devices.workspaces[1]
        .set_plan_attachment(&plan, &second.id, true)
        .unwrap();
    settle(&mut devices, [1, 2, 0]);
    for workspace in &devices.workspaces {
        assert_eq!(workspace.plan_attachments(&plan).unwrap().len(), 2);
    }
}

#[test]
fn plan_files_are_written_in_format_10_and_others_keep_their_format() {
    let mut devices = Devices::new(&NAMES);
    let plan = devices.workspaces[0].create_plan("Plain").unwrap().id;
    let a = &mut devices.workspaces[0];
    let plain = a.export_sync_record(SyncKind::Plan, &plan).unwrap();
    assert!(plain.to_markdown().contains("format: 1\n"));

    let update = a
        .add_plan_update(&plan, "Done", None, Some("Details"), None)
        .unwrap();
    let with_records = a.export_sync_record(SyncKind::Plan, &plan).unwrap();
    let text = with_records.to_markdown();
    assert!(text.contains("format: 10\n"), "{text}");
    assert!(text.contains("<!-- ticketd:activity -->"));
    assert_eq!(
        SyncRecord::parse(&text).unwrap().parts.len(),
        with_records.parts.len()
    );
    assert!(
        with_records
            .parts
            .iter()
            .any(|part| part.kind == SyncPartKind::Activity)
    );
    let details = update.supporting_document_id.unwrap();
    let document = a.export_sync_record(SyncKind::Document, &details).unwrap();
    assert!(document.to_markdown().contains("format: 10\n"));
    assert!(document.to_markdown().contains("origin_plan_update:"));

    // A reader that stops at format 9 does not know the Plan fields: they are rejected there.
    let attached = "---\nkind: plan\nformat: 9\nid: 7f33311b-1b2b-4f9a-bf08-6d61634da325\nname: \"P\"\nattachments:\n  - \"7f33311b-1b2b-4f9a-bf08-6d61634da326\"\n---\n";
    assert!(SyncRecord::parse(attached).is_err());
    assert!(SyncRecord::parse(&attached.replace("format: 9", "format: 10")).is_ok());
    assert!(SyncRecord::parse(&attached.replace("format: 9", "format: 11")).is_err());
}

#[test]
fn a_plan_event_must_carry_what_its_kind_needs() {
    let file = |kind: &str, extra: &str| {
        format!(
            "---\nkind: plan\nformat: 10\nid: 7f33311b-1b2b-4f9a-bf08-6d61634da325\nname: \"P\"\n---\n<!-- ticketd:plan_event -->\n---\nid: 7f33311b-1b2b-4f9a-bf08-6d61634da330\nkind: {kind}\n{extra}occurred_at: \"2026-12-05T10:00:00.000Z\"\n---\n"
        )
    };
    assert!(SyncRecord::parse(&file("plan_purpose_changed", "")).is_ok());
    assert!(SyncRecord::parse(&file("plan_renamed", "from: \"A\"\nto: \"B\"\n")).is_ok());
    assert!(SyncRecord::parse(&file("plan_renamed", "from: \"A\"\n")).is_err());
    assert!(
        SyncRecord::parse(&file(
            "plan_archived_or_reactivated",
            "from: \"active\"\nto: \"archived\"\n"
        ))
        .is_ok()
    );
    assert!(SyncRecord::parse(&file("plan_archived_or_reactivated", "to: \"gone\"\n")).is_err());
    assert!(
        SyncRecord::parse(&file(
            "plan_evidence_changed",
            "evidence_kind: commit\nto: \"abc\"\n"
        ))
        .is_ok()
    );
    assert!(SyncRecord::parse(&file("plan_evidence_changed", "to: \"abc\"\n")).is_err());
    assert!(SyncRecord::parse(&file("mood", "")).is_err());
    // An event section is not a ticket's.
    let ticket_with_event = "---\nkind: ticket\nid: 7f33311b-1b2b-4f9a-bf08-6d61634da325\nref: T-AA1\ntitle: \"T\"\nstatus: Todo\n---\n<!-- ticketd:plan_event -->\n---\nid: 7f33311b-1b2b-4f9a-bf08-6d61634da330\nkind: plan_purpose_changed\noccurred_at: \"2026-12-05T10:00:00.000Z\"\n---\n";
    assert!(SyncRecord::parse(ticket_with_event).is_err());
}

#[test]
fn publication_and_pull_request_code_never_read_the_plan_tables() {
    for (name, text) in [
        (
            "source/publication.rs",
            include_str!("../src/source/publication.rs"),
        ),
        ("pull_requests.rs", include_str!("../src/pull_requests.rs")),
    ] {
        for table in [
            "plan_updates",
            "plan_evidence",
            "plan_events",
            "plan_attachments",
        ] {
            assert!(!text.contains(table), "{name} reads {table}");
        }
    }
}
