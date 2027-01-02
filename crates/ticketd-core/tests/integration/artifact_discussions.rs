//! Discussions on an Artifact: pinned to one exact version, member and place.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use std::{
    fs,
    path::{Path, PathBuf},
};

use ticketd_core::{
    AnchorState, Artifact, ArtifactCleanupStatus, ArtifactProtectionCode, ArtifactRevision,
    ArtifactSource, ArtifactType, DiscussionSource, FileLocator, NewArtifact, NewArtifactMember,
    SyncKind, Workspace,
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
        .save_artifact("save", new_artifact(written(dir, "first")))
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

    assert_eq!(
        started.anchor_state,
        AnchorState::Attached { occurrence: 0 }
    );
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
    // A ticketd that reads only the first discussions, format 16, leaves this file alone.
    let file = devices.workspaces[0]
        .export_sync_record(SyncKind::Discussion, &started.id)
        .unwrap()
        .to_markdown();
    assert!(
        file.starts_with("---\nkind: discussion\nformat: 18\n"),
        "{file}"
    );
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

fn member(directory: &Path, name: &str, contents: &str) -> NewArtifactMember {
    let folder = directory.join(format!("{name}-{contents}"));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: Some(name.into()),
        role: "screen".into(),
        source: ArtifactSource::Path(path),
    }
}

fn saved(
    workspace: &mut Workspace,
    dir: &Path,
    name: &str,
    artifact_type: ArtifactType,
) -> (Artifact, Artifact) {
    let mut first = new_artifact(member(dir, name, "first"));
    first.artifact_type = artifact_type;
    let v1 = workspace.save_artifact("save", first).unwrap();
    let v2 = workspace
        .revise_artifact(
            "revise",
            &v1.id,
            ArtifactRevision {
                expected_version_id: v1.version.id.clone(),
                members: vec![member(dir, name, "second")],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap()
        .artifact;
    (v1, v2)
}

fn pay() -> FileLocator {
    FileLocator::Design {
        screen: "payment".into(),
        state: None,
        flow: Some("checkout".into()),
        step: Some(2),
        title: "Payment".into(),
        selector: Some("#app > button:nth-of-type(1)".into()),
        words: "Pay $54.00".into(),
        control: true,
        x: 8000,
        y: 9200,
        width: 0,
        height: 0,
        wish: None,
    }
}

fn places() -> [(&'static str, ArtifactType, FileLocator); 4] {
    [
        ("index.html", ArtifactType::Design, pay()),
        (
            "review.pptx",
            ArtifactType::Presentation,
            FileLocator::Slide {
                number: 2,
                id: 257,
                title: "A steady coast".into(),
            },
        ),
        (
            "totals.xlsx",
            ArtifactType::Spreadsheet,
            FileLocator::Cells {
                sheet_id: Some(1),
                sheet: "Orders".into(),
                range: "D3".into(),
            },
        ),
        (
            "totals.csv",
            ArtifactType::Spreadsheet,
            FileLocator::Cells {
                sheet_id: None,
                sheet: "totals".into(),
                range: "D2:D4".into(),
            },
        ),
    ]
}

/// A new version never takes a pin along, whatever it changed there; only the person's
/// relocation moves it, and the first place stays.
#[test]
fn a_design_slide_or_cell_pin_stays_until_the_person_moves_it() {
    for (name, artifact_type, place) in places() {
        let (dir, mut workspace) = desk();
        let (v1, v2) = saved(&mut workspace, dir.path(), name, artifact_type);
        let started = workspace
            .start_artifact_discussion(&v1.id, &v1.version.id, name, &place, "Here", None)
            .unwrap();
        let file = started.file.unwrap();
        assert_eq!(file.version_number, Some(1), "{name}");
        assert_eq!(file.pinned.locator, place);

        let moved = workspace
            .relocate_artifact_discussion(&started.id, &v2.version.id, name, &FileLocator::Whole)
            .unwrap()
            .file
            .unwrap();
        assert_eq!(moved.original.locator, place);
        assert_eq!(moved.original.artifact.unwrap().version_id, v1.version.id);
    }
}

#[test]
fn a_place_that_does_not_fit_the_file_is_refused() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());

    for (_, _, place) in places() {
        let refused = workspace.start_artifact_discussion(
            &v1.id,
            &v1.version.id,
            "pay.png",
            &place,
            "Here",
            None,
        );
        assert!(refused.is_err(), "{place:?}");
    }
}

#[test]
fn every_exact_place_reads_the_same_on_a_second_desktop() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let dir = tempfile::tempdir().unwrap();
    let mut ids = Vec::new();
    for (name, artifact_type, place) in places() {
        let ws = &mut devices.workspaces[0];
        let mut artifact = new_artifact(member(dir.path(), name, "first"));
        artifact.artifact_type = artifact_type;
        let v1 = ws.save_artifact(name, artifact).unwrap();
        let id = ws
            .start_artifact_discussion(&v1.id, &v1.version.id, name, &place, "Here", None)
            .unwrap()
            .id;
        ids.push((id, place));
    }
    devices.sync(0);
    devices.sync(1);

    for (id, place) in ids {
        let shown = devices.workspaces[1].discussion(&id, 50, 0).unwrap();
        assert_eq!(shown.discussion.file.unwrap().pinned.locator, place);
    }
}

#[test]
fn feedback_on_two_versions_and_a_second_artifact_keeps_each_pin() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());
    let first = workspace
        .start_artifact_discussion(&v1.id, &v1.version.id, "pay.png", &REGION, "Old", None)
        .unwrap();
    let v2 = revise(&mut workspace, dir.path(), &v1);
    let second = workspace
        .start_artifact_discussion(&v1.id, &v2.version.id, "pay.png", &REGION, "New", None)
        .unwrap();
    let other = workspace
        .save_artifact("other", new_artifact(written(dir.path(), "coast")))
        .unwrap();
    let third = workspace
        .start_artifact_discussion(
            &other.id,
            &other.version.id,
            "pay.png",
            &FileLocator::Whole,
            "Print",
            Some("Designer"),
        )
        .unwrap();

    let found = workspace.artifact_feedback(&first.id).unwrap();

    let pins: Vec<_> = found
        .iter()
        .map(|each| {
            (
                each.discussion_id.as_deref().unwrap(),
                each.version_id.as_str(),
            )
        })
        .collect();
    assert_eq!(
        pins,
        [
            (first.id.as_str(), v1.version.id.as_str()),
            (second.id.as_str(), v2.version.id.as_str()),
            (third.id.as_str(), other.version.id.as_str()),
        ]
    );
    assert!(
        found[0]
            .link
            .ends_with(&format!("{}~{}", v1.id, v1.version.id))
    );
    assert_eq!(found[2].comments[0].agent.as_deref(), Some("Designer"));
    assert_eq!(found[2].comments[0].body, "Print");

    let found = workspace
        .artifact_version_feedback(&v1.id, &v1.version.id)
        .unwrap();

    assert_eq!(found[0].discussion_id, None);
    assert_eq!(found[0].version_id, v1.version.id);
    assert!(found[0].comments.is_empty());
    assert!(
        found[0]
            .link
            .ends_with(&format!("{}~{}", v1.id, v1.version.id))
    );
    let related: Vec<_> = found[1..]
        .iter()
        .map(|each| each.discussion_id.as_deref())
        .collect();
    assert_eq!(related.len(), 3);
    assert_eq!(related[2], Some(third.id.as_str()));
}

#[test]
fn a_file_that_cannot_be_opened_gives_its_comments_and_no_place_in_it() {
    let (dir, mut workspace) = desk();
    let v1 = save(&mut workspace, dir.path());
    let started = workspace
        .start_artifact_discussion(&v1.id, &v1.version.id, "pay.png", &REGION, "Here", None)
        .unwrap();
    fs::remove_dir_all(dir.path().join("workspace.sqlite3.attachments")).unwrap();

    let found = workspace.artifact_feedback(&started.id).unwrap();

    assert!(!found[0].available);
    assert_eq!(found[0].locator, None);
    assert_eq!(found[0].comments[0].body, "Here");
}
