#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use ticketd_core::{
    Artifact, ArtifactEdit, ArtifactRevision, ArtifactSaveStatus as Status, ArtifactSource,
    ArtifactStart, ArtifactType, NewArtifact, NewArtifactMember, TagCollection, TicketTagMove,
    TicketTagMoveDestination, Workspace, WriteRequest,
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
        // Each handoff writes its own folder, so a later one never edits an earlier source.
        let folder = self.dir.path().join(format!("src-{contents}"));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, contents).unwrap();
        member(name, ArtifactSource::Path(path))
    }

    fn save(&mut self) -> Artifact {
        let members = vec![self.path("a.txt", "a1"), self.path("b.txt", "b1")];
        self.workspace
            .save_artifact("save", new_artifact(members))
            .unwrap()
    }

    /// Every file of a version with its role, read back through export.
    fn contents(&self, id: &str, version: &str) -> Vec<(String, String, String)> {
        let out = tempfile::tempdir().unwrap();
        let folder = out.path().join("export");
        let artifact = self
            .workspace
            .export_artifact(id, Some(version), &folder)
            .unwrap();
        let mut rows: Vec<_> = artifact
            .version
            .members
            .iter()
            .map(|m| {
                (
                    m.name.clone(),
                    m.role.clone(),
                    fs::read_to_string(folder.join(&m.name)).unwrap(),
                )
            })
            .collect();
        rows.sort();
        rows
    }
}

fn member(name: &str, source: ArtifactSource) -> NewArtifactMember {
    let role = name.split('.').next().unwrap().to_owned();
    NewArtifactMember {
        name: Some(name.into()),
        role,
        source,
    }
}

fn keep(name: &str) -> NewArtifactMember {
    member(name, ArtifactSource::Member(name.into()))
}

fn new_artifact(members: Vec<NewArtifactMember>) -> NewArtifact {
    NewArtifact {
        title: "Card".into(),
        summary: None,
        artifact_type: ArtifactType::Design,
        members,
        primary: Some("a.txt".into()),
        agent: Some("lead".into()),
        alternative_of: None,
        note: None,
    }
}

fn revision(expected: &str, members: Vec<NewArtifactMember>) -> ArtifactRevision {
    ArtifactRevision {
        expected_version_id: expected.into(),
        members,
        primary: None,
        agent: Some("lead".into()),
        note: None,
    }
}

fn rows(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    rows.iter()
        .map(|(n, r, c)| ((*n).into(), (*r).into(), (*c).into()))
        .collect()
}

fn history_len(desk: &Desk, id: &str) -> usize {
    desk.workspace.artifact_history(id).unwrap().len()
}

#[test]
fn three_changed_handoffs_give_one_identity_three_versions_and_keep_earlier_bytes() {
    let mut desk = desk();
    let v1 = desk.save();
    let members = vec![keep("a.txt"), desk.path("b.txt", "b2")];
    let v2 = desk
        .workspace
        .revise_artifact("r2", &v1.id, revision(&v1.version.id, members))
        .unwrap();
    assert_eq!(v2.status, Status::Saved);
    // A full set from paths reuses the unchanged member.
    let members = vec![desk.path("a.txt", "a1"), desk.path("b.txt", "b3")];
    let v3 = desk
        .workspace
        .revise_artifact("r3", &v1.id, revision(&v2.artifact.version.id, members))
        .unwrap();
    let v3 = v3.artifact;

    assert_eq!(v3.id, v1.id);
    assert_eq!(v3.version.number, 3);
    assert_eq!(v3.current_version_id, v3.version.id);
    assert_eq!(
        v3.version.predecessor_id.as_deref(),
        Some(v2.artifact.version.id.as_str())
    );
    assert_eq!(v3.version.starting_version_id, v3.version.predecessor_id);
    assert_eq!(v3.version.primary, "a.txt");
    assert_eq!(v3.version.members[0].file_id, v1.version.members[0].file_id);
    assert_eq!(history_len(&desk, &v1.id), 3);
    for (version, b) in [
        (&v1.version.id, "b1"),
        (&v2.artifact.version.id, "b2"),
        (&v3.version.id, "b3"),
    ] {
        assert_eq!(
            desk.contents(&v1.id, version),
            rows(&[("a.txt", "a", "a1"), ("b.txt", "b", b)])
        );
    }
}

#[test]
fn membership_role_and_primary_changes_add_one_version_and_repeats_add_none() {
    let mut desk = desk();
    let v1 = desk.save();
    let mut current = v1.version.id.clone();
    let added = vec![keep("a.txt"), keep("b.txt"), desk.path("c.txt", "c1")];
    let removed = vec![keep("a.txt"), keep("b.txt")];
    let mut role = vec![keep("a.txt"), keep("b.txt")];
    role[1].role = "cover".into();
    let primary = role.clone();
    let steps = [
        (added, None),
        (removed, None),
        (role, None),
        (primary, Some("b.txt")),
    ];
    for (index, (members, primary)) in steps.into_iter().enumerate() {
        let mut request = revision(&current, members);
        request.primary = primary.map(str::to_owned);
        let saved = desk
            .workspace
            .revise_artifact(&format!("r{index}"), &v1.id, request.clone())
            .unwrap();
        assert_eq!(saved.status, Status::Saved, "step {index}");
        current = saved.artifact.version.id.clone();
        // A retry, and an independent identical repeat from either start, add nothing.
        let retry = desk
            .workspace
            .revise_artifact(&format!("r{index}"), &v1.id, request.clone())
            .unwrap();
        assert_eq!(retry, saved);
        for (again, start) in [
            ("same-start", request.expected_version_id.clone()),
            ("new-start", current.clone()),
        ] {
            request.expected_version_id = start;
            let repeat = desk
                .workspace
                .revise_artifact(&format!("{again}-{index}"), &v1.id, request.clone())
                .unwrap();
            assert_eq!(repeat.status, Status::Unchanged, "step {index} {again}");
            assert_eq!(repeat.artifact.version.id, current);
        }
        assert_eq!(history_len(&desk, &v1.id), index + 2);
    }
    assert_eq!(
        desk.contents(&v1.id, &current),
        rows(&[("a.txt", "a", "a1"), ("b.txt", "cover", "b1")])
    );
    // Unchanged repeats from fresh paths publish no new Files.
    assert_eq!(desk.workspace.attachments(50, 0).unwrap().len(), 3);
}

#[test]
fn a_stale_save_is_kept_beside_current_and_reported_with_both_versions() {
    let mut desk = desk();
    let v1 = desk.save();
    let members = vec![keep("a.txt"), desk.path("b.txt", "lead")];
    let v2 = desk
        .workspace
        .revise_artifact("lead", &v1.id, revision(&v1.version.id, members))
        .unwrap()
        .artifact;
    let members = vec![desk.path("a.txt", "other"), keep("b.txt")];
    let request = revision(&v1.version.id, members);
    let stale = desk
        .workspace
        .revise_artifact("other", &v1.id, request.clone())
        .unwrap();

    assert_eq!(stale.status, Status::Conflict);
    assert_eq!(stale.expected_version_id, v1.version.id);
    assert_eq!(stale.artifact.current_version_id, v2.version.id);
    let kept = &stale.artifact.version;
    assert_ne!(kept.id, v2.version.id);
    assert_eq!(kept.number, 2);
    assert_eq!(kept.predecessor_id.as_deref(), Some(v1.version.id.as_str()));
    assert_eq!(desk.workspace.artifact(&v1.id, None).unwrap(), v2);
    assert_eq!(
        desk.contents(&v1.id, &kept.id),
        rows(&[("a.txt", "a", "other"), ("b.txt", "b", "b1")])
    );
    assert_eq!(
        desk.contents(&v1.id, &v2.version.id),
        rows(&[("a.txt", "a", "a1"), ("b.txt", "b", "lead")])
    );
    // Retrying and repeating report the same kept version.
    for id in ["other", "again"] {
        let again = desk
            .workspace
            .revise_artifact(id, &v1.id, request.clone())
            .unwrap();
        assert_eq!(again.status, Status::Conflict);
        assert_eq!(again.artifact.version.id, kept.id);
    }
    let history = desk.workspace.artifact_history(&v1.id).unwrap();
    assert_eq!(history.len(), 3);
    let entry = history.iter().find(|e| e.id == kept.id).unwrap();
    assert!(!entry.current && !entry.in_current_history);
    assert!(
        history
            .iter()
            .find(|e| e.id == v1.version.id)
            .unwrap()
            .in_current_history
    );
}

#[test]
fn restoring_adds_a_version_with_the_old_members_and_leaves_the_rest_intact() {
    let mut desk = desk();
    let v1 = desk.save();
    let mut versions = vec![v1.version.id.clone()];
    for n in 2..=5 {
        let members = vec![keep("a.txt"), desk.path("b.txt", &format!("b{n}"))];
        let saved = desk
            .workspace
            .revise_artifact(
                &format!("r{n}"),
                &v1.id,
                revision(versions.last().unwrap(), members),
            )
            .unwrap();
        versions.push(saved.artifact.version.id.clone());
    }
    let restored = desk
        .workspace
        .restore_artifact("restore", &v1.id, &versions[1], &versions[4], Some("lead"))
        .unwrap();
    assert_eq!(restored.status, Status::Saved);
    let v6 = &restored.artifact.version;
    assert_eq!(v6.number, 6);
    assert_eq!(v6.restored_from_id.as_ref(), Some(&versions[1]));
    assert_eq!(v6.predecessor_id.as_ref(), Some(&versions[4]));
    let v2 = desk
        .workspace
        .artifact(&v1.id, Some(&versions[1]))
        .unwrap()
        .version;
    assert_eq!(v6.members, v2.members);
    assert_eq!(v6.primary, v2.primary);
    for (index, version) in versions.iter().enumerate() {
        let b = format!("b{}", index + 1);
        assert_eq!(
            desk.contents(&v1.id, version),
            rows(&[("a.txt", "a", "a1"), ("b.txt", "b", b.as_str())])
        );
    }
    let retry = desk
        .workspace
        .restore_artifact("restore", &v1.id, &versions[1], &versions[4], Some("lead"))
        .unwrap();
    assert_eq!(retry, restored);
    let repeat = desk
        .workspace
        .restore_artifact("restore-again", &v1.id, &versions[1], &versions[4], None)
        .unwrap();
    assert_eq!(repeat.status, Status::Unchanged);
    let error = desk
        .workspace
        .restore_artifact("stale", &v1.id, &versions[2], &versions[4], None)
        .unwrap_err();
    assert!(error.to_string().contains(&v6.id), "{error}");
    assert_eq!(history_len(&desk, &v1.id), 6);
}

#[test]
fn an_alternative_has_its_own_identity_linked_to_its_starting_version() {
    let mut desk = desk();
    let v1 = desk.save();
    let mut new = new_artifact(vec![keep("a.txt"), desk.path("b.txt", "wallet")]);
    new.alternative_of = Some(ArtifactStart {
        artifact_id: v1.id.clone(),
        version_id: v1.version.id.clone(),
    });
    let alternative = desk.workspace.save_artifact("alt", new).unwrap();

    assert_ne!(alternative.id, v1.id);
    assert_eq!(alternative.alternative_of.as_ref(), Some(&v1.id));
    assert_eq!(alternative.version.number, 1);
    assert_eq!(alternative.version.predecessor_id, None);
    assert_eq!(
        alternative.version.starting_version_id.as_ref(),
        Some(&v1.version.id)
    );
    assert_eq!(
        alternative.version.members[0].file_id,
        v1.version.members[0].file_id
    );
    assert_eq!(desk.workspace.artifact(&v1.id, None).unwrap(), v1);
    assert_eq!(history_len(&desk, &v1.id), 1);
}

#[test]
fn editing_the_title_summary_or_tags_adds_no_version() {
    let mut desk = desk();
    let v1 = desk.save();
    let edit = ArtifactEdit {
        title: Some("Card checkout".into()),
        summary: Some("Pay flow".into()),
        add_tags: vec!["Payments".into(), "draft".into()],
        remove_tags: vec![],
    };
    let edited = desk.workspace.edit_artifact(&v1.id, edit).unwrap();
    assert_eq!(edited.title, "Card checkout");
    assert_eq!(edited.summary.as_deref(), Some("Pay flow"));
    assert_eq!(edited.tags, ["draft", "payments"]);
    assert_eq!(edited.version, v1.version);
    let edited = desk
        .workspace
        .edit_artifact(
            &v1.id,
            ArtifactEdit {
                summary: Some(String::new()),
                remove_tags: vec!["draft".into()],
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edited.summary, None);
    assert_eq!(edited.tags, ["payments"]);
    assert_eq!(history_len(&desk, &v1.id), 1);
    assert!(
        desk.workspace
            .search_tags("pay", 5)
            .unwrap()
            .contains(&"payments".into())
    );
}

#[test]
fn a_revision_needs_a_known_start_and_a_complete_available_set() {
    let mut desk = desk();
    let v1 = desk.save();
    let other = desk
        .workspace
        .save_artifact("other", new_artifact(vec![desk.path("a.txt", "z")]))
        .unwrap();
    for request in [
        revision(&other.version.id, vec![keep("a.txt")]),
        revision(&v1.version.id, vec![keep("missing.txt")]),
        revision(&v1.version.id, vec![]),
    ] {
        assert!(
            desk.workspace
                .revise_artifact("bad", &v1.id, request)
                .is_err()
        );
    }
    let lost = &v1.version.members[1];
    let payloads = desk.dir.path().join("workspace.sqlite3.attachments");
    fs::remove_file(Path::new(&payloads).join(&lost.file_id).join("bytes/b.txt")).unwrap();
    let request = revision(&v1.version.id, vec![keep("a.txt"), keep("b.txt")]);
    let error = desk
        .workspace
        .revise_artifact("lost", &v1.id, request)
        .unwrap_err();
    assert!(error.to_string().contains("unavailable"), "{error}");
    assert_eq!(history_len(&desk, &v1.id), 1);
}

#[test]
fn two_writers_from_one_start_never_overwrite_each_other() {
    let mut desk = desk();
    let v1 = desk.save();
    let database = desk.dir.path().join("workspace.sqlite3");
    let handles: Vec<_> = ["x", "y"]
        .into_iter()
        .map(|name| {
            let request = revision(
                &v1.version.id,
                vec![keep("a.txt"), desk.path("b.txt", name)],
            );
            let (database, id) = (database.clone(), v1.id.clone());
            std::thread::spawn(move || {
                Workspace::open(database)
                    .unwrap()
                    .revise_artifact(name, &id, request)
                    .unwrap()
                    .status
            })
        })
        .collect();
    let mut statuses: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    statuses.sort_by_key(|status| *status == Status::Conflict);
    assert_eq!(statuses, [Status::Saved, Status::Conflict]);
    assert_eq!(history_len(&desk, &v1.id), 3);
}

#[test]
fn a_portable_restore_keeps_history_conflicts_tags_and_links() {
    let mut desk = desk();
    let v1 = desk.save();
    let members = vec![keep("a.txt"), desk.path("b.txt", "lead")];
    desk.workspace
        .revise_artifact("lead", &v1.id, revision(&v1.version.id, members))
        .unwrap();
    let members = vec![keep("a.txt"), desk.path("b.txt", "stale")];
    let stale = desk
        .workspace
        .revise_artifact("stale", &v1.id, revision(&v1.version.id, members))
        .unwrap();
    desk.workspace
        .edit_artifact(
            &v1.id,
            ArtifactEdit {
                add_tags: vec!["qa".into()],
                ..Default::default()
            },
        )
        .unwrap();
    let history = desk.workspace.artifact_history(&v1.id).unwrap();
    let backup = desk.dir.path().join("portable.ticketd-backup");
    desk.workspace.backup(&backup).unwrap();

    let target = tempfile::tempdir().unwrap();
    let database = target.path().join("restored.sqlite3");
    Workspace::restore(&database, &backup).unwrap();
    desk.workspace = Workspace::open(&database).unwrap();
    assert_eq!(desk.workspace.artifact_history(&v1.id).unwrap(), history);
    assert_eq!(desk.workspace.artifact(&v1.id, None).unwrap().tags, ["qa"]);
    assert_eq!(
        desk.contents(&v1.id, &stale.artifact.version.id),
        rows(&[("a.txt", "a", "a1"), ("b.txt", "b", "stale")])
    );
}

#[test]
fn tag_usage_counts_artifacts() {
    let mut desk = desk();
    let v1 = desk.save();
    let edit = ArtifactEdit {
        add_tags: vec!["payments".into()],
        ..ArtifactEdit::default()
    };
    desk.workspace.edit_artifact(&v1.id, edit).unwrap();

    let count = |workspace: &Workspace| {
        workspace.ticket_tag_vocabulary().unwrap().tags[0].artifact_usage_count
    };
    assert_eq!(count(&desk.workspace), 1);
    let edit = ArtifactEdit {
        remove_tags: vec!["payments".into()],
        ..ArtifactEdit::default()
    };
    desk.workspace.edit_artifact(&v1.id, edit).unwrap();
    assert_eq!(count(&desk.workspace), 0);
}

#[test]
#[ignore = "tag groups cannot be scoped to Artifacts yet, so none can limit one"]
fn a_single_value_tag_group_limits_an_artifact_to_one_value() {
    let mut desk = desk();
    let v1 = desk.save();
    let group = desk
        .workspace
        .create_ticket_tag_group("Stage", &["draft".into(), "final".into()])
        .unwrap();
    // Every collection a group can be scoped to today. Add Artifacts here with its scope.
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id,
            scope: [
                TagCollection::Tickets,
                TagCollection::Documents,
                TagCollection::Files,
            ]
            .into(),
        },
        tags: Vec::new(),
    };
    let preview = desk.workspace.preview_ticket_tag_move(&change).unwrap();
    desk.workspace
        .write(
            Some("scope"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    for tag in ["draft", "final"] {
        let edit = ArtifactEdit {
            add_tags: vec![tag.into()],
            ..ArtifactEdit::default()
        };
        desk.workspace.edit_artifact(&v1.id, edit).unwrap();
    }
    assert_eq!(
        desk.workspace.artifact(&v1.id, None).unwrap().tags,
        ["final"]
    );
}
