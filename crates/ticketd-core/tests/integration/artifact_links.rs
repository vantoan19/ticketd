#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use rusqlite::Connection;
use ticketd_core::{
    ActivityPatch, Artifact, ArtifactOwner, ArtifactPin, ArtifactRevision, ArtifactSave,
    ArtifactSaveStatus, ArtifactSource, ArtifactTarget, ArtifactType, DocumentPatch, Error,
    EvidenceInput, EvidenceKind, LinkedArtifact, NewArtifact, NewArtifactMember, Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
}

impl Desk {
    fn new() -> (Self, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        (Self { dir }, workspace)
    }

    fn database(&self) -> Connection {
        Connection::open(self.dir.path().join("workspace.sqlite3")).unwrap()
    }

    fn save(&self, workspace: &mut Workspace, request: &str, contents: &str) -> Artifact {
        let path = self.dir.path().join("card.txt");
        fs::write(&path, contents).unwrap();
        workspace
            .save_artifact(
                request,
                NewArtifact {
                    title: "Card checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members: vec![NewArtifactMember {
                        name: None,
                        role: "screen".into(),
                        source: ArtifactSource::Path(path),
                    }],
                    primary: None,
                    agent: Some("designer".into()),
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap()
    }

    /// Submit other contents from `expected`. It becomes current only while `expected` is.
    fn revise(
        &self,
        workspace: &mut Workspace,
        artifact: &Artifact,
        expected: &str,
        contents: &str,
    ) -> ArtifactSave {
        let path = self.dir.path().join("card.txt");
        fs::write(&path, contents).unwrap();
        workspace
            .revise_artifact(
                contents,
                &artifact.id,
                ArtifactRevision {
                    expected_version_id: expected.into(),
                    members: vec![NewArtifactMember {
                        name: None,
                        role: "screen".into(),
                        source: ArtifactSource::Path(path),
                    }],
                    primary: None,
                    agent: None,
                    note: None,
                },
            )
            .unwrap()
    }

    /// Advance from the first version, returning the new current version's ID.
    fn advance(&self, workspace: &mut Workspace, artifact: &Artifact, contents: &str) -> String {
        let outcome = self.revise(workspace, artifact, &artifact.version.id, contents);
        assert_eq!(outcome.status, ArtifactSaveStatus::Saved);
        outcome.artifact.version.id
    }

    fn read(&self, workspace: &Workspace, id: &str, version: &str) -> String {
        let out = tempfile::tempdir().unwrap();
        let folder = out.path().join("export");
        workspace
            .export_artifact(id, Some(version), &folder)
            .unwrap();
        fs::read_to_string(folder.join(Path::new("card.txt"))).unwrap()
    }
}

/// Each reference's pinned version and the version it reaches.
fn reached(linked: &LinkedArtifact) -> Vec<(Option<String>, String)> {
    linked
        .references
        .iter()
        .map(|reference| match &reference.target {
            ArtifactTarget::Version { version_id, .. } => {
                (reference.pinned_version_id.clone(), version_id.clone())
            }
            other => panic!("expected a version, got {other:?}"),
        })
        .collect()
}

fn only(workspace: &Workspace, owner: &ArtifactOwner) -> LinkedArtifact {
    let mut linked = workspace.linked_artifacts(owner).unwrap();
    assert_eq!(linked.len(), 1, "{linked:?}");
    linked.pop().unwrap()
}

fn verification(value: &str) -> EvidenceInput {
    EvidenceInput {
        kind: EvidenceKind::Verification,
        name: "review".into(),
        value: value.into(),
        editing_agent: None,
    }
}

#[test]
fn work_follows_current_while_updates_and_evidence_keep_the_cited_version() {
    let (desk, mut workspace) = Desk::new();
    let saved = desk.save(&mut workspace, "save-1", "first");
    let first = saved.version.id.clone();
    let ticket = workspace.create_ticket("Checkout").unwrap().reference;
    let plan = workspace.create_plan("Launch").unwrap().id;
    let document = workspace.create_document(Some("Notes"), "").unwrap().id;
    let activity = workspace
        .add_activity(&ticket, "Delivered the design", None)
        .unwrap()
        .id;
    let update = workspace
        .add_plan_update(&plan, "Design delivered", None, None, None)
        .unwrap()
        .id;
    let evidence = workspace
        .add_evidence(&ticket, verification("seen"))
        .unwrap()
        .id;
    let plan_evidence = workspace
        .add_plan_evidence(&plan, verification("seen"))
        .unwrap()
        .id;
    let following = [
        ArtifactOwner::Ticket(ticket),
        ArtifactOwner::Plan(plan),
        ArtifactOwner::Document(document),
    ];
    let citing = [
        ArtifactOwner::Activity(activity),
        ArtifactOwner::Activity(update),
        ArtifactOwner::Evidence(evidence),
        ArtifactOwner::Evidence(plan_evidence),
    ];
    for owner in following.iter().chain(&citing) {
        workspace
            .link_artifact(&saved.id, owner, &ArtifactPin::Default, Some("lead"))
            .unwrap();
    }

    let second = desk.advance(&mut workspace, &saved, "second");

    for owner in &following {
        let linked = only(&workspace, owner);
        assert_eq!(reached(&linked), [(None, second.clone())], "{owner:?}");
        assert_eq!(linked.current_version_id.as_ref(), Some(&second));
    }
    for owner in &citing {
        let linked = only(&workspace, owner);
        assert_eq!(
            reached(&linked),
            [(Some(first.clone()), first.clone())],
            "{owner:?}"
        );
    }
    assert_eq!(desk.read(&workspace, &saved.id, &first), "first");
    assert_eq!(desk.read(&workspace, &saved.id, &second), "second");
    let read = workspace.artifact(&saved.id, None).unwrap();
    assert_eq!(read.origin, saved.origin);
    assert_eq!(workspace.artifact_references(&saved.id).unwrap().len(), 7);
}

#[test]
fn an_explicit_pin_is_kept_beside_the_following_link_and_listed_once() {
    let (desk, mut workspace) = Desk::new();
    let saved = desk.save(&mut workspace, "save-1", "first");
    let first = saved.version.id.clone();
    let plan = workspace.create_plan("Launch").unwrap().id;
    let owner = ArtifactOwner::Plan(plan);
    let link = |workspace: &mut Workspace, pin: &ArtifactPin| {
        workspace
            .link_artifact(&saved.id, &owner, pin, None)
            .unwrap()
    };
    let following = link(&mut workspace, &ArtifactPin::Default);
    assert_eq!(link(&mut workspace, &ArtifactPin::Default), following);
    link(&mut workspace, &ArtifactPin::Current);
    let second = desk.advance(&mut workspace, &saved, "second");
    link(&mut workspace, &ArtifactPin::Version(second.clone()));

    assert_eq!(
        reached(&only(&workspace, &owner)),
        [
            (None, second.clone()),
            (Some(first.clone()), first.clone()),
            (Some(second.clone()), second.clone()),
        ]
    );
    assert_eq!(
        workspace
            .unlink_artifact(&saved.id, &owner, Some(&second))
            .unwrap(),
        1
    );
    assert_eq!(
        workspace.unlink_artifact(&saved.id, &owner, None).unwrap(),
        2
    );
    assert!(workspace.linked_artifacts(&owner).unwrap().is_empty());

    assert!(matches!(
        workspace.link_artifact(
            &saved.id,
            &owner,
            &ArtifactPin::Version("nope".into()),
            None
        ),
        Err(Error::Artifact(_))
    ));
    assert!(matches!(
        workspace.link_artifact("nope", &owner, &ArtifactPin::Default, None),
        Err(Error::Artifact(_))
    ));
}

#[test]
fn a_member_tickets_link_is_not_its_plans() {
    let (desk, mut workspace) = Desk::new();
    let saved = desk.save(&mut workspace, "save-1", "first");
    let plan = workspace.create_plan("Launch").unwrap().id;
    let ticket = workspace.create_ticket("Checkout").unwrap().reference;
    workspace.set_plan(&ticket, Some(&plan), None).unwrap();
    workspace
        .link_artifact(
            &saved.id,
            &ArtifactOwner::Ticket(ticket),
            &ArtifactPin::Default,
            None,
        )
        .unwrap();
    assert!(
        workspace
            .linked_artifacts(&ArtifactOwner::Plan(plan))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn written_links_follow_or_pin_like_explicit_ones() {
    let (desk, mut workspace) = Desk::new();
    let saved = desk.save(&mut workspace, "save-1", "first");
    let first = saved.version.id.clone();
    let current = workspace
        .artifact_uri(&saved.id, &ArtifactPin::Default)
        .unwrap();
    let pinned = workspace
        .artifact_uri(&saved.id, &ArtifactPin::Current)
        .unwrap();
    assert_eq!(pinned, format!("{current}~{first}"));
    assert!(current.starts_with("ticketd://artifact/"));

    let ticket = workspace.create_ticket("Checkout").unwrap().reference;
    let document = workspace
        .create_document(Some("Notes"), &format!("[Card]({current})"))
        .unwrap()
        .id;
    // An update cites the exact version, so it refuses a link that follows current.
    assert!(matches!(
        workspace.add_activity(&ticket, &format!("[Card]({current})"), None),
        Err(Error::Artifact(_))
    ));
    let activity = workspace
        .add_activity(&ticket, &format!("[Card]({pinned})"), None)
        .unwrap()
        .id;
    let plan = workspace.create_plan("Launch").unwrap().id;
    assert!(matches!(
        workspace.add_plan_update(&plan, &format!("[Card]({current})"), None, None, None),
        Err(Error::Artifact(_))
    ));
    assert!(
        workspace
            .create_document(None, &format!("[Gone]({current}~nope)"))
            .is_err()
    );

    let second = desk.advance(&mut workspace, &saved, "second");

    let document_owner = ArtifactOwner::Document(document.clone());
    let linked = only(&workspace, &document_owner);
    assert_eq!(linked.references[0].via, "text");
    assert_eq!(reached(&linked), [(None, second.clone())]);
    assert_eq!(
        reached(&only(
            &workspace,
            &ArtifactOwner::Activity(activity.clone())
        )),
        [(Some(first.clone()), first.clone())]
    );
    assert_eq!(
        workspace.resolve_artifact_uri(&pinned).unwrap().target,
        ArtifactTarget::Version {
            version_id: first,
            number: 1
        }
    );
    // Editing around an existing link keeps it; removing the link removes the reference.
    workspace
        .change_document(
            &document,
            DocumentPatch {
                body: Some(format!("See [Card]({current}) again")),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(only(&workspace, &document_owner).references.len(), 1);
    workspace
        .edit_activity(
            &ticket,
            &activity,
            ActivityPatch {
                brief: Some("No link".into()),
                editing_agent: None,
            },
        )
        .unwrap();
    assert!(
        workspace
            .linked_artifacts(&ArtifactOwner::Activity(activity))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn pins_open_their_own_submission_and_an_unresolved_current_offers_the_choice() {
    let (desk, mut workspace) = Desk::new();
    let saved = desk.save(&mut workspace, "save-1", "base");
    let ours = desk.advance(&mut workspace, &saved, "ours");
    // A save that started from the same version is kept, and also displays as version 2.
    let stale = desk.revise(&mut workspace, &saved, &saved.version.id, "theirs");
    assert_eq!(stale.status, ArtifactSaveStatus::Conflict);
    assert_eq!(stale.artifact.version.number, 2);
    let theirs = stale.artifact.version.id;
    // Only sync will declare submissions as competing, so the fixture does it here.
    let database = desk.database();
    for version in [&ours, &theirs] {
        database
            .execute(
                "INSERT INTO artifact_contenders(artifact_id, version_id) VALUES (?1, ?2)",
                [&saved.id, version],
            )
            .unwrap();
    }
    let ticket = workspace.create_ticket("Checkout").unwrap().reference;
    let owner = ArtifactOwner::Ticket(ticket);
    for version in [&ours, &theirs] {
        let pin = ArtifactPin::Version(version.clone());
        let link = workspace.artifact_uri(&saved.id, &pin).unwrap();
        assert_eq!(
            workspace.resolve_artifact_uri(&link).unwrap().target,
            ArtifactTarget::Version {
                version_id: version.clone(),
                number: 2
            }
        );
    }
    assert_eq!(desk.read(&workspace, &saved.id, &ours), "ours");
    assert_eq!(desk.read(&workspace, &saved.id, &theirs), "theirs");

    workspace
        .link_artifact(&saved.id, &owner, &ArtifactPin::Default, None)
        .unwrap();
    let link = workspace
        .artifact_uri(&saved.id, &ArtifactPin::Default)
        .unwrap();
    let ArtifactTarget::Unresolved { candidates } =
        workspace.resolve_artifact_uri(&link).unwrap().target
    else {
        panic!("current must not pick a winner");
    };
    let mut ids: Vec<_> = candidates
        .into_iter()
        .map(|candidate| candidate.version_id)
        .collect();
    ids.sort();
    let mut expected = [ours, theirs];
    expected.sort();
    assert_eq!(ids, expected);
    assert!(matches!(
        only(&workspace, &owner).references[0].target,
        ArtifactTarget::Unresolved { .. }
    ));
    assert!(matches!(
        workspace.link_artifact(&saved.id, &owner, &ArtifactPin::Current, None),
        Err(Error::Artifact(_))
    ));
}

#[test]
fn a_raw_file_link_keeps_its_meaning_and_is_not_an_artifact_reference() {
    let (desk, mut workspace) = Desk::new();
    let saved = desk.save(&mut workspace, "save-1", "first");
    let file = &saved.version.members[0].file_id;
    let uri = workspace.attachment_uri(file).unwrap();
    let document = workspace
        .create_document(None, &format!("[File]({uri})"))
        .unwrap()
        .id;
    assert_eq!(workspace.resolve_attachment_uri(&uri).unwrap().id, *file);
    assert!(
        workspace
            .linked_artifacts(&ArtifactOwner::Document(document))
            .unwrap()
            .is_empty()
    );
    assert!(workspace.resolve_artifact_uri(&uri).is_err());
}
