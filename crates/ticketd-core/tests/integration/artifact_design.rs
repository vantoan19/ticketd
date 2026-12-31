#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use ticketd_core::{
    ARTIFACT_DESIGN_MEMBER, Artifact, ArtifactDesignStatus, ArtifactRevision, ArtifactSource,
    ArtifactType, NewArtifact, NewArtifactMember, Workspace,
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
    assert_eq!(session.read("index.html").unwrap().bytes, b"<p>first</p>");
    assert_eq!(
        session.read("app.js").unwrap().media_type,
        "text/javascript; charset=utf-8"
    );
    assert!(session.read("secret.js").is_err());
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

/// Every file under `folder` with exactly these contents.
fn holding(folder: &Path, contents: &str) -> Vec<std::path::PathBuf> {
    fs::read_dir(folder)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                holding(&path, contents)
            } else if fs::read(&path).is_ok_and(|bytes| bytes == contents.as_bytes()) {
                vec![path]
            } else {
                Vec::new()
            }
        })
        .collect()
}

#[test]
fn a_page_missing_when_its_preview_opened_stays_unserved_until_a_new_one() {
    let (dir, mut workspace) = workspace();
    let members = dir.path().join("members");
    fs::create_dir(&members).unwrap();
    let saved = save(
        &mut workspace,
        &members,
        "one",
        &[("index.html", "<p>first</p>"), ("app.js", "let one")],
    );
    fs::remove_dir_all(&members).unwrap();
    let kept = holding(dir.path(), "let one");
    let [kept] = &kept[..] else {
        panic!("one stored copy, found {kept:?}");
    };
    let aside = dir.path().join("aside");
    fs::rename(kept, &aside).unwrap();

    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    assert!(session.read("index.html").is_ok());
    assert!(session.read("app.js").is_err());
    session.ensure_available(&workspace).unwrap();

    // Its bytes arrive, as by sync: the viewer is told to open the version again.
    fs::rename(&aside, kept).unwrap();
    assert!(session.ensure_available(&workspace).is_err());
}

#[test]
fn a_file_changed_after_its_preview_checked_it_is_not_served() {
    let (dir, mut workspace) = workspace();
    let members = dir.path().join("members");
    fs::create_dir(&members).unwrap();
    let saved = save(
        &mut workspace,
        &members,
        "one",
        &[("index.html", "<p>one</p>")],
    );
    fs::remove_dir_all(&members).unwrap();
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    let kept = holding(dir.path(), "<p>one</p>");
    let [kept] = &kept[..] else {
        panic!("one stored copy, found {kept:?}");
    };

    let mut permissions = fs::metadata(kept).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(kept, permissions).unwrap();
    fs::write(kept, "<p>another and longer</p>").unwrap();

    assert!(session.read("index.html").is_err());
    assert!(session.ended());
}

#[test]
fn a_view_says_which_files_were_removed() {
    let (dir, mut workspace) = workspace();
    let first = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>one</p>")],
    );
    let folder = dir.path().join("later");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("index.html"), "<p>two</p>").unwrap();
    workspace
        .revise_artifact(
            "two",
            &first.id,
            ArtifactRevision {
                expected_version_id: first.version.id.clone(),
                members: vec![NewArtifactMember {
                    name: Some("index.html".into()),
                    role: "part".into(),
                    source: ArtifactSource::Path(folder.join("index.html")),
                }],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap();
    let removed = |workspace: &Workspace| {
        workspace
            .artifact_view(&first.id, Some(&first.version.id))
            .unwrap()
            .files[0]
            .removed
    };
    assert!(!removed(&workspace));
    workspace
        .release_artifact_versions(
            "release",
            &first.id,
            std::slice::from_ref(&first.version.id),
            None,
        )
        .unwrap();
    workspace
        .quarantine_attachment(&first.version.members[0].file_id)
        .unwrap();
    assert!(removed(&workspace));
}
