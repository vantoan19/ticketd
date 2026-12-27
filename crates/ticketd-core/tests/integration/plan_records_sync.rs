//! Plan updates, automatic events, Implementation evidence and direct files through Workspace
//! sync: round trips on the fake storage, Google Drive and S3, two desktops adding and editing
//! at once, and what is never sent anywhere else.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use ticketd_core::drive::DriveRemote;
use ticketd_core::s3::{S3Remote, S3Target};
use ticketd_core::sync::remote::*;
use ticketd_core::sync::{AttachmentDownload, S3Binding, SyncChoice, SyncResolution};
use ticketd_core::{
    ActivityPatch, Evidence, EvidenceInput, EvidenceKind, PlanEventChange, PlanFeedEntry, SyncKind,
    SyncPartKind, SyncRecord, Workspace,
};

use crate::support::drive_sim::{DriveSim, Vault};
use crate::support::s3_sim;
use crate::support::s3_sim::{FakeCredentials, S3Sim};
use crate::support::sync_desks::{BYTES, Devices};

const NAMES: [&str; 3] = ["Desk A", "Desk B", "Desk C"];

struct EvidenceOwner {
    kind: SyncKind,
    id: String,
    reference: String,
}

impl EvidenceOwner {
    fn create(workspace: &mut Workspace, kind: SyncKind) -> Self {
        let (id, reference) = if kind == SyncKind::Ticket {
            let ticket = workspace.create_ticket("Sync evidence").unwrap();
            (ticket.id, ticket.reference)
        } else {
            let plan = workspace.create_plan("Sync evidence").unwrap();
            (plan.id.clone(), plan.id)
        };
        Self {
            kind,
            id,
            reference,
        }
    }

    fn save(
        &self,
        workspace: &mut Workspace,
        kind: EvidenceKind,
        value: &str,
        agent: &str,
    ) -> Evidence {
        let input = EvidenceInput {
            kind,
            name: "Evidence".into(),
            value: value.into(),
            editing_agent: Some(agent.into()),
        };
        if self.kind == SyncKind::Ticket {
            workspace.add_evidence(&self.reference, input).unwrap()
        } else {
            workspace.add_plan_evidence(&self.id, input).unwrap()
        }
    }

    fn read(&self, workspace: &Workspace) -> Evidence {
        let mut items = if self.kind == SyncKind::Ticket {
            workspace.evidence(&self.reference, 10, 0).unwrap()
        } else {
            workspace.plan_evidence(&self.id, 10, 0).unwrap()
        };
        assert_eq!(items.len(), 1);
        items.remove(0)
    }

    fn edit(
        &self,
        workspace: &mut Workspace,
        item: &Evidence,
        kind: EvidenceKind,
        value: &str,
    ) -> Result<Evidence, ticketd_core::Error> {
        let input = EvidenceInput {
            kind,
            name: item.name.clone(),
            value: value.into(),
            editing_agent: item.editing_agent.clone(),
        };
        if self.kind == SyncKind::Ticket {
            workspace.edit_evidence(&self.reference, &item.id, input)
        } else {
            workspace.edit_plan_evidence(&self.id, &item.id, input)
        }
    }

    fn wire(&self, devices: &Devices) -> String {
        let kind = if self.kind == SyncKind::Ticket {
            RemoteKind::Ticket
        } else {
            RemoteKind::Plan
        };
        String::from_utf8(devices.desks.file(&RemoteKey::new(kind, &self.id)).1).unwrap()
    }
}

#[test]
fn evidence_sync_review_retains_the_displaced_save_for_both_choices_and_owners() {
    for (choice, chosen) in [
        (SyncChoice::Local, "left-save"),
        (SyncChoice::Remote, "right-save"),
        (SyncChoice::Edited("edited".into()), "edited"),
    ] {
        let mut devices = Devices::new(&["Left", "Right"]);
        let owners = [SyncKind::Ticket, SyncKind::Plan]
            .map(|kind| EvidenceOwner::create(&mut devices.workspaces[0], kind));
        let initial = owners.each_ref().map(|owner| {
            owner.save(
                &mut devices.workspaces[0],
                EvidenceKind::Commit,
                "original",
                "original-agent",
            )
        });
        devices.sync(0);
        devices.sync(1);
        let saves = owners.each_ref().map(|owner| {
            let left = owner.save(
                &mut devices.workspaces[0],
                EvidenceKind::Commit,
                "left-save",
                "left",
            );
            let right = owner.save(
                &mut devices.workspaces[1],
                EvidenceKind::Commit,
                "right-save",
                "right",
            );
            [left, right]
        });
        devices.sync(1);
        devices.sync(0);
        for owner in &owners {
            let ws = &mut devices.workspaces[0];
            let conflict = ws.sync_conflict(owner.kind, &owner.id).unwrap();
            let resolutions: Vec<_> = conflict
                .fields
                .iter()
                .map(|field| SyncResolution {
                    field: field.field.clone(),
                    choice: if field.field.ends_with(":value")
                        || !matches!(choice, SyncChoice::Edited(_))
                    {
                        choice.clone()
                    } else {
                        SyncChoice::Local
                    },
                    detected_at: field.detected_at.clone(),
                })
                .collect();
            assert!(
                resolutions
                    .iter()
                    .any(|field| field.field.ends_with(":value"))
            );
            ws.resolve_sync_conflict(owner.kind, &owner.id, &resolutions)
                .unwrap();
        }
        for device in [0, 1, 0, 1] {
            devices.sync(device);
        }
        for ((owner, original), saves) in owners.iter().zip(&initial).zip(&saves) {
            for ws in &devices.workspaces {
                let item = owner.read(ws);
                assert_eq!(item.id, original.id);
                assert_eq!(item.origin, original.origin);
                assert_eq!(item.value, chosen);
                for saved in saves.iter().filter(|saved| saved.value != chosen) {
                    assert!(
                        item.versions.iter().any(|v| v.value == saved.value
                            && v.editing_agent == saved.editing_agent
                            && v.updated_at == saved.updated_at),
                        "{:?}, {choice:?}: expected the original save {saved:?} in {:?}",
                        owner.kind,
                        item.versions
                    );
                }
                assert_eq!(
                    item.versions
                        .iter()
                        .filter(|v| v.value == "original")
                        .count(),
                    1
                );
            }
        }
        // Another ordinary save must preserve the reviewed value and the
        // exact earlier saves after the record travels back across sync.
        for owner in &owners {
            owner.save(
                &mut devices.workspaces[1],
                EvidenceKind::Commit,
                "next-save",
                "right",
            );
        }
        devices.sync(1);
        devices.sync(0);
        for (owner, saves) in owners.iter().zip(&saves) {
            let item = owner.read(&devices.workspaces[0]);
            assert_eq!(item.value, "next-save");
            assert!(item.versions.iter().any(|v| v.value == chosen));
            for saved in saves {
                assert!(
                    item.versions.iter().any(|v| v.value == saved.value
                        && v.editing_agent == saved.editing_agent
                        && v.updated_at == saved.updated_at),
                    "{:?}, {choice:?}: expected the original save {saved:?} in {:?}",
                    owner.kind,
                    item.versions
                );
            }
        }
    }
}

#[test]
fn evidence_sync_review_preserves_both_agents_who_saved_the_same_value() {
    let mut devices = Devices::new(&["Left", "Right"]);
    let owners = [SyncKind::Ticket, SyncKind::Plan]
        .map(|kind| EvidenceOwner::create(&mut devices.workspaces[0], kind));
    for owner in &owners {
        owner.save(
            &mut devices.workspaces[0],
            EvidenceKind::Commit,
            "original",
            "initial",
        );
    }
    devices.sync(0);
    devices.sync(1);
    let left_saves = owners.each_ref().map(|owner| {
        owner.save(
            &mut devices.workspaces[1],
            EvidenceKind::Commit,
            "shared save",
            "right",
        );
        owner.save(
            &mut devices.workspaces[0],
            EvidenceKind::Commit,
            "shared save",
            "left",
        )
    });
    devices.sync(1);
    devices.sync(0);
    for owner in &owners {
        let workspace = &mut devices.workspaces[0];
        let conflict = workspace.sync_conflict(owner.kind, &owner.id).unwrap();
        let [field] = conflict.fields.as_slice() else {
            panic!("expected an agent-only conflict, got {:?}", conflict.fields);
        };
        assert!(field.field.ends_with(":agent"));
        workspace
            .resolve_sync_conflict(
                owner.kind,
                &owner.id,
                &[SyncResolution {
                    field: field.field.clone(),
                    choice: SyncChoice::Remote,
                    detected_at: field.detected_at.clone(),
                }],
            )
            .unwrap();
    }
    for device in [0, 1, 0] {
        devices.sync(device);
    }
    for (owner, left) in owners.iter().zip(left_saves) {
        for workspace in &devices.workspaces {
            let item = owner.read(workspace);
            assert_eq!(item.value, "shared save");
            assert_eq!(item.editing_agent.as_deref(), Some("right"));
            assert!(
                item.versions
                    .iter()
                    .any(|version| version.value == left.value
                        && version.editing_agent == left.editing_agent
                        && version.updated_at == left.updated_at),
                "{:?}: expected the exact left save in {:?}",
                owner.kind,
                item.versions
            );
        }
    }
}

#[test]
fn evidence_sync_round_trips_a_corrected_pull_request_with_non_url_history() {
    const URL: &str = "https://github.com/example/repository/pull/7";
    const TEXT: &str = "verification was run locally";
    let mut devices = Devices::with_rollback_journal(&["Left", "Right"]);
    let owners = [SyncKind::Ticket, SyncKind::Plan]
        .map(|kind| EvidenceOwner::create(&mut devices.workspaces[0], kind));
    let initial = owners.each_ref().map(|owner| {
        owner.save(
            &mut devices.workspaces[0],
            EvidenceKind::Verification,
            URL,
            "installer",
        )
    });
    devices.sync(0);
    devices.sync(1);
    for (owner, item) in owners.iter().zip(initial) {
        let left = &mut devices.workspaces[0];
        assert!(matches!(
            owner.edit(left, &item, EvidenceKind::PullRequest, TEXT),
            Err(ticketd_core::Error::InvalidEvidence(_))
        ));
        owner
            .edit(left, &item, EvidenceKind::Verification, TEXT)
            .unwrap();
        owner
            .edit(
                &mut devices.workspaces[1],
                &item,
                EvidenceKind::PullRequest,
                URL,
            )
            .unwrap();
    }
    devices.sync(1);
    devices.sync(0);
    for owner in &owners {
        let left = &mut devices.workspaces[0];
        let merged = owner.read(left);
        assert_eq!(merged.kind, EvidenceKind::PullRequest);
        assert_eq!(merged.value, TEXT);
        owner
            .edit(left, &merged, EvidenceKind::PullRequest, URL)
            .unwrap();
    }
    assert_eq!(devices.sync(0).skipped, 0);
    assert_eq!(devices.sync(1).skipped, 0);
    let mut fresh = devices.desks.joined("Fresh", AttachmentDownload::Automatic);
    let downloaded = fresh.sync_now(&devices.remote).unwrap();
    assert_eq!(
        downloaded.recovery, None,
        "{:?}",
        downloaded.recovery_message
    );
    for owner in &owners {
        for workspace in [&devices.workspaces[1], &fresh] {
            let item = owner.read(workspace);
            assert_eq!(item.kind, EvidenceKind::PullRequest);
            assert_eq!(item.value, URL);
            assert!(item.versions.iter().any(|version| {
                version.kind == EvidenceKind::PullRequest && version.value == TEXT
            }));
        }
    }
}

#[test]
fn evidence_sync_retains_both_saves_when_disjoint_fields_merge() {
    let mut devices = Devices::new(&["Left", "Right"]);
    let owners = [SyncKind::Ticket, SyncKind::Plan]
        .map(|kind| EvidenceOwner::create(&mut devices.workspaces[0], kind));
    let initial = owners.each_ref().map(|owner| {
        owner.save(
            &mut devices.workspaces[0],
            EvidenceKind::Commit,
            "original",
            "original-agent",
        )
    });
    devices.sync(0);
    devices.sync(1);
    let saves: Vec<_> = owners
        .iter()
        .zip(&initial)
        .map(|(owner, original)| {
            let input = EvidenceInput {
                kind: EvidenceKind::Commit,
                name: "Renamed evidence".into(),
                value: "original".into(),
                editing_agent: original.editing_agent.clone(),
            };
            let left = &mut devices.workspaces[0];
            let renamed = if owner.kind == SyncKind::Ticket {
                left.edit_evidence(&owner.reference, &original.id, input)
            } else {
                left.edit_plan_evidence(&owner.id, &original.id, input)
            }
            .unwrap();
            let changed = owner.save(
                &mut devices.workspaces[1],
                EvidenceKind::Commit,
                "different value",
                "original-agent",
            );
            [renamed, changed]
        })
        .collect();
    for device in [1, 0, 1, 0] {
        devices.sync(device);
    }
    for (owner, saves) in owners.iter().zip(saves) {
        for workspace in &devices.workspaces {
            let item = owner.read(workspace);
            assert_eq!(item.name, "Renamed evidence");
            assert_eq!(item.value, "different value");
            for saved in &saves {
                assert!(
                    item.versions
                        .iter()
                        .any(|version| version.name == saved.name
                            && version.value == saved.value
                            && version.updated_at == saved.updated_at),
                    "{:?}: expected save {} = {} in {:?}",
                    owner.kind,
                    saved.name,
                    saved.value,
                    item.versions
                );
            }
        }
    }
}

#[test]
fn evidence_sync_archives_the_full_worktree_path_only_on_its_recording_device() {
    let mut devices = Devices::new(&["Left", "Right"]);
    let owners = [SyncKind::Ticket, SyncKind::Plan]
        .map(|kind| EvidenceOwner::create(&mut devices.workspaces[0], kind));
    let initial = owners.each_ref().map(|owner| {
        owner.save(
            &mut devices.workspaces[0],
            EvidenceKind::Worktree,
            "C:/private/first-checkout",
            "left",
        )
    });
    devices.sync(0);
    devices.sync(1);
    for owner in &owners {
        owner.save(
            &mut devices.workspaces[1],
            EvidenceKind::Worktree,
            "D:/private/second-checkout",
            "right",
        );
    }
    for device in [1, 0, 1, 0] {
        devices.sync(device);
    }
    for (owner, original) in owners.iter().zip(initial) {
        for (device, expected_value, expected_previous) in [
            (0, "second-checkout", "C:/private/first-checkout"),
            (1, "D:/private/second-checkout", "first-checkout"),
        ] {
            let item = owner.read(&devices.workspaces[device]);
            assert_eq!(item.id, original.id);
            assert_eq!(item.origin, original.origin);
            assert_eq!(item.value, expected_value);
            assert_eq!(item.versions.len(), 1);
            assert_eq!(
                item.versions[0].value, expected_previous,
                "{:?}",
                owner.kind
            );
            assert_eq!(item.versions[0].editing_agent.as_deref(), Some("left"));
        }
        assert!(
            !owner.wire(&devices).contains("private"),
            "{:?}",
            owner.kind
        );
    }
}

fn evidence(name: &str) -> EvidenceInput {
    EvidenceInput {
        kind: EvidenceKind::Verification,
        name: name.into(),
        value: "passed".into(),
        editing_agent: Some("agent".into()),
    }
}

#[test]
fn evidence_versions_sync_to_a_fresh_device_without_leaking_historical_worktree_paths() {
    let desks = crate::support::sync_desks::desks();
    let (mut writer, reference, _) = desks.uploaded("Writer");
    let ticket = writer.show_ticket(&reference).unwrap();
    let plan = writer.create_plan("Launch").unwrap().id;
    let input = |value: &str| EvidenceInput {
        kind: EvidenceKind::Worktree,
        value: value.into(),
        ..evidence("Checkout")
    };
    for value in [
        "C:/private/previous",
        "C:/private/second",
        "D:/local/current",
    ] {
        writer.add_evidence(&reference, input(value)).unwrap();
        writer.add_plan_evidence(&plan, input(value)).unwrap();
    }
    let sent = writer.sync_now(&desks.remote).unwrap();
    assert_eq!(sent.recovery, None, "{:?}", sent.recovery_message);
    for (kind, id) in [
        (SyncKind::Ticket, ticket.id.as_str()),
        (SyncKind::Plan, plan.as_str()),
    ] {
        let markdown = writer.export_sync_record(kind, id).unwrap().to_markdown();
        assert!(markdown.contains("format: 12\n"));
        assert!(!markdown.contains("private") && !markdown.contains("D:/local"));
        SyncRecord::parse(&markdown).unwrap_or_else(|error| panic!("{error}\n{markdown}"));
        assert!(SyncRecord::parse(&markdown.replace("format: 12", "format: 11")).is_err());
    }
    let mut reader = desks.joined("Reader", AttachmentDownload::Automatic);
    let read = reader.sync_now(&desks.remote).unwrap();
    assert_eq!(read.recovery, None, "{:?}", read.recovery_message);
    let on_ticket = reader.evidence(&reference, 10, 0).unwrap();
    let on_plan = reader.plan_evidence(&plan, 10, 0).unwrap();
    for rows in [on_ticket, on_plan] {
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, "current");
        assert_eq!(
            rows[0]
                .versions
                .iter()
                .map(|v| v.value.as_str())
                .collect::<Vec<_>>(),
            ["second", "previous"]
        );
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
    assert!(SyncRecord::parse(&attached.replace("format: 9", "format: 999")).is_err());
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
            include_str!("../../src/source/publication.rs"),
        ),
        (
            "pull_requests.rs",
            include_str!("../../src/pull_requests.rs"),
        ),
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
