//! Releasing historical Artifact versions: what is protected and why, what stays
//! readable through ordinary expiry, and a release reaching other desktops.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use std::{fs, path::Path};

use chrono::{Duration, Utc};
use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteOp};
use ticketd_core::{
    Artifact, ArtifactCleanupStatus, ArtifactOwner, ArtifactPin, ArtifactReleaseStatus,
    ArtifactRevision, ArtifactSource, ArtifactTarget, ArtifactType, NewArtifact, NewArtifactMember,
    Workspace,
};

use crate::support::sync_desks::Devices;

fn written(directory: &Path, name: &str, contents: &str) -> NewArtifactMember {
    let folder = directory.join(contents);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: Some(name.into()),
        role: "screen".into(),
        source: ArtifactSource::Path(path),
    }
}

fn kept(name: &str) -> NewArtifactMember {
    NewArtifactMember {
        name: Some(name.into()),
        role: "screen".into(),
        source: ArtifactSource::Member(name.into()),
    }
}

fn save(workspace: &mut Workspace, members: Vec<NewArtifactMember>) -> Artifact {
    let primary = members[0].name.clone();
    workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Card checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary,
                agent: Some("lead".into()),
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

fn revise(
    workspace: &mut Workspace,
    request: &str,
    id: &str,
    expected: &str,
    members: Vec<NewArtifactMember>,
) -> Artifact {
    workspace
        .revise_artifact(
            request,
            id,
            ArtifactRevision {
                expected_version_id: expected.into(),
                members,
                primary: None,
                agent: Some("lead".into()),
                note: None,
            },
        )
        .unwrap()
        .artifact
}

/// Every version with its status and reason codes.
fn plan(workspace: &Workspace, id: &str) -> Vec<(String, ArtifactCleanupStatus, Vec<String>)> {
    workspace
        .artifact_cleanup(id)
        .unwrap()
        .versions
        .into_iter()
        .map(|version| {
            let codes = version
                .reasons
                .iter()
                .map(|reason| reason.code.as_str().to_owned())
                .collect();
            (version.version_id, version.status, codes)
        })
        .collect()
}

fn codes(workspace: &Workspace, id: &str, version: &str) -> Vec<String> {
    plan(workspace, id)
        .into_iter()
        .find(|(found, ..)| found == version)
        .unwrap()
        .2
}

fn status(workspace: &Workspace, id: &str, version: &str) -> ArtifactCleanupStatus {
    plan(workspace, id)
        .into_iter()
        .find(|(found, ..)| found == version)
        .unwrap()
        .1
}

fn contents(workspace: &Workspace, id: &str, version: &str) -> Vec<String> {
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

fn expire_much_later(workspace: &Workspace) {
    let later = (Utc::now() + Duration::days(31)).to_rfc3339();
    workspace
        .expire_attachment_revisions(None, Some(&later))
        .unwrap();
}

struct Desk {
    directory: tempfile::TempDir,
    workspace: Workspace,
}

fn desk() -> Desk {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    Desk {
        directory,
        workspace,
    }
}

#[test]
fn every_protection_is_explained_and_a_protected_selection_releases_nothing() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let v1 = save(&mut workspace, vec![written(dir, "a.txt", "a1")]);
    let id = v1.id.clone();
    let next = |workspace: &mut Workspace, number: u32, after: &Artifact| {
        let contents = format!("a{number}");
        revise(
            workspace,
            &contents,
            &id,
            &after.version.id,
            vec![written(dir, "a.txt", &contents)],
        )
    };
    let v2 = next(&mut workspace, 2, &v1);
    let v3 = next(&mut workspace, 3, &v2);
    let v4 = next(&mut workspace, 4, &v3);
    let v5 = next(&mut workspace, 5, &v4);
    workspace
        .accept_artifact("accept", &id, &v2.version.id, None)
        .unwrap();
    let document = workspace.create_document(Some("Notes"), "Body").unwrap();
    workspace
        .link_artifact(
            &id,
            &ArtifactOwner::Document(document.id.clone()),
            &ArtifactPin::Version(v3.version.id.clone()),
            None,
        )
        .unwrap();

    let eligible = ArtifactCleanupStatus::Eligible;
    let protected = ArtifactCleanupStatus::Protected;
    let reasons = |codes: &[&str]| codes.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        plan(&workspace, &id),
        vec![
            (v1.version.id.clone(), eligible, reasons(&[])),
            (v2.version.id.clone(), protected, reasons(&["accepted"])),
            (v3.version.id.clone(), protected, reasons(&["pinned"])),
            (v4.version.id.clone(), eligible, reasons(&[])),
            (v5.version.id.clone(), protected, reasons(&["current"])),
        ]
    );
    let listed = workspace.artifact_cleanup(&id).unwrap();
    let pinned = &listed.versions[2].reasons[0].message;
    assert!(pinned.contains(&document.id), "{pinned}");

    // One protected version in the selection refuses the whole selection, with why.
    let refused = workspace
        .release_artifact_versions(
            "release-1",
            &id,
            &[v1.version.id.clone(), v3.version.id.clone()],
            None,
        )
        .unwrap();
    assert_eq!(refused.status, ArtifactReleaseStatus::Refused);
    assert_eq!(refused.released, Vec::<String>::new());
    assert_eq!(refused.refused.len(), 1);
    assert_eq!(refused.refused[0].version_id, v3.version.id);
    assert_eq!(status(&workspace, &id, &v1.version.id), eligible);
    assert!(
        workspace
            .release_artifact_versions("release-2", &id, &["nothing".into()], None)
            .is_err()
    );
    assert!(
        workspace
            .release_artifact_versions("release-3", &id, &[], None)
            .is_err()
    );
}

#[test]
fn a_released_version_keeps_its_identity_and_retained_ones_survive_expiry() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let v1 = save(&mut workspace, vec![written(dir, "a.txt", "a1")]);
    let id = v1.id.clone();
    let v2 = revise(
        &mut workspace,
        "2",
        &id,
        &v1.version.id,
        vec![written(dir, "a.txt", "a2")],
    );
    let v3 = revise(
        &mut workspace,
        "3",
        &id,
        &v2.version.id,
        vec![written(dir, "a.txt", "a3")],
    );
    workspace
        .accept_artifact("accept", &id, &v2.version.id, None)
        .unwrap();
    let file = v1.version.members[0].file_id.clone();
    assert!(!workspace.attachment_usage(&file).unwrap().eligible);

    let selection = [v1.version.id.clone()];
    let released = workspace
        .release_artifact_versions("release", &id, &selection, Some("lead"))
        .unwrap();
    assert_eq!(released.status, ArtifactReleaseStatus::Released);
    assert_eq!(released.released, selection);
    // A retry returns the same outcome.
    assert_eq!(
        workspace
            .release_artifact_versions("release", &id, &selection, Some("lead"))
            .unwrap(),
        released
    );
    assert_eq!(
        status(&workspace, &id, &v1.version.id),
        ArtifactCleanupStatus::Released
    );
    assert_eq!(workspace.artifact_history(&id).unwrap().len(), 3);
    let review = workspace
        .artifact_review(&id, Some(&v1.version.id))
        .unwrap();
    assert!(!review.complete);
    assert_eq!(review.released.unwrap().by, "lead");

    // Nothing can take up a released version again.
    let out = dir.join("out");
    for error in [
        workspace
            .export_artifact(&id, Some(&v1.version.id), &out)
            .unwrap_err(),
        workspace
            .accept_artifact("late", &id, &v1.version.id, None)
            .unwrap_err(),
        workspace
            .restore_artifact("back", &id, &v1.version.id, &v3.version.id, None)
            .unwrap_err(),
        workspace
            .artifact_uri(&id, &ArtifactPin::Version(v1.version.id.clone()))
            .unwrap_err(),
        workspace
            .export_artifact_members(&id, Some(&v1.version.id), &["a.txt".into()], &out)
            .unwrap_err(),
    ] {
        assert!(error.to_string().contains("released"), "{error}");
    }

    // The bytes stay until the File's own cleanup takes them; the hold is what went.
    assert!(workspace.attachment_usage(&file).unwrap().eligible);
    expire_much_later(&workspace);
    assert_eq!(contents(&workspace, &id, &v2.version.id), ["a2"]);
    assert_eq!(contents(&workspace, &id, &v3.version.id), ["a3"]);
    workspace.quarantine_attachment(&file).unwrap();
    workspace.purge_attachment(&file).unwrap();
    assert_eq!(contents(&workspace, &id, &v2.version.id), ["a2"]);

    // A backup of what remains restores.
    let backup = dir.join("after.ticketd-backup");
    workspace.backup(&backup).unwrap();
    let restored = dir.join("restored.sqlite3");
    drop(Workspace::open(&restored).unwrap());
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(restored).unwrap();
    assert_eq!(
        status(&restored, &id, &v1.version.id),
        ArtifactCleanupStatus::Released
    );
    assert_eq!(contents(&restored, &id, &v3.version.id), ["a3"]);
}

/// Release one version, expecting it to happen.
fn release(workspace: &mut Workspace, request: &str, id: &str, version: &str) {
    let outcome = workspace
        .release_artifact_versions(request, id, &[version.to_owned()], None)
        .unwrap();
    assert_eq!(
        outcome.status,
        ArtifactReleaseStatus::Released,
        "{:?}",
        outcome.refused
    );
}

fn purge(workspace: &mut Workspace, file: &str) {
    workspace.quarantine_attachment(file).unwrap();
    workspace.purge_attachment(file).unwrap();
}

/// v1 holds `a1` and `b1`; current v2 replaces `a` and keeps `b`.
fn sharing_one_member(workspace: &mut Workspace, dir: &Path) -> (Artifact, Artifact) {
    let v1 = save(
        workspace,
        vec![written(dir, "a.txt", "a1"), written(dir, "b.txt", "b1")],
    );
    let v2 = revise(
        workspace,
        "2",
        &v1.id,
        &v1.version.id,
        vec![written(dir, "a.txt", "a2"), kept("b.txt")],
    );
    (v1, v2)
}

#[test]
fn a_version_sharing_a_member_with_current_is_released_and_current_stays_whole() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let (v1, v2) = sharing_one_member(&mut workspace, dir);
    let id = v1.id.clone();
    let own = v1.version.members[0].file_id.clone();
    let shared = v1.version.members[1].file_id.clone();

    // Cleanup says what a release would leave and what it would give up.
    let before = workspace.artifact_cleanup(&id).unwrap().versions.remove(0);
    assert_eq!(before.status, ArtifactCleanupStatus::Eligible);
    assert_eq!(before.reclaimable, ["a.txt"]);
    assert_eq!(before.kept.len(), 1);
    assert_eq!(before.kept[0].member, "b.txt");
    assert!(
        before.kept[0].held_by[0].contains(&v2.version.id),
        "{before:?}"
    );

    release(&mut workspace, "release", &id, &v1.version.id);

    // Its shared bytes are still here; the version is released all the same.
    assert_eq!(
        status(&workspace, &id, &v1.version.id),
        ArtifactCleanupStatus::Released
    );
    let out = dir.join("out");
    for names in [vec![], vec!["b.txt".to_owned()]] {
        let error = workspace
            .export_artifact_members(&id, Some(&v1.version.id), &names, &out)
            .unwrap_err();
        assert!(error.to_string().contains("released"), "{error}");
    }
    assert!(workspace.attachment_usage(&own).unwrap().eligible);
    assert!(!workspace.attachment_usage(&shared).unwrap().eligible);

    expire_much_later(&workspace);
    purge(&mut workspace, &own);
    assert!(workspace.quarantine_attachment(&shared).is_err());
    assert_eq!(contents(&workspace, &id, &v2.version.id), ["a2", "b1"]);
}

#[test]
fn a_release_leaves_the_contents_another_artifact_holds() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let (v1, _) = sharing_one_member(&mut workspace, dir);
    let own = v1.version.members[0].file_id.clone();
    let other = workspace
        .save_artifact(
            "other",
            NewArtifact {
                title: "Poster".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("a.txt".into()),
                    role: "screen".into(),
                    source: ArtifactSource::File {
                        id: own.clone(),
                        revision: None,
                    },
                }],
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let uri = workspace
        .attachment_uri(&v1.version.members[1].file_id)
        .unwrap();
    let document = workspace
        .create_document(Some("Notes"), &format!("[b]({uri})"))
        .unwrap();

    // Another Artifact holds one member, a Document's link the other.
    let before = workspace
        .artifact_cleanup(&v1.id)
        .unwrap()
        .versions
        .remove(0);
    assert_eq!(before.reclaimable, Vec::<String>::new());
    assert!(before.kept[0].held_by[0].contains("'Poster'"), "{before:?}");
    let linked = format!("document body {}", document.id);
    assert!(before.kept[1].held_by.contains(&linked), "{before:?}");

    release(&mut workspace, "release", &v1.id, &v1.version.id);
    expire_much_later(&workspace);
    assert!(workspace.quarantine_attachment(&own).is_err());
    assert_eq!(contents(&workspace, &other.id, &other.version.id), ["a1"]);
}

#[test]
fn a_release_of_shared_contents_reaches_another_desktop() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let (v1, v2) = sharing_one_member(&mut devices.workspaces[0], &dir);
    let id = v1.id.clone();
    settle(&mut devices);

    release(&mut devices.workspaces[0], "release", &id, &v1.version.id);
    settle(&mut devices);

    let other = &mut devices.workspaces[1];
    assert_eq!(
        status(other, &id, &v1.version.id),
        ArtifactCleanupStatus::Released
    );
    let shared = &v1.version.members[1].file_id;
    assert!(!other.attachment_usage(shared).unwrap().eligible);
    assert!(
        other
            .attachment_usage(&v1.version.members[0].file_id)
            .unwrap()
            .eligible
    );
    expire_much_later(other);
    assert_eq!(contents(other, &id, &v2.version.id), ["a2", "b1"]);
}

#[test]
fn an_incomplete_version_can_be_released() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let v1 = save(&mut workspace, vec![written(dir, "a.txt", "a1")]);
    let id = v1.id.clone();
    revise(
        &mut workspace,
        "2",
        &id,
        &v1.version.id,
        vec![written(dir, "a.txt", "a2")],
    );
    let member = &v1.version.members[0];
    fs::remove_file(
        dir.join("workspace.sqlite3.attachments")
            .join(&member.file_id)
            .join("bytes")
            .join(&member.filename),
    )
    .unwrap();
    release(&mut workspace, "release", &id, &v1.version.id);
}

#[test]
fn a_pin_in_a_recoverable_draft_protects_its_version() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let v1 = save(&mut workspace, vec![written(dir, "a.txt", "a1")]);
    let id = v1.id.clone();
    revise(
        &mut workspace,
        "2",
        &id,
        &v1.version.id,
        vec![written(dir, "a.txt", "a2")],
    );
    let uri = workspace
        .artifact_uri(&id, &ArtifactPin::Version(v1.version.id.clone()))
        .unwrap();
    workspace
        .retain_draft(&ticketd_core::DraftRetention {
            owner: "draft:1".into(),
            kind: "draft".into(),
            revision: 0,
            payload: None,
            markdown: vec![format!("See [the first one]({uri})")],
        })
        .unwrap();
    assert_eq!(codes(&workspace, &id, &v1.version.id), ["draft"]);
}

fn settle(devices: &mut Devices) {
    for _ in 0..3 {
        for device in 0..devices.workspaces.len() {
            devices.sync(device);
        }
    }
}

#[test]
fn both_competing_versions_and_their_base_stay_protected_until_a_choice() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let v1 = save(
        &mut devices.workspaces[0],
        vec![written(&dir, "a.txt", "a1")],
    );
    let id = v1.id.clone();
    let v2 = revise(
        &mut devices.workspaces[0],
        "2",
        &id,
        &v1.version.id,
        vec![written(&dir, "a.txt", "a2")],
    );
    settle(&mut devices);
    let left = revise(
        &mut devices.workspaces[0],
        "left",
        &id,
        &v2.version.id,
        vec![written(&dir, "a.txt", "left")],
    );
    let right = revise(
        &mut devices.workspaces[1],
        "right",
        &id,
        &v2.version.id,
        vec![written(&dir, "a.txt", "right")],
    );
    settle(&mut devices);

    let workspace = &mut devices.workspaces[0];
    assert_eq!(codes(workspace, &id, &v2.version.id), ["shared_base"]);
    for version in [&left.version.id, &right.version.id] {
        assert_eq!(codes(workspace, &id, version), ["contender"]);
    }
    assert_eq!(
        status(workspace, &id, &v1.version.id),
        ArtifactCleanupStatus::Eligible
    );
    let refused = workspace
        .release_artifact_versions(
            "release",
            &id,
            &[
                v2.version.id.clone(),
                left.version.id.clone(),
                right.version.id.clone(),
            ],
            None,
        )
        .unwrap();
    assert_eq!(refused.status, ArtifactReleaseStatus::Refused);
    assert_eq!(refused.refused.len(), 3);
}

#[test]
fn a_desktop_that_has_not_heard_of_a_release_cannot_bring_the_version_back() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let v1 = save(
        &mut devices.workspaces[0],
        vec![written(&dir, "a.txt", "a1")],
    );
    let id = v1.id.clone();
    let v2 = revise(
        &mut devices.workspaces[0],
        "2",
        &id,
        &v1.version.id,
        vec![written(&dir, "a.txt", "a2")],
    );
    settle(&mut devices);

    devices.workspaces[0]
        .release_artifact_versions("release", &id, std::slice::from_ref(&v1.version.id), None)
        .unwrap();
    // B is stale: it still holds v1 as an ordinary version and edits the Artifact.
    assert_eq!(
        status(&devices.workspaces[1], &id, &v1.version.id),
        ArtifactCleanupStatus::Eligible
    );
    devices.workspaces[1]
        .edit_artifact(
            &id,
            ticketd_core::ArtifactEdit {
                title: Some("Renamed on B".into()),
                ..Default::default()
            },
        )
        .unwrap();
    settle(&mut devices);

    for workspace in &devices.workspaces {
        assert_eq!(
            status(workspace, &id, &v1.version.id),
            ArtifactCleanupStatus::Released
        );
        assert_eq!(workspace.artifact(&id, None).unwrap().title, "Renamed on B");
        assert_eq!(contents(workspace, &id, &v2.version.id), ["a2"]);
        assert_eq!(workspace.dirty_records().unwrap(), []);
        assert_eq!(workspace.sync_notices().unwrap(), []);
    }

    // A desktop that joins after the File was purged receives the history.
    let file = v1.version.members[0].file_id.clone();
    devices.workspaces[0].quarantine_attachment(&file).unwrap();
    devices.workspaces[0].purge_attachment(&file).unwrap();
    settle(&mut devices);
    let (mut late, _) = devices
        .desks
        .desk("Desk C")
        .sync_download_workspace(&devices.remote, &devices.folder)
        .unwrap();
    let synced = late.sync_now(&devices.remote).unwrap();
    assert_eq!(synced.recovery, None, "{:?}", synced.recovery_message);
    assert_eq!(late.sync_notices().unwrap(), []);
    assert_eq!(
        status(&late, &id, &v1.version.id),
        ArtifactCleanupStatus::Released
    );
    assert_eq!(contents(&late, &id, &v2.version.id), ["a2"]);
}

#[test]
fn a_pin_made_apart_from_the_release_holds_the_version_again() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let v1 = save(
        &mut devices.workspaces[0],
        vec![written(&dir, "a.txt", "a1")],
    );
    let id = v1.id.clone();
    revise(
        &mut devices.workspaces[0],
        "2",
        &id,
        &v1.version.id,
        vec![written(&dir, "a.txt", "a2")],
    );
    settle(&mut devices);

    devices.workspaces[0]
        .release_artifact_versions("release", &id, std::slice::from_ref(&v1.version.id), None)
        .unwrap();
    devices.workspaces[1]
        .accept_artifact("accept", &id, &v1.version.id, None)
        .unwrap();
    settle(&mut devices);

    for workspace in &devices.workspaces {
        assert_eq!(codes(workspace, &id, &v1.version.id), ["accepted"]);
        assert_eq!(contents(workspace, &id, &v1.version.id), ["a1"]);
    }
}

#[test]
fn a_link_to_a_released_version_says_it_was_released() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let v1 = save(&mut workspace, vec![written(dir, "a.txt", "a1")]);
    let id = v1.id.clone();
    revise(
        &mut workspace,
        "2",
        &id,
        &v1.version.id,
        vec![written(dir, "a.txt", "a2")],
    );
    let uri = workspace
        .artifact_uri(&id, &ArtifactPin::Version(v1.version.id.clone()))
        .unwrap();
    workspace
        .release_artifact_versions("release", &id, std::slice::from_ref(&v1.version.id), None)
        .unwrap();
    assert_eq!(
        workspace.resolve_artifact_uri(&uri).unwrap().target,
        ArtifactTarget::Released {
            version_id: v1.version.id.clone(),
            number: 1
        }
    );
}

#[test]
fn a_released_revision_expires_through_ordinary_file_history() {
    let Desk {
        directory,
        mut workspace,
    } = desk();
    let dir = directory.path();
    let notes = workspace
        .import_attachment_bytes("notes", "notes.txt", b"first notes", |_, _| true)
        .unwrap();
    let v1 = save(
        &mut workspace,
        vec![NewArtifactMember {
            name: Some("notes.txt".into()),
            role: "notes".into(),
            source: ArtifactSource::File {
                id: notes.id.clone(),
                revision: None,
            },
        }],
    );
    let id = v1.id.clone();
    let later = dir.join("notes.txt");
    fs::write(&later, "second notes").unwrap();
    workspace
        .update_attachment_content_at(&notes.id, &later, None, Utc::now() - Duration::days(31))
        .unwrap();
    revise(
        &mut workspace,
        "2",
        &id,
        &v1.version.id,
        vec![written(dir, "notes.txt", "n2")],
    );
    let revision = &v1.version.members[0].revision_id;
    let expired = |workspace: &Workspace| {
        workspace
            .attachment_history(&notes.id)
            .unwrap()
            .into_iter()
            .find(|found| found.id == *revision)
            .unwrap()
            .expired_at
            .is_some()
    };
    expire_much_later(&workspace);
    assert!(!expired(&workspace));

    workspace
        .release_artifact_versions("release", &id, std::slice::from_ref(&v1.version.id), None)
        .unwrap();
    expire_much_later(&workspace);
    assert!(expired(&workspace));
}

#[test]
fn a_release_purged_before_it_was_ever_synced_still_reaches_another_desktop() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let v1 = save(
        &mut devices.workspaces[0],
        vec![written(&dir, "a.txt", "a1")],
    );
    let id = v1.id.clone();
    let v2 = revise(
        &mut devices.workspaces[0],
        "2",
        &id,
        &v1.version.id,
        vec![written(&dir, "a.txt", "a2")],
    );
    devices.workspaces[0]
        .release_artifact_versions("release", &id, std::slice::from_ref(&v1.version.id), None)
        .unwrap();
    let file = v1.version.members[0].file_id.clone();
    devices.workspaces[0].quarantine_attachment(&file).unwrap();
    devices.workspaces[0].purge_attachment(&file).unwrap();
    settle(&mut devices);

    assert_eq!(devices.workspaces[1].sync_notices().unwrap(), []);
    let reader = &devices.workspaces[1];
    assert_eq!(contents(reader, &id, &v2.version.id), ["a2"]);
    assert_eq!(
        status(reader, &id, &v1.version.id),
        ArtifactCleanupStatus::Released
    );
}

#[test]
fn releasing_and_cleaning_up_removes_nothing_from_sync_storage() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let v1 = save(
        &mut devices.workspaces[0],
        vec![written(&dir, "a.txt", "a1")],
    );
    let id = v1.id.clone();
    revise(
        &mut devices.workspaces[0],
        "2",
        &id,
        &v1.version.id,
        vec![written(&dir, "a.txt", "a2")],
    );
    settle(&mut devices);
    let before = devices.remote.stored_versions(&devices.folder);
    let calls = devices.remote.calls().len();

    release(&mut devices.workspaces[0], "release", &id, &v1.version.id);
    // The release itself does not touch the storage.
    assert_eq!(devices.remote.calls().len(), calls);
    let file = v1.version.members[0].file_id.clone();
    purge(&mut devices.workspaces[0], &file);
    expire_much_later(&devices.workspaces[0]);
    settle(&mut devices);

    // The transport has no delete. A new operation has to be judged here.
    for call in &devices.remote.calls()[calls..] {
        match call {
            RemoteOp::Folders
            | RemoteOp::EnsureFolder
            | RemoteOp::List
            | RemoteOp::Download
            | RemoteOp::Write
            | RemoteOp::Revisions => {}
        }
    }
    let after = devices.remote.stored_versions(&devices.folder);
    let payload = RemoteKey::new(RemoteKind::Attachment, &v1.version.members[0].payload_id);
    assert!(before.contains_key(&payload));
    for (key, version) in &before {
        let kept = after.get(key);
        if key.kind == RemoteKind::Attachment {
            assert_eq!(kept, Some(version), "{key:?}");
        } else {
            assert!(kept.is_some(), "{key:?}");
        }
    }
}
