#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use ticketd_core::{
    Artifact, ArtifactRevision, ArtifactSource, ArtifactType, DesignPictureKey, NewArtifact,
    NewArtifactMember, Workspace,
};

fn member(folder: &Path, name: &str, contents: &str) -> NewArtifactMember {
    let path = folder.join(name);
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: None,
        role: "part".into(),
        source: ArtifactSource::Path(path),
    }
}

fn design(workspace: &mut Workspace, folder: &Path, page: &str) -> Artifact {
    let members = vec![member(folder, "index.html", page)];
    workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

fn key(screen: &str, dark: bool) -> DesignPictureKey {
    DesignPictureKey {
        screen: screen.into(),
        viewport: (340, 648),
        width: 340,
        dark,
    }
}

fn kept(workspace: &Workspace, saved: &Artifact, key: &DesignPictureKey) -> Option<Vec<u8>> {
    workspace
        .design_picture(&saved.id, &saved.version.id, key)
        .unwrap()
}

#[test]
fn a_picture_belongs_to_one_version_screen_size_and_theme() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let saved = design(&mut workspace, dir.path(), "<p>pay</p>");
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    assert!(
        session
            .keep_picture(&workspace, &key("pay", false), b"light")
            .unwrap()
    );

    assert_eq!(
        kept(&workspace, &saved, &key("pay", false)),
        Some(b"light".to_vec())
    );
    assert_eq!(kept(&workspace, &saved, &key("pay", true)), None);
    assert_eq!(kept(&workspace, &saved, &key("bag", false)), None);
    let wider = DesignPictureKey {
        width: 680,
        ..key("pay", false)
    };
    assert_eq!(kept(&workspace, &saved, &wider), None);
}

#[test]
fn releasing_a_version_deletes_its_pictures_at_once_and_refuses_a_late_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let first = design(&mut workspace, dir.path(), "<p>first</p>");
    let (_, session) = workspace
        .open_artifact_html_preview(&first.id, &first.version.id)
        .unwrap();
    session
        .keep_picture(&workspace, &key("pay", false), b"first")
        .unwrap();
    workspace
        .revise_artifact(
            "second",
            &first.id,
            ArtifactRevision {
                expected_version_id: first.version.id.clone(),
                members: vec![member(dir.path(), "index.html", "<p>second</p>")],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap();
    let store = dir
        .path()
        .join("workspace.sqlite3.attachments.design-pictures");
    assert_eq!(fs::read_dir(&store).unwrap().count(), 1);

    workspace
        .release_artifact_versions(
            "release",
            &first.id,
            std::slice::from_ref(&first.version.id),
            None,
        )
        .unwrap();

    // Gone from the disk, not only refused when next asked for.
    assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
    assert!(
        !session
            .keep_picture(&workspace, &key("pay", false), b"late")
            .unwrap()
    );
    assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
    assert_eq!(kept(&workspace, &first, &key("pay", false)), None);
}

#[test]
fn a_backup_and_a_restored_workspace_hold_no_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let saved = design(&mut workspace, dir.path(), "<p>pay</p>");
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    session
        .keep_picture(&workspace, &key("pay", false), b"PICTURE-BYTES")
        .unwrap();
    let backup = dir.path().join("all.ticketd-backup");
    workspace.backup(&backup).unwrap();
    drop(workspace);

    // A Workspace restored elsewhere gets none: the backup holds none.
    let other = tempfile::tempdir().unwrap();
    let elsewhere = other.path().join("restored.sqlite3");
    drop(Workspace::open(&elsewhere).unwrap());
    Workspace::restore(&elsewhere, &backup).unwrap();
    let restored = Workspace::open(&elsewhere).unwrap();
    assert_eq!(kept(&restored, &saved, &key("pay", false)), None);
    // Restoring over this one drops those it had.
    Workspace::restore(&path, &backup).unwrap();
    let restored = Workspace::open(&path).unwrap();
    assert_eq!(kept(&restored, &saved, &key("pay", false)), None);
}

#[test]
fn a_design_without_a_list_is_pictured_by_its_primary_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let members = vec![
        member(dir.path(), "about.html", "<p>about</p>"),
        member(dir.path(), "index.html", "<p>home</p>"),
    ];
    let saved = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Site".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();

    assert_eq!(
        workspace
            .design_first_page(&saved.id, &saved.version.id)
            .unwrap(),
        Some("index.html".to_owned())
    );
}

/// A Design of one page and the stylesheet it names, and the stylesheet's File.
fn styled(workspace: &mut Workspace, folder: &Path) -> (Artifact, String) {
    let saved = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![
                    member(folder, "index.html", "<link href=look.css>"),
                    member(folder, "look.css", "p { color: red }"),
                ],
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let style = saved.version.members[1].file_id.clone();
    (saved, style)
}

fn quarantined_elsewhere(database: &Path, file: &str) {
    rusqlite::Connection::open(database)
        .unwrap()
        .execute(
            "UPDATE attachments SET quarantined = 1 WHERE id = ?1",
            [file],
        )
        .unwrap();
}

#[test]
fn a_removal_heard_of_drops_the_old_picture_once_and_keeps_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let (saved, style) = styled(&mut workspace, dir.path());
    let pay = key("pay", false);
    let draw = |workspace: &Workspace, png: &[u8]| {
        let (_, session) = workspace
            .open_artifact_html_preview(&saved.id, &saved.version.id)
            .unwrap();
        assert!(session.keep_picture(workspace, &pay, png).unwrap());
    };
    draw(&workspace, b"styled");

    quarantined_elsewhere(&database, &style);

    assert_eq!(kept(&workspace, &saved, &pay), None);
    draw(&workspace, b"bare");
    assert_eq!(kept(&workspace, &saved, &pay), Some(b"bare".to_vec()));
    assert_eq!(kept(&workspace, &saved, &pay), Some(b"bare".to_vec()));

    // The longest names, with a File removed, stay short enough for a Windows path.
    let store = dir
        .path()
        .join("workspace.sqlite3.attachments.design-pictures");
    for version in fs::read_dir(store).unwrap() {
        for picture in fs::read_dir(version.unwrap().path()).unwrap() {
            let name = picture.unwrap().file_name();
            assert!(name.len() < 120, "{name:?}");
        }
    }
}

#[test]
fn a_file_that_has_not_arrived_is_told_apart_from_one_that_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let (saved, style) = styled(&mut workspace, dir.path());
    let locator = workspace.attachment(&style).unwrap().locator;
    fs::remove_file(
        dir.path()
            .join("workspace.sqlite3.attachments")
            .join(locator),
    )
    .unwrap();

    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();

    assert!(session.awaits("look.css"));
    assert!(!session.awaits("index.html"));
    assert!(!session.awaits("logo.png"));
    assert!(session.holds("index.html"));
    assert!(!session.holds("logo.png"));
    let never = |workspace: &Workspace| {
        workspace
            .design_never_pictured(&saved.id, &saved.version.id)
            .unwrap()
    };
    assert!(!never(&workspace));
    // A removed File is not waited for: the screen is drawn without it.
    quarantined_elsewhere(&database, &style);
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    assert!(!session.awaits("look.css"));
    quarantined_elsewhere(&database, &saved.version.members[0].file_id);
    assert!(never(&workspace));
}

#[test]
fn a_picture_is_not_kept_when_a_file_could_not_be_read_while_it_was_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let (saved, style) = styled(&mut workspace, dir.path());
    let stored = dir
        .path()
        .join("workspace.sqlite3.attachments")
        .join(workspace.attachment(&style).unwrap().locator);
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    session.read("index.html").unwrap();

    // Gone for the moment the page asks for it, and back before the picture is kept.
    let away = dir.path().join("away");
    fs::rename(&stored, &away).unwrap();
    assert!(session.read("look.css").is_err());
    fs::rename(&away, &stored).unwrap();

    let pay = key("pay", false);
    assert!(!session.keep_picture(&workspace, &pay, b"bare").unwrap());
    assert_eq!(kept(&workspace, &saved, &pay), None);
}

#[test]
fn a_picture_the_disk_does_not_take_is_held_until_its_design_changes() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let (saved, style) = styled(&mut workspace, dir.path());
    // A file where the store would be: nothing can be written into it.
    let store = dir
        .path()
        .join("workspace.sqlite3.attachments.design-pictures");
    fs::write(&store, b"").unwrap();
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    let pay = key("pay", false);
    assert_eq!(workspace.design_pictures_not_kept().unwrap(), None);

    assert!(session.keep_picture(&workspace, &pay, b"styled").is_err());

    assert_eq!(kept(&workspace, &saved, &pay), Some(b"styled".to_vec()));
    assert!(workspace.design_pictures_not_kept().unwrap().is_some());
    // It still goes with the File it showed.
    quarantined_elsewhere(&database, &style);
    assert_eq!(kept(&workspace, &saved, &pay), None);
}

#[test]
fn only_versions_that_arrive_after_the_mark_are_new_and_at_most_three_designs() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let new = |workspace: &mut Workspace, name: &str, artifact_type| {
        let members = vec![member(dir.path(), "index.html", name)];
        workspace
            .save_artifact(
                name,
                NewArtifact {
                    title: name.into(),
                    summary: None,
                    artifact_type,
                    members,
                    primary: None,
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap()
    };
    let old = new(&mut workspace, "old", ArtifactType::Design);
    // Nothing that was there at the start is new.
    let (mark, arrived) = workspace.design_arrivals(None).unwrap();
    assert!(arrived.is_empty());

    let changed = workspace
        .revise_artifact(
            "again",
            &old.id,
            ArtifactRevision {
                expected_version_id: old.version.id.clone(),
                members: vec![member(dir.path(), "index.html", "again")],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap()
        .artifact;
    new(&mut workspace, "notes", ArtifactType::File);
    let first = new(&mut workspace, "first", ArtifactType::Design);
    let (mark, arrived) = workspace.design_arrivals(Some(mark)).unwrap();
    let of = |saved: &Artifact| (saved.id.clone(), saved.version.id.clone());
    assert_eq!(arrived, [of(&first), of(&changed)]);
    assert!(workspace.design_arrivals(Some(mark)).unwrap().1.is_empty());

    let later: Vec<_> = ["b", "c", "d", "e"]
        .map(|name| new(&mut workspace, name, ArtifactType::Design))
        .iter()
        .map(of)
        .collect();
    let (_, arrived) = workspace.design_arrivals(Some(mark)).unwrap();
    assert_eq!(
        arrived,
        [later[3].clone(), later[2].clone(), later[1].clone()]
    );
}
