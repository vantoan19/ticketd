#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, path::PathBuf};

use ticketd_core::{
    Artifact, ArtifactOwner, ArtifactPin, ArtifactSaveStatus, ArtifactSource, ArtifactType,
    NewArtifact, NewArtifactMember, Workspace,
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

#[test]
fn a_view_lists_current_and_pinned_links_apart() {
    let (_dir, mut workspace, artifact) = saved();
    let ticket = workspace.create_ticket("Checkout").unwrap().reference;
    let owner = ArtifactOwner::Ticket(ticket.clone());
    for pin in [ArtifactPin::Default, ArtifactPin::Current] {
        workspace
            .link_artifact(&artifact.id, &owner, &pin, None)
            .unwrap();
    }

    let links = workspace.artifact_view(&artifact.id, None).unwrap().links;
    let pins: Vec<_> = links
        .iter()
        .map(|link| {
            (
                link.record.as_str(),
                link.pinned.as_ref().map(|pin| pin.number),
                link.removable,
            )
        })
        .collect();

    assert_eq!(links.len(), 2);
    assert!(pins.contains(&(ticket.as_str(), None, true)));
    assert!(pins.contains(&(ticket.as_str(), Some(1), true)));
}

#[test]
fn a_primary_of_another_format_takes_its_own_filename() {
    let (dir, mut workspace, artifact) = saved();
    workspace
        .replace_artifact_primary(
            "next",
            &artifact.id,
            &artifact.version.id,
            ArtifactSource::Path(file(&dir, "Coast.PNG", "other pixels")),
            None,
        )
        .unwrap();

    let view = workspace.artifact_view(&artifact.id, None).unwrap();
    let names: Vec<_> = view
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.primary))
        .collect();
    // `coast.png` is already a member, whatever its case.
    assert_eq!(names, [("Coast (2).PNG", true), ("coast.png", false)]);
}

#[test]
fn a_note_without_a_title_is_listed_by_its_heading_or_first_words() {
    let (_dir, mut workspace, artifact) = saved();
    let notes = [
        ("# Retry rules\n\nOnce a day.", "Retry rules"),
        (
            "Ask about declined cards\n\nLater.",
            "Ask about declined cards",
        ),
    ];
    for (body, words) in notes {
        let note = workspace.create_document(None, body).unwrap().id;
        let owner = ArtifactOwner::Document(note.clone());
        for pin in [ArtifactPin::Default, ArtifactPin::Current] {
            workspace
                .link_artifact(&artifact.id, &owner, &pin, None)
                .unwrap();
        }

        let links = workspace.artifact_view(&artifact.id, None).unwrap().links;
        let shown: Vec<_> = links
            .iter()
            .filter(|link| link.record == note)
            .map(|link| (link.label.as_str(), link.pinned.is_some()))
            .collect();
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(shown.contains(&(words, false)) && shown.contains(&(words, true)));
        let read = workspace.show_document(&note).unwrap();
        assert_eq!((read.title.as_deref(), read.body.as_str()), (None, body));
    }
}
