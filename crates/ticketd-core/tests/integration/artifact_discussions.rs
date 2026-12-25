//! Discussions on an Artifact: pinned to one exact version, member and place.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use std::{
    fs,
    path::{Path, PathBuf},
};

use ticketd_core::{
    AnchorState, Artifact, ArtifactCleanupStatus, ArtifactProtectionCode, ArtifactRevision,
    ArtifactSource, ArtifactType, DiscussionSource, FileLocator, NewArtifact, NewArtifactMember,
    Workspace,
};

use crate::support::sync_desks::Devices;

const REGION: FileLocator = FileLocator::ImageRegion {
    x: 1000,
    y: 2000,
    width: 500,
    height: 250,
};

fn path(directory: &Path, contents: &str) -> PathBuf {
    let folder = directory.join(contents);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("pay.png");
    fs::write(&path, contents).unwrap();
    path
}

fn written(directory: &Path, contents: &str) -> NewArtifactMember {
    NewArtifactMember {
        name: Some("pay.png".into()),
        role: "screen".into(),
        source: ArtifactSource::Path(path(directory, contents)),
    }
}

fn new_artifact(member: NewArtifactMember) -> NewArtifact {
    NewArtifact {
        title: "Checkout".into(),
        summary: None,
        artifact_type: ArtifactType::Image,
        members: vec![member],
        primary: None,
        agent: None,
        alternative_of: None,
        note: None,
    }
}

fn save(workspace: &mut Workspace, dir: &Path) -> Artifact {
    workspace
        .save_artifact(
            "save",
            new_artifact(written(dir, "first")),
        )
        .unwrap()
}

fn revise(workspace: &mut Workspace, dir: &Path, artifact: &Artifact) -> Artifact {
    workspace
        .revise_artifact(
            "revise",
            &artifact.id,
            ArtifactRevision {
                expected_version_id: artifact.version.id.clone(),
                members: vec![written(dir, "second")],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap()
        .artifact
}

fn desk() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn a_pin_stays_on_its_version_after_a_revision() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());
    let started = workspace
        .start_artifact_discussion(&v1.id, &v1.version.id, "pay.png", &REGION, "Here", None)
        .unwrap();

    revise(&mut workspace, dir.path(), &v1);

    let shown = workspace.discussion(&started.id, 50, 0).unwrap().discussion;
    assert_eq!(shown.anchor_state, AnchorState::Attached { occurrence: 0 });
    let file = shown.file.unwrap();
    assert_eq!(file.version_number, Some(1));
    assert_eq!(file.pinned.locator, REGION);
    assert_eq!(file.pinned.artifact.unwrap().version_id, v1.version.id);
}

#[test]
fn a_persons_region_on_a_kept_file_stays_on_the_contents_reviewed() {
    let (dir, mut workspace) = desk();
    // The desktop writes as the person, never as an Agent.
    workspace.act_as_local_person().unwrap();
    let file = workspace
        .import_attachment("import", path(dir.path(), "first"), None)
        .unwrap();
    let artifact = workspace
        .save_artifact(
            "save",
            new_artifact(NewArtifactMember {
                name: Some("pay.png".into()),
                role: "screen".into(),
                source: ArtifactSource::File {
                    id: file.id.clone(),
                    revision: None,
                },
            }),
        )
        .unwrap();
    workspace
        .update_attachment_content(&file.id, &path(dir.path(), "replaced"), Some("lead"))
        .unwrap();

    let started = workspace
        .start_artifact_discussion(
            &artifact.id,
            &artifact.version.id,
            "pay.png",
            &REGION,
            "Here",
            None,
        )
        .unwrap();

    assert_eq!(started.anchor_state, AnchorState::Attached { occurrence: 0 });
    assert_eq!(started.first_entry.unwrap().editing_agent, None);
    assert_eq!(
        started.file.unwrap().pinned.payload_id.as_deref(),
        Some(artifact.version.members[0].payload_id.as_str())
    );
}

#[test]
fn relocating_keeps_the_original_pin() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());
    let started = workspace
        .start_artifact_discussion(&v1.id, &v1.version.id, "pay.png", &REGION, "Here", None)
        .unwrap();
    let v2 = revise(&mut workspace, dir.path(), &v1);

    let moved = workspace
        .relocate_artifact_discussion(&started.id, &v2.version.id, "pay.png", &FileLocator::Whole)
        .unwrap()
        .file
        .unwrap();

    assert_eq!(moved.pinned.artifact.unwrap().version_id, v2.version.id);
    assert_eq!(moved.original.artifact.unwrap().version_id, v1.version.id);
    assert_eq!(moved.original.locator, REGION);
}

#[test]
fn a_place_in_a_member_the_version_does_not_have_is_refused() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());

    let refused = workspace.start_artifact_discussion(
        &v1.id,
        &v1.version.id,
        "other.png",
        &FileLocator::Whole,
        "Here",
        None,
    );

    assert!(refused.is_err());
}

#[test]
fn cleanup_keeps_a_discussed_version_even_after_it_is_resolved() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());
    let started = workspace
        .start_artifact_discussion(&v1.id, &v1.version.id, "pay.png", &REGION, "Here", None)
        .unwrap();
    workspace
        .set_discussion_resolved(&started.id, true)
        .unwrap();
    revise(&mut workspace, dir.path(), &v1);

    let survey = workspace.artifact_cleanup(&v1.id).unwrap();

    let first = survey
        .versions
        .iter()
        .find(|version| version.version_id == v1.version.id)
        .unwrap();
    assert_eq!(first.status, ArtifactCleanupStatus::Protected);
    assert_eq!(first.reasons[0].code, ArtifactProtectionCode::Discussed);
}

#[test]
fn a_discussion_reaches_another_desktop_with_its_version_and_place() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = devices.desks.directory.path().to_owned();
    let v1 = save(&mut devices.workspaces[0], &dir);
    let started = devices.workspaces[0]
        .start_artifact_discussion(&v1.id, &v1.version.id, "pay.png", &REGION, "Here", None)
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let other = &devices.workspaces[1];
    let page = other
        .discussions(&DiscussionSource::artifact(&v1.id), true, 50, 0)
        .unwrap();

    assert_eq!(page.discussions[0].id, started.id);
    let file = page.discussions[0].file.as_ref().unwrap();
    assert_eq!(file.pinned, started.file.as_ref().unwrap().pinned);
    assert_eq!(other.sync_notices().unwrap(), []);
}
