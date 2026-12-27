//! Offline saves of one Artifact on several desktops: every complete set survives, current
//! waits for a person, and the choice converges whatever order desktops sync in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use std::{collections::BTreeSet, fs, path::Path};

use ticketd_core::drive::DriveRemote;
use ticketd_core::s3::S3Remote;
use ticketd_core::sync::remote::*;
use ticketd_core::sync::{AttachmentDownload, S3Binding};
use ticketd_core::{
    Artifact, ArtifactEdit, ArtifactLookup, ArtifactLookupOutcome, ArtifactOwner, ArtifactPin,
    ArtifactRevision, ArtifactSaveStatus, ArtifactSource, ArtifactTarget, ArtifactType,
    NewArtifact, NewArtifactMember, TicketPatch, Workspace,
};

use crate::support::drive_sim::{DriveSim, Vault};
use crate::support::s3_sim;
use crate::support::s3_sim::{FakeCredentials, S3Sim};
use crate::support::sync_desks::Devices;

fn member(name: &str, source: ArtifactSource) -> NewArtifactMember {
    NewArtifactMember {
        name: Some(name.into()),
        role: name.split('.').next().unwrap().into(),
        source,
    }
}

fn written(directory: &Path, name: &str, contents: &str) -> NewArtifactMember {
    fs::create_dir_all(directory).unwrap();
    let path = directory.join(name);
    fs::write(&path, contents).unwrap();
    member(name, ArtifactSource::Path(path))
}

fn kept(name: &str) -> NewArtifactMember {
    member(name, ArtifactSource::Member(name.into()))
}

fn first(workspace: &mut Workspace, directory: &Path) -> Artifact {
    workspace
        .save_artifact(
            "v1",
            NewArtifact {
                title: "Card checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![
                    written(directory, "archive.zip", "archive A"),
                    written(directory, "cover.png", "cover 1"),
                ],
                primary: Some("cover.png".into()),
                agent: Some("lead".into()),
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

/// Save one changed member on top of `expected`, keeping the other.
fn revise(
    workspace: &mut Workspace,
    id: &str,
    expected: &str,
    directory: &Path,
    changed: (&str, &str),
    agent: &str,
) -> (ArtifactSaveStatus, Artifact) {
    let other = if changed.0 == "cover.png" {
        "archive.zip"
    } else {
        "cover.png"
    };
    let saved = workspace
        .revise_artifact(
            &format!("{agent}-{}", changed.1),
            id,
            ArtifactRevision {
                expected_version_id: expected.into(),
                members: vec![written(directory, changed.0, changed.1), kept(other)],
                primary: Some("cover.png".into()),
                agent: Some(agent.into()),
                note: None,
            },
        )
        .unwrap();
    (saved.status, saved.artifact)
}

fn contents(workspace: &Workspace, id: &str, version: &str) -> BTreeSet<String> {
    let out = tempfile::tempdir().unwrap();
    let folder = out.path().join("export");
    let artifact = workspace
        .export_artifact(id, Some(version), &folder)
        .unwrap();
    artifact
        .version
        .members
        .iter()
        .map(|member| fs::read_to_string(folder.join(&member.name)).unwrap())
        .collect()
}

fn set(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).into()).collect()
}

fn waiting(workspace: &Workspace, id: &str) -> Vec<String> {
    let artifact = workspace.artifact(id, None).unwrap();
    artifact
        .unresolved
        .map(|conflict| conflict.contenders.into_iter().map(|v| v.id).collect())
        .unwrap_or_default()
}

/// What `artifact find` offers for the Artifact: its outcome, the version to revise from
/// and the competing versions.
fn lookup(
    workspace: &Workspace,
    id: &str,
) -> (ArtifactLookupOutcome, Option<String>, BTreeSet<String>) {
    let found = workspace
        .find_artifact(&ArtifactLookup {
            targets: vec![id.to_owned()],
            ..Default::default()
        })
        .unwrap();
    let versions = found.candidates[0]
        .versions
        .iter()
        .map(|version| version.version_id.clone())
        .collect();
    (found.outcome, found.expected_version_id, versions)
}

fn history(workspace: &Workspace, id: &str) -> BTreeSet<String> {
    workspace
        .artifact_history(id)
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect()
}

/// Each reference of the ticket as its pin and what it reaches.
fn targets(workspace: &Workspace, owner: &ArtifactOwner) -> Vec<(Option<String>, ArtifactTarget)> {
    workspace
        .linked_artifacts(owner)
        .unwrap()
        .into_iter()
        .flat_map(|artifact| artifact.references)
        .map(|reference| (reference.pinned_version_id, reference.target))
        .collect()
}

/// A v2 both desktops hold, then a different v3 saved on each while offline.
fn two_v3s(
    a: &mut Workspace,
    b: &mut Workspace,
    directory: &Path,
    sync_a: &dyn Fn(&mut Workspace),
    sync_b: &dyn Fn(&mut Workspace),
) -> (String, String, String, String) {
    let v1 = first(a, &directory.join("a"));
    let (_, v2) = revise(
        a,
        &v1.id,
        &v1.version.id,
        &directory.join("a"),
        ("archive.zip", "archive B"),
        "lead",
    );
    sync_a(a);
    sync_b(b);
    let (status_a, a3) = revise(
        a,
        &v1.id,
        &v2.version.id,
        &directory.join("a3"),
        ("archive.zip", "archive C"),
        "agent-a",
    );
    let (status_b, b3) = revise(
        b,
        &v1.id,
        &v2.version.id,
        &directory.join("b3"),
        ("cover.png", "cover 2"),
        "agent-b",
    );
    assert_eq!(
        (status_a, status_b),
        (ArtifactSaveStatus::Saved, ArtifactSaveStatus::Saved)
    );
    assert_eq!((a3.version.number, b3.version.number), (3, 3));
    (v1.id, v2.version.id, a3.version.id, b3.version.id)
}

fn conflict_and_choice(
    remote_a: &dyn RemoteStorage,
    remote_b: &dyn RemoteStorage,
    connect: impl Fn(&mut Workspace),
    b_first: bool,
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
    let run = |workspace: &mut Workspace, remote: &dyn RemoteStorage| {
        let status = workspace.sync_now(remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
        assert_eq!(workspace.sync_notices().unwrap(), []);
    };
    let sync_a = |workspace: &mut Workspace| run(workspace, remote_a);
    let sync_b = |workspace: &mut Workspace| run(workspace, remote_b);
    let mut a = desk("Desk A");
    a.sync_upload_workspace(remote_a, "Artifacts").unwrap();
    sync_a(&mut a);
    let folder = remote_b.folders().unwrap().remove(0).id;
    let (mut b, _) = desk("Desk B")
        .sync_download_workspace(remote_b, &folder)
        .unwrap();

    let ticket = a.create_ticket("Checkout").unwrap().reference;
    let (id, v2, a3, b3) = two_v3s(&mut a, &mut b, directory.path(), &sync_a, &sync_b);
    let owner = ArtifactOwner::Ticket(ticket.clone());
    // One link follows current and one pins A's submission, both made where it was saved.
    let pinned = a
        .artifact_uri(&id, &ArtifactPin::Version(a3.clone()))
        .unwrap();
    a.link_artifact(&id, &owner, &ArtifactPin::Default, Some("agent-a"))
        .unwrap();
    a.change_ticket(
        &ticket,
        TicketPatch {
            body: Some(format!("[reviewed]({pinned})")),
            ..Default::default()
        },
    )
    .unwrap();
    if b_first {
        sync_b(&mut b);
        sync_a(&mut a);
        sync_b(&mut b);
    } else {
        sync_a(&mut a);
        sync_b(&mut b);
        sync_a(&mut a);
    }

    for workspace in [&a, &b] {
        let artifact = workspace.artifact(&id, None).unwrap();
        let conflict = artifact.unresolved.expect("current is unresolved");
        assert_eq!(conflict.base_version_id, v2);
        assert_eq!(artifact.version.id, v2);
        assert_eq!(
            conflict
                .contenders
                .iter()
                .map(|v| v.id.clone())
                .collect::<BTreeSet<_>>(),
            set(&[&a3, &b3])
        );
        // The two v3s are told apart by who saved them and where.
        let authors: BTreeSet<_> = conflict
            .contenders
            .iter()
            .map(|v| (v.origin.actor.clone(), v.origin.device_label.clone()))
            .collect();
        assert_eq!(authors.len(), 2, "{authors:?}");
        assert!(authors.iter().all(|(_, device)| device.is_some()));
        assert_eq!(
            contents(workspace, &id, &a3),
            set(&["archive C", "cover 1"])
        );
        assert_eq!(
            contents(workspace, &id, &b3),
            set(&["archive B", "cover 2"])
        );
        assert_eq!(
            contents(workspace, &id, &v2),
            set(&["archive B", "cover 1"])
        );
        assert_eq!(
            lookup(workspace, &id),
            (ArtifactLookupOutcome::Unresolved, None, set(&[&a3, &b3]))
        );
        let out = directory.path().join("unresolved");
        assert!(workspace.export_artifact(&id, None, &out).is_err());
        assert!(workspace.artifacts(10, 0).unwrap()[0].unresolved);
        let targets = targets(workspace, &owner);
        assert!(
            matches!(
                &targets[..],
                [(None, ArtifactTarget::Unresolved { candidates }), (Some(pin), ArtifactTarget::Version { version_id, .. })]
                    | [(Some(pin), ArtifactTarget::Version { version_id, .. }), (None, ArtifactTarget::Unresolved { candidates })]
                    if candidates.len() == 2 && pin == &a3 && version_id == &a3
            ),
            "{targets:?}"
        );
    }
    assert_eq!(waiting(&a, &id), waiting(&b, &id));

    let versions = history(&a, &id);
    let seen = waiting(&a, &id);
    let chosen = a
        .choose_artifact_version("choice", &id, &b3, &seen, None)
        .unwrap();
    assert_eq!(
        a.choose_artifact_version("choice", &id, &b3, &seen, None)
            .unwrap(),
        chosen
    );
    assert_eq!(chosen.current_version_id, b3);
    assert_eq!(chosen.unresolved, None);
    sync_a(&mut a);
    sync_b(&mut b);
    sync_a(&mut a);
    for workspace in [&a, &b] {
        let artifact = workspace.artifact(&id, None).unwrap();
        assert_eq!(artifact.current_version_id, b3);
        assert_eq!(artifact.unresolved, None);
        assert_eq!(history(workspace, &id), versions, "no version was added");
        assert_eq!(
            lookup(workspace, &id),
            (
                ArtifactLookupOutcome::Continue,
                Some(b3.clone()),
                BTreeSet::new()
            )
        );
        let resolved: BTreeSet<_> = targets(workspace, &owner)
            .into_iter()
            .map(|(pin, target)| match target {
                ArtifactTarget::Version { version_id, .. } => (pin, version_id),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            resolved,
            BTreeSet::from([(None, b3.clone()), (Some(a3.clone()), a3.clone())])
        );
        assert_eq!(
            contents(workspace, &id, &a3),
            set(&["archive C", "cover 1"])
        );
        assert_eq!(
            contents(workspace, &id, &b3),
            set(&["archive B", "cover 2"])
        );
    }
}

#[test]
fn competing_offline_saves_wait_for_a_choice_on_the_fake_storage_in_either_order() {
    for b_first in [false, true] {
        let remote = FakeRemote::new();
        conflict_and_choice(
            &remote,
            &remote.clone(),
            |workspace| {
                workspace
                    .sync_connect("connection-1", "person@example.com")
                    .unwrap();
            },
            b_first,
        );
    }
}

#[test]
fn competing_offline_saves_wait_for_a_choice_through_drive() {
    let sim = DriveSim::default();
    let connection = uuid::Uuid::new_v4().to_string();
    let a = DriveRemote::new(&connection, &Vault, &sim);
    let b = DriveRemote::new(&connection, &Vault, &sim);
    conflict_and_choice(
        &a,
        &b,
        |workspace| {
            workspace
                .sync_connect(&connection, "test@example.com")
                .unwrap();
        },
        false,
    );
}

#[test]
fn competing_offline_saves_wait_for_a_choice_through_s3() {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let a = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let b = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let target = s3_sim::target();
    let binding = S3Binding {
        bucket: target.bucket().into(),
        prefix: "ticketd/".into(),
        profile: "test".into(),
        aws_cli_path: None,
        endpoint: Some(target.endpoint().unwrap_or_default().to_owned()),
    };
    conflict_and_choice(
        &a,
        &b,
        |workspace| {
            workspace
                .sync_connect_s3(&binding, "arn:aws:iam::123456789012:user/ticketd")
                .unwrap();
        },
        true,
    );
}

fn settle(devices: &mut Devices) {
    for _ in 0..3 {
        for device in 0..devices.workspaces.len() {
            devices.sync(device);
        }
    }
}

#[test]
fn an_unseen_contender_needs_a_fresh_choice() {
    let mut devices = Devices::new(&["Desk A", "Desk B", "Desk C"]);
    let directory = devices.desks.directory.path().to_owned();
    let v1 = first(&mut devices.workspaces[0], &directory.join("a"));
    settle(&mut devices);
    let id = v1.id.clone();
    let mut saved = Vec::new();
    for (device, agent) in [(0, "a"), (1, "b"), (2, "c")] {
        let (_, next) = revise(
            &mut devices.workspaces[device],
            &id,
            &v1.version.id,
            &directory.join(agent),
            ("archive.zip", agent),
            agent,
        );
        saved.push(next.version.id);
    }
    // C stays offline while A and B meet and choose.
    devices.sync(0);
    devices.sync(1);
    devices.sync(0);
    let seen = waiting(&devices.workspaces[0], &id);
    assert_eq!(seen.len(), 2);
    devices.workspaces[0]
        .choose_artifact_version("choice-1", &id, &saved[0], &seen, None)
        .unwrap();
    settle(&mut devices);

    for workspace in &devices.workspaces {
        assert_eq!(
            waiting(workspace, &id).into_iter().collect::<BTreeSet<_>>(),
            set(&[&saved[0], &saved[2]])
        );
    }
    let workspace = &mut devices.workspaces[1];
    let stale = workspace
        .choose_artifact_version("choice-2", &id, &saved[0], &seen, None)
        .unwrap_err()
        .to_string();
    assert!(stale.contains("review"), "{stale}");
    // A save while current is unresolved is kept and takes nothing.
    let (status, kept_save) = revise(
        workspace,
        &id,
        &saved[2],
        &directory.join("late"),
        ("cover.png", "late"),
        "late",
    );
    assert_eq!(status, ArtifactSaveStatus::Conflict);
    let seen = waiting(workspace, &id);
    workspace
        .choose_artifact_version("choice-3", &id, &saved[2], &seen, None)
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        let artifact = workspace.artifact(&id, None).unwrap();
        assert_eq!(artifact.unresolved, None);
        assert_eq!(artifact.current_version_id, saved[2]);
        assert!(history(workspace, &id).contains(&kept_save.version.id));
    }
}

#[test]
fn choices_that_disagree_stay_unresolved_everywhere_until_chosen_again() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let directory = devices.desks.directory.path().to_owned();
    let (id, a3, b3) = {
        let v1 = first(&mut devices.workspaces[0], &directory.join("a"));
        settle(&mut devices);
        let (_, a) = revise(
            &mut devices.workspaces[0],
            &v1.id,
            &v1.version.id,
            &directory.join("a2"),
            ("archive.zip", "from A"),
            "a",
        );
        let (_, b) = revise(
            &mut devices.workspaces[1],
            &v1.id,
            &v1.version.id,
            &directory.join("b2"),
            ("archive.zip", "from B"),
            "b",
        );
        settle(&mut devices);
        (v1.id, a.version.id, b.version.id)
    };
    for (device, chosen) in [(0, &a3), (1, &b3)] {
        let workspace = &mut devices.workspaces[device];
        let seen = waiting(workspace, &id);
        workspace
            .choose_artifact_version(&format!("pick-{device}"), &id, chosen, &seen, None)
            .unwrap();
    }
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(waiting(workspace, &id).len(), 2);
    }
    let seen = waiting(&devices.workspaces[1], &id);
    devices.workspaces[1]
        .choose_artifact_version("again", &id, &a3, &seen, None)
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(waiting(workspace, &id), Vec::<String>::new());
        assert_eq!(
            workspace.artifact(&id, None).unwrap().current_version_id,
            a3
        );
    }
}

#[test]
fn lineage_metadata_and_stale_saves_travel_without_making_conflicts() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let directory = devices.desks.directory.path().to_owned();
    let a = &mut devices.workspaces[0];
    let v1 = first(a, &directory.join("a"));
    let id = v1.id.clone();
    let (_, v2) = revise(
        a,
        &id,
        &v1.version.id,
        &directory.join("a2"),
        ("archive.zip", "two"),
        "a",
    );
    let (status, stale) = revise(
        a,
        &id,
        &v1.version.id,
        &directory.join("stale"),
        ("archive.zip", "stale"),
        "slow",
    );
    assert_eq!(status, ArtifactSaveStatus::Conflict);
    let restored = a
        .restore_artifact("restore", &id, &v1.version.id, &v2.version.id, Some("a"))
        .unwrap()
        .artifact;
    a.edit_artifact(
        &id,
        ArtifactEdit {
            title: Some("Checkout".into()),
            summary: Some("Card flow".into()),
            add_tags: vec!["payments".into(), "review".into()],
            remove_tags: Vec::new(),
        },
    )
    .unwrap();
    settle(&mut devices);
    assert_eq!(
        devices.workspaces[1].artifact(&id, None).unwrap(),
        devices.workspaces[0].artifact(&id, None).unwrap()
    );
    assert_eq!(
        devices.workspaces[1].artifact_history(&id).unwrap().len(),
        4
    );
    for workspace in &devices.workspaces {
        let artifact = workspace.artifact(&id, None).unwrap();
        assert_eq!(artifact.unresolved, None);
        assert_eq!(artifact.current_version_id, restored.version.id);
        assert_eq!(
            artifact.version.restored_from_id,
            Some(v1.version.id.clone())
        );
        let stale = workspace.artifact(&id, Some(&stale.version.id)).unwrap();
        assert_eq!(
            stale.version.starting_version_id,
            Some(v1.version.id.clone())
        );
    }
    // An explicit link travels, and so does its removal.
    let plan = devices.workspaces[0].create_plan("Launch").unwrap().id;
    let owner = ArtifactOwner::Plan(plan);
    devices.workspaces[0]
        .link_artifact(&id, &owner, &ArtifactPin::Default, Some("a"))
        .unwrap();
    settle(&mut devices);
    assert_eq!(
        devices.workspaces[1]
            .linked_artifacts(&owner)
            .unwrap()
            .len(),
        1
    );
    devices.workspaces[1]
        .unlink_artifact(&id, &owner, None)
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(workspace.linked_artifacts(&owner).unwrap(), []);
    }
    // A removed tag stays removed.
    devices.workspaces[1]
        .edit_artifact(
            &id,
            ArtifactEdit {
                remove_tags: vec!["review".into()],
                ..Default::default()
            },
        )
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.artifact(&id, None).unwrap().tags,
            ["payments".to_owned()]
        );
    }
}

#[test]
fn acceptances_travel_and_two_made_apart_under_one_name_are_both_kept() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let directory = devices.desks.directory.path().to_owned();
    let v1 = first(&mut devices.workspaces[0], &directory.join("a"));
    settle(&mut devices);
    let (id, version) = (v1.id.clone(), v1.version.id.clone());
    for (device, workspace) in devices.workspaces.iter_mut().enumerate() {
        workspace
            .accept_artifact(&format!("accept-{device}"), &id, &version, Some("Ari"))
            .unwrap();
    }
    settle(&mut devices);

    let accepted = |workspace: &Workspace| {
        workspace
            .artifact_review(&id, Some(&version))
            .unwrap()
            .acceptances
            .into_iter()
            .map(|accepted| (accepted.id, accepted.by))
            .collect::<BTreeSet<_>>()
    };
    let on_a = accepted(&devices.workspaces[0]);
    assert_eq!(on_a.len(), 2);
    assert!(on_a.iter().all(|(_, by)| by == "Ari"));
    assert_eq!(accepted(&devices.workspaces[1]), on_a);
}
