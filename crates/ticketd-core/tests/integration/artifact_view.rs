#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, path::PathBuf};

use ticketd_core::{
    Artifact, ArtifactSaveStatus, ArtifactSource, ArtifactType, NewArtifact, NewArtifactMember,
    Workspace,
};

fn file(dir: &tempfile::TempDir, name: &str, contents: &str) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, contents).unwrap();
    path
}

fn saved() -> (tempfile::TempDir, Workspace, Artifact) {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let members = [
        ("primary", "index.html", "<p>one</p>"),
        ("Image", "coast.png", "pixels"),
    ]
    .map(|(role, name, contents)| NewArtifactMember {
        name: None,
        role: role.into(),
        source: ArtifactSource::Path(file(&dir, name, contents)),
    });
    let artifact = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout flow".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: members.into(),
                primary: Some("index.html".into()),
                agent: Some("Designer".into()),
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    (dir, workspace, artifact)
}

#[test]
fn a_view_names_the_target_that_opens_each_exact_file() {
    let (_dir, workspace, artifact) = saved();
    let view = workspace.artifact_view(&artifact.id, None).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();

    assert_eq!(view.number, 1);
    assert_eq!(view.created_by.as_deref(), Some("Designer"));
    assert_eq!(view.files.len(), 2);
    for file in view.files {
        assert_eq!(file.missing, None);
        let preview = workspace
            .attachment_preview(&identity, &file.target.unwrap())
            .unwrap();
        assert_eq!(preview.attachment.locator, file.locator);
    }
}

#[test]
fn a_new_version_replaces_only_the_primary_file() {
    let (dir, mut workspace, artifact) = saved();
    let save = workspace
        .replace_artifact_primary(
            "next",
            &artifact.id,
            &artifact.version.id,
            ArtifactSource::Path(file(&dir, "checkout-v4.html", "<p>two</p>")),
            None,
        )
        .unwrap();

    assert_eq!(save.status, ArtifactSaveStatus::Saved);
    let view = workspace.artifact_view(&artifact.id, None).unwrap();
    assert_eq!(view.number, 2);
    let filenames: Vec<_> = view.files.iter().map(|f| f.filename.as_str()).collect();
    assert_eq!(filenames, ["checkout-v4.html", "coast.png"]);
    assert_eq!(view.files[0].name, "index.html");
    assert!(view.files[0].primary);
}

#[test]
fn save_options_suggest_a_type_from_the_filename() {
    assert_eq!(ArtifactType::suggest("demo.mp4"), ArtifactType::Video);
    assert_eq!(ArtifactType::suggest("notes.bin"), ArtifactType::File);
}
