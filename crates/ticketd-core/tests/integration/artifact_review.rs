#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, path::PathBuf};

use ticketd_core::{
    Artifact, ArtifactEdit, ArtifactRevision, ArtifactSource, ArtifactType, NewArtifact,
    NewArtifactMember, Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
}

fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    Desk { dir, workspace }
}

impl Desk {
    fn path(&self, name: &str, contents: &str) -> NewArtifactMember {
        let folder = self.dir.path().join(format!("src-{contents}"));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, contents).unwrap();
        member(name, ArtifactSource::Path(path))
    }

    fn save(&mut self) -> Artifact {
        let members = vec![self.path("a.txt", "a1"), self.path("b.txt", "b1")];
        self.workspace
            .save_artifact(
                "save",
                NewArtifact {
                    title: "Card".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members,
                    primary: Some("a.txt".into()),
                    agent: Some("lead".into()),
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap()
    }

    /// Replace `a.txt`, keeping `b.txt`.
    fn revise(&mut self, request: &str, id: &str, expected: &str, contents: &str) -> Artifact {
        let members = vec![
            self.path("a.txt", contents),
            member("b.txt", ArtifactSource::Member("b.txt".into())),
        ];
        self.workspace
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

    /// The stored bytes of one member.
    fn payload(&self, artifact: &Artifact, name: &str) -> PathBuf {
        let member = artifact
            .version
            .members
            .iter()
            .find(|member| member.name == name)
            .unwrap();
        self.dir
            .path()
            .join("workspace.sqlite3.attachments")
            .join(&member.file_id)
            .join("bytes")
            .join(&member.filename)
    }
}

fn member(name: &str, source: ArtifactSource) -> NewArtifactMember {
    NewArtifactMember {
        name: Some(name.into()),
        role: name.split('.').next().unwrap().to_owned(),
        source,
    }
}

#[test]
fn acceptance_stays_with_the_exact_version_through_revision_and_restore() {
    let mut desk = desk();
    let v1 = desk.save();
    let v2 = desk.revise("r2", &v1.id, &v1.version.id, "a2");
    let accepted = desk
        .workspace
        .accept_artifact("accept", &v1.id, &v2.version.id, Some("Ari"))
        .unwrap();
    assert_eq!(accepted.version_id, v2.version.id);
    assert_eq!(accepted.version_number, 2);
    assert_eq!(accepted.by, "Ari");
    assert!(!accepted.at.is_empty());

    let v3 = desk.revise("r3", &v1.id, &v2.version.id, "a3");
    let v4 = desk
        .workspace
        .restore_artifact("restore", &v1.id, &v2.version.id, &v3.version.id, None)
        .unwrap()
        .artifact;
    // A Stage tag says nothing about any version.
    desk.workspace
        .edit_artifact(
            &v1.id,
            ArtifactEdit {
                add_tags: vec!["approved".into()],
                ..ArtifactEdit::default()
            },
        )
        .unwrap();

    let current = desk.workspace.artifact_review(&v1.id, None).unwrap();
    assert_eq!(current.artifact.current_version_id, v4.version.id);
    assert!(current.acceptances.is_empty());
    assert_eq!(current.latest_accepted.as_ref(), Some(&accepted));
    let history: Vec<_> = desk
        .workspace
        .artifact_history(&v1.id)
        .unwrap()
        .into_iter()
        .map(|entry| (entry.current, entry.latest_accepted, entry.acceptances))
        .collect();
    assert_eq!(
        history,
        [
            (false, false, vec![]),
            (false, true, vec![accepted.clone()]),
            (false, false, vec![]),
            (true, false, vec![]),
        ]
    );
}

#[test]
fn saving_and_using_need_no_stage_or_acceptance() {
    let mut desk = desk();
    let saved = desk.save();
    let review = desk.workspace.artifact_review(&saved.id, None).unwrap();
    assert!(review.complete && review.missing.is_empty());
    assert!(review.acceptances.is_empty() && review.latest_accepted.is_none());
    desk.workspace
        .export_artifact(&saved.id, None, desk.dir.path().join("out"))
        .unwrap();
}

#[test]
fn accepting_replays_and_repeats_add_nothing_but_each_name_is_kept() {
    let mut desk = desk();
    let saved = desk.save();
    let (id, version) = (saved.id.clone(), saved.version.id.clone());
    let workspace = &mut desk.workspace;
    let first = workspace
        .accept_artifact("accept", &id, &version, Some("Ari"))
        .unwrap();
    for request in ["accept", "again"] {
        let repeat = workspace
            .accept_artifact(request, &id, &version, Some("Ari"))
            .unwrap();
        assert_eq!(repeat, first);
    }
    assert!(
        workspace
            .accept_artifact("accept", &id, &version, Some("Bo"))
            .is_err(),
        "a request ID cannot carry different input"
    );
    // Omitting the name means the person at this computer.
    let person = workspace
        .accept_artifact("mine", &id, &version, None)
        .unwrap();
    assert_eq!(person.by, "Person");
    let review = workspace.artifact_review(&id, None).unwrap();
    assert_eq!(review.acceptances, [first, person]);

    for (bad, agent) in [
        ("missing-version", Some("Ari")),
        (version.as_str(), Some("a/b")),
    ] {
        assert!(workspace.accept_artifact(bad, &id, bad, agent).is_err());
    }
    assert_eq!(
        workspace
            .artifact_review(&id, None)
            .unwrap()
            .acceptances
            .len(),
        2
    );
}

#[test]
fn an_incomplete_version_blocks_accept_restore_and_full_export_until_it_is_whole() {
    let mut desk = desk();
    let v1 = desk.save();
    let v2 = desk.revise("r2", &v1.id, &v1.version.id, "a2");
    let payload = desk.payload(&v1, "a.txt");
    let withheld = desk.dir.path().join("withheld");
    fs::rename(&payload, &withheld).unwrap();

    let pinned = desk
        .workspace
        .artifact_review(&v1.id, Some(&v1.version.id))
        .unwrap();
    assert!(!pinned.complete);
    assert_eq!(pinned.missing.len(), 1);
    assert_eq!(pinned.missing[0].name, "a.txt");
    assert_eq!(pinned.artifact.version, v1.version);

    let error = desk
        .workspace
        .accept_artifact("accept", &v1.id, &v1.version.id, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("a.txt"), "{error}");
    let error = desk
        .workspace
        .restore_artifact("restore", &v1.id, &v1.version.id, &v2.version.id, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("a.txt"), "{error}");
    let full = desk.dir.path().join("full");
    let error = desk
        .workspace
        .export_artifact(&v1.id, Some(&v1.version.id), &full)
        .unwrap_err()
        .to_string();
    assert!(error.contains("a.txt"), "{error}");
    assert!(!full.exists());

    let part = desk.dir.path().join("part");
    desk.workspace
        .export_artifact_members(&v1.id, Some(&v1.version.id), &["b.txt".into()], &part)
        .unwrap();
    assert_eq!(fs::read_to_string(part.join("b.txt")).unwrap(), "b1");
    assert_eq!(fs::read_dir(&part).unwrap().count(), 1);
    assert!(
        desk.workspace
            .export_artifact_members(
                &v1.id,
                Some(&v1.version.id),
                &["nope".into()],
                desk.dir.path().join("none"),
            )
            .is_err()
    );

    // Different bytes in its place are still missing.
    fs::write(&payload, "zz").unwrap();
    let check = desk
        .workspace
        .artifact_availability(&v1.id, Some(&v1.version.id))
        .unwrap();
    assert!(!check.complete);

    fs::rename(&withheld, &payload).unwrap();
    let check = desk
        .workspace
        .artifact_availability(&v1.id, Some(&v1.version.id))
        .unwrap();
    assert!(check.complete && check.missing.is_empty());
    assert_eq!(check.version_id, v1.version.id);
    let review = desk
        .workspace
        .artifact_review(&v1.id, Some(&v1.version.id))
        .unwrap();
    assert_eq!(review.artifact.version, v1.version);
    // The refused requests left nothing behind, so the same IDs now work.
    desk.workspace
        .accept_artifact("accept", &v1.id, &v1.version.id, None)
        .unwrap();
    desk.workspace
        .restore_artifact("restore", &v1.id, &v1.version.id, &v2.version.id, None)
        .unwrap();
}

#[test]
fn a_portable_backup_restores_who_accepted_which_version() {
    let mut desk = desk();
    let saved = desk.save();
    let accepted = desk
        .workspace
        .accept_artifact("accept", &saved.id, &saved.version.id, Some("Ari"))
        .unwrap();
    let backup = desk.dir.path().join("portable.ticketd-backup");
    desk.workspace.backup(&backup).unwrap();

    let target = tempfile::tempdir().unwrap();
    let database = target.path().join("restored.sqlite3");
    Workspace::restore(&database, &backup).unwrap();
    let restored = Workspace::open(&database).unwrap();
    let review = restored.artifact_review(&saved.id, None).unwrap();
    assert_eq!(review.acceptances, std::slice::from_ref(&accepted));
    assert_eq!(review.latest_accepted, Some(accepted));
}
