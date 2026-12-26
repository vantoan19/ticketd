#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::fs;

use ticketd_core::{
    Artifact, ArtifactRevision, ArtifactSaveStatus, ArtifactSource, ArtifactType, NewArtifact,
    NewArtifactMember, Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
}

fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    // As the desktop app does, so a save without an Agent is the person's.
    workspace.act_as_local_person().unwrap();
    Desk { dir, workspace }
}

impl Desk {
    fn path(&self, contents: &str) -> NewArtifactMember {
        let folder = self.dir.path().join(format!("src-{contents}"));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("page.html");
        fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: Some("page.html".into()),
            role: "primary".into(),
            source: ArtifactSource::Path(path),
        }
    }

    fn save(&mut self) -> Artifact {
        let members = vec![self.path("one")];
        self.workspace
            .save_artifact(
                "save",
                NewArtifact {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members,
                    primary: None,
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap()
    }

    /// Save by the person on top of `expected`, which may be stale.
    fn revise(&mut self, id: &str, expected: &str, contents: &str) -> Artifact {
        let members = vec![self.path(contents)];
        self.workspace
            .revise_artifact(
                contents,
                id,
                ArtifactRevision {
                    expected_version_id: expected.into(),
                    members,
                    primary: None,
                    agent: None,
                    note: Some(format!("note {contents}")),
                },
            )
            .unwrap()
            .artifact
    }
}

#[test]
fn a_save_overtaken_by_a_newer_version_is_a_draft_until_applied() {
    let mut desk = desk();
    let v1 = desk.save();
    let v2 = desk.revise(&v1.id, &v1.version.id, "two");
    let draft = desk.revise(&v1.id, &v1.version.id, "mine");
    let versions = desk.workspace.artifact_view_versions(&v1.id).unwrap();
    assert_eq!(versions[0].id, draft.version.id);
    assert_eq!(versions[0].draft_base, Some(1));
    assert_eq!(versions[0].saved_by, None);
    assert_eq!(versions[1].draft_base, None);
    assert!(versions[1].current);

    desk.workspace
        .apply_artifact_draft("apply", &v1.id, &draft.version.id, &v2.version.id, None)
        .unwrap();
    let versions = desk.workspace.artifact_view_versions(&v1.id).unwrap();
    assert_eq!(versions[0].note.as_deref(), Some("note mine"));
    assert_eq!(versions[0].restored_from, None);
    assert!(versions.iter().all(|version| version.draft_base.is_none()));
}

#[test]
fn a_draft_whose_changes_are_already_current_stops_waiting_once_applied() {
    let mut desk = desk();
    let v1 = desk.save();
    desk.revise(&v1.id, &v1.version.id, "two");
    let draft = desk.revise(&v1.id, &v1.version.id, "mine");
    let versions = desk.workspace.artifact_view_versions(&v1.id).unwrap();
    let v2 = versions.iter().find(|version| version.current).unwrap();
    let v3 = desk.revise(&v1.id, &v2.id, "mine");

    let applied = desk
        .workspace
        .apply_artifact_draft("apply", &v1.id, &draft.version.id, &v3.version.id, None)
        .unwrap();

    assert_eq!(applied.status, ArtifactSaveStatus::Saved);
    let versions = desk.workspace.artifact_view_versions(&v1.id).unwrap();
    assert!(versions.iter().all(|version| version.draft_base.is_none()));
}

#[test]
fn applying_a_draft_keeps_what_only_the_newer_version_changed() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    workspace.act_as_local_person().unwrap();
    let file = |name: &str, contents: &str| {
        let path = directory.path().join(contents).join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: None,
            role: "file".into(),
            source: ArtifactSource::Path(path),
        }
    };
    let v1 = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![file("index.html", "one"), file("notes.md", "old")],
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let revision = |members| ArtifactRevision {
        expected_version_id: v1.version.id.clone(),
        members,
        primary: None,
        agent: None,
        note: None,
    };
    let kept = |name: &str| NewArtifactMember {
        name: Some(name.into()),
        role: "file".into(),
        source: ArtifactSource::Member(name.into()),
    };
    let v2 = workspace
        .revise_artifact(
            "newer",
            &v1.id,
            revision(vec![kept("index.html"), file("notes.md", "newer")]),
        )
        .unwrap();
    let draft = workspace
        .revise_artifact(
            "draft",
            &v1.id,
            revision(vec![file("index.html", "mine"), kept("notes.md")]),
        )
        .unwrap();

    let applied = workspace
        .apply_artifact_draft(
            "apply",
            &v1.id,
            &draft.artifact.version.id,
            &v2.artifact.version.id,
            None,
        )
        .unwrap();

    let digest = |version: &ticketd_core::ArtifactVersion, name: &str| {
        version
            .members
            .iter()
            .find(|member| member.name == name)
            .unwrap()
            .sha256
            .clone()
    };
    let version = &applied.artifact.version;
    assert_eq!(
        digest(version, "index.html"),
        digest(&draft.artifact.version, "index.html")
    );
    assert_eq!(
        digest(version, "notes.md"),
        digest(&v2.artifact.version, "notes.md")
    );
    drop(workspace);
    let workspace = Workspace::open(&database).unwrap();
    let versions = workspace.artifact_view_versions(&v1.id).unwrap();
    assert!(versions.iter().all(|version| version.draft_base.is_none()));
}

#[test]
fn a_draft_can_continue_as_its_own_artifact() {
    let mut desk = desk();
    let v1 = desk.save();
    desk.revise(&v1.id, &v1.version.id, "two");
    let draft = desk.revise(&v1.id, &v1.version.id, "mine");
    let alternative = desk
        .workspace
        .save_artifact_alternative("alt", &v1.id, &draft.version.id, "Checkout alternative")
        .unwrap();
    assert_eq!(alternative.alternative_of.as_deref(), Some(v1.id.as_str()));
    assert_eq!(
        alternative.version.members[0].sha256,
        draft.version.members[0].sha256
    );
    let versions = desk.workspace.artifact_view_versions(&v1.id).unwrap();
    assert!(versions.iter().all(|version| version.draft_base.is_none()));
}

#[test]
fn approval_names_the_person_as_absent_and_an_agent_by_name() {
    let mut desk = desk();
    let v1 = desk.save();
    desk.workspace
        .accept_artifact("mine", &v1.id, &v1.version.id, None)
        .unwrap();
    desk.workspace
        .accept_artifact("ari", &v1.id, &v1.version.id, Some("Ari"))
        .unwrap();
    let versions = desk.workspace.artifact_view_versions(&v1.id).unwrap();
    let by: Vec<_> = versions[0]
        .approvals
        .iter()
        .map(|approval| approval.by.as_deref())
        .collect();
    assert_eq!(by, [None, Some("Ari")]);
}

#[test]
fn the_release_size_counts_only_what_nothing_else_keeps() {
    let mut desk = desk();
    let v1 = desk.save();
    let v2 = desk.revise(&v1.id, &v1.version.id, "twotwo");
    let size = |desk: &Desk, id: &str| {
        desk.workspace
            .artifact_release_size(&v1.id, &[id.to_owned()])
            .unwrap()
    };
    assert_eq!(size(&desk, &v1.version.id), 3);
    // Current keeps its own contents whatever is selected beside it.
    assert_eq!(size(&desk, &v2.version.id), 6);
}
