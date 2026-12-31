#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use ticketd_core::{
    ARTIFACT_DESIGN_MEMBER, Artifact, ArtifactDesignStatus, ArtifactSource, ArtifactType,
    NewArtifact, NewArtifactMember, Workspace,
};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

fn save(
    workspace: &mut Workspace,
    folder: &Path,
    request: &str,
    files: &[(&str, &str)],
) -> Artifact {
    let members = files
        .iter()
        .map(|(name, contents)| {
            let path = folder.join(name);
            fs::write(&path, contents).unwrap();
            NewArtifactMember {
                name: None,
                role: "part".into(),
                source: ArtifactSource::Path(path),
            }
        })
        .collect();
    workspace
        .save_artifact(
            request,
            NewArtifact {
                title: "Checkout flow".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some(files[0].0.into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

const LIST: &str = r##"{
  "screens": [{"id": "payment", "title": "Payment", "size": {"width": 340, "height": 648},
               "file": "index.html", "hash": "#payment", "note": "ignored"}],
  "states": [{"id": "declined", "title": "Card declined", "screen": "payment", "hash": "declined"}],
  "flows": [{"id": "failed", "title": "Failed card", "steps": ["payment", "declined"]}],
  "extra": true
}"##;

#[test]
fn a_version_names_its_screens_states_and_flows() {
    let (dir, mut workspace) = workspace();
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>pay</p>"), (ARTIFACT_DESIGN_MEMBER, LIST)],
    );
    let ArtifactDesignStatus::Ready { design } =
        workspace.artifact_design(&saved.id, None).unwrap()
    else {
        panic!("the list should be usable");
    };
    assert_eq!(design.screens[0].destination.hash, "payment");
    assert_eq!(design.states[0].destination.file, "index.html");
    assert_eq!(design.flows[0].steps, ["payment", "declined"]);
    assert_eq!(workspace.artifact_design_problem(&saved), None);
}

#[test]
fn a_list_that_does_not_check_out_is_not_used_and_says_why() {
    let cases = [
        (LIST.replace("\"index.html\"", "\"pay.html\""), "not a page"),
        (
            LIST.replace("\"steps\": [\"payment\", ", "\"steps\": [\"bag\", "),
            "no screen or state",
        ),
        (
            LIST.replace("\"id\": \"declined\"", "\"id\": \"payment\""),
            "twice",
        ),
        (
            LIST.replace("\"screen\": \"payment\"", "\"screen\": \"bag\""),
            "not a screen",
        ),
        (LIST.replace("648", "12"), "size outside"),
        ("{".into(), "not a list"),
    ];
    let (dir, mut workspace) = workspace();
    for (index, (list, expected)) in cases.iter().enumerate() {
        let saved = save(
            &mut workspace,
            dir.path(),
            &format!("case-{index}"),
            &[("index.html", "<p>pay</p>"), (ARTIFACT_DESIGN_MEMBER, list)],
        );
        let problem = workspace.artifact_design_problem(&saved).unwrap();
        assert!(problem.contains(expected), "{problem}");
    }
}

#[test]
fn a_preview_serves_only_the_files_of_its_own_version() {
    let (dir, mut workspace) = workspace();
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>first</p>"), ("app.js", "let one")],
    );
    let other = save(
        &mut workspace,
        dir.path(),
        "two",
        &[("index.html", "<p>second</p>"), ("secret.js", "let two")],
    );
    assert_eq!(
        workspace.artifact_design(&saved.id, None).unwrap(),
        ArtifactDesignStatus::None
    );
    let (pages, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    assert_eq!(pages.default_entry, "index.html");
    assert_eq!(
        session.read(&workspace, "index.html").unwrap().bytes,
        b"<p>first</p>"
    );
    assert_eq!(
        session.read(&workspace, "app.js").unwrap().media_type,
        "text/javascript; charset=utf-8"
    );
    assert!(session.read(&workspace, "secret.js").is_err());
    // Another Artifact's version ID does not open through this one.
    assert!(
        workspace
            .open_artifact_html_preview(&saved.id, &other.version.id)
            .is_err()
    );
}

#[test]
fn a_damaged_zip_is_named_by_its_file() {
    let (dir, mut workspace) = workspace();
    let members = [
        ("prototype", "checkout.zip", "not a zip"),
        (ARTIFACT_DESIGN_MEMBER, ARTIFACT_DESIGN_MEMBER, LIST),
    ]
    .map(|(name, filename, contents)| {
        let path = dir.path().join(filename);
        fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: Some(name.into()),
            role: "part".into(),
            source: ArtifactSource::Path(path),
        }
    });
    let saved = workspace
        .save_artifact(
            "zip",
            NewArtifact {
                title: "Checkout flow".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: members.into(),
                primary: Some("prototype".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();

    let problem = workspace.artifact_design_problem(&saved).unwrap();
    let refused = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .map(|_| ())
        .unwrap_err()
        .to_string();
    for said in [problem, refused] {
        assert!(said.contains("checkout.zip"), "{said}");
        assert!(!said.contains("prototype"), "{said}");
    }
}
