#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    fs,
    path::{Path, PathBuf},
};

use chrono::{Duration, Utc};
use ticketd_core::{
    Artifact, ArtifactSource, ArtifactType, Error, NewArtifact, NewArtifactMember, Workspace,
    drive::{AttachmentProvider, DriveError, DriveMetadata},
    sync::AttachmentDownload,
};

use crate::support::{old_workspace, sync_desks::desks};

struct Desk {
    dir: tempfile::TempDir,
}

impl Desk {
    fn new() -> (Self, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        (Self { dir }, workspace)
    }

    fn database(&self) -> PathBuf {
        self.dir.path().join("workspace.sqlite3")
    }

    fn payloads(&self) -> PathBuf {
        self.dir.path().join("workspace.sqlite3.attachments")
    }

    fn file(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, contents).unwrap();
        path
    }
}

fn member(role: &str, source: ArtifactSource) -> NewArtifactMember {
    NewArtifactMember {
        name: None,
        role: role.into(),
        source,
    }
}

fn path_member(role: &str, path: &Path) -> NewArtifactMember {
    member(role, ArtifactSource::Path(path.into()))
}

fn design(members: Vec<NewArtifactMember>, primary: Option<&str>) -> NewArtifact {
    NewArtifact {
        title: "Card checkout".into(),
        summary: Some("Before and after".into()),
        artifact_type: ArtifactType::Design,
        members,
        primary: primary.map(str::to_owned),
        agent: Some("lead".into()),
        alternative_of: None,
        note: None,
    }
}

fn handoff(desk: &Desk) -> NewArtifact {
    design(
        vec![
            path_member("before", &desk.file("before.png", "old pixels")),
            path_member("after", &desk.file("after.png", "new pixels")),
            path_member("log", &desk.file("run.log", "raw log")),
        ],
        Some("after.png"),
    )
}

/// Each member's name, role and bytes, read back through export.
fn contents(workspace: &Workspace, artifact: &Artifact) -> Vec<(String, String, String)> {
    let out = tempfile::tempdir().unwrap();
    let folder = out.path().join("export");
    workspace
        .export_artifact(&artifact.id, Some(&artifact.version.id), &folder)
        .unwrap();
    artifact
        .version
        .members
        .iter()
        .map(|member| {
            (
                member.name.clone(),
                member.role.clone(),
                fs::read_to_string(folder.join(&member.name)).unwrap(),
            )
        })
        .collect()
}

fn expected(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    rows.iter()
        .map(|(name, role, bytes)| ((*name).into(), (*role).into(), (*bytes).into()))
        .collect()
}

const HANDOFF: &[(&str, &str, &str)] = &[
    ("before.png", "before", "old pixels"),
    ("after.png", "after", "new pixels"),
    ("run.log", "log", "raw log"),
];

#[test]
fn a_save_records_one_identity_with_a_complete_first_version_that_survives_reopening() {
    let (desk, mut workspace) = Desk::new();
    let saved = workspace.save_artifact("save-1", handoff(&desk)).unwrap();

    assert_eq!(saved.title, "Card checkout");
    assert_eq!(saved.summary.as_deref(), Some("Before and after"));
    assert_eq!(saved.artifact_type, ArtifactType::Design);
    assert_eq!(saved.origin.actor.as_deref(), Some("lead"));
    assert_eq!(saved.current_version_id, saved.version.id);
    assert_eq!(saved.version.number, 1);
    assert_eq!(saved.version.predecessor_id, None);
    assert_eq!(saved.version.primary, "after.png");

    drop(workspace);
    let workspace = Workspace::open(desk.database()).unwrap();
    let read = workspace.artifact(&saved.id, None).unwrap();
    assert_eq!(read, saved);
    assert_eq!(contents(&workspace, &read), expected(HANDOFF));
    let listed = workspace.artifacts(50, 0).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].id.as_str(), listed[0].member_count),
        (saved.id.as_str(), 3)
    );
}

#[test]
fn a_retry_returns_the_first_outcome_and_different_input_is_refused() {
    let (desk, mut workspace) = Desk::new();
    let request = handoff(&desk);
    let saved = workspace.save_artifact("save-1", request.clone()).unwrap();
    assert_eq!(
        workspace.save_artifact("save-1", request.clone()).unwrap(),
        saved
    );
    // A lost reply stays recoverable after a scratch source is gone.
    fs::remove_file(desk.dir.path().join("run.log")).unwrap();
    assert_eq!(
        workspace.save_artifact("save-1", request.clone()).unwrap(),
        saved
    );

    desk.file("after.png", "other pixels");
    for changed in [
        request.clone(),
        NewArtifact {
            title: "Wallet".into(),
            ..request
        },
    ] {
        let error = workspace.save_artifact("save-1", changed).unwrap_err();
        assert!(matches!(error, Error::RequestConflict(_)), "{error}");
    }
    assert_eq!(workspace.artifacts(50, 0).unwrap().len(), 1);
    assert_eq!(workspace.attachments(50, 0).unwrap().len(), 3);
}

#[test]
fn a_failure_on_the_second_member_publishes_nothing_and_the_retry_succeeds() {
    let (desk, mut workspace) = Desk::new();
    let request = handoff(&desk);
    let database = rusqlite::Connection::open(desk.database()).unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER injected_failure BEFORE INSERT ON attachments
             WHEN NEW.original_filename = 'after.png'
             BEGIN SELECT RAISE(ABORT, 'injected'); END;",
        )
        .unwrap();
    let error = workspace
        .save_artifact("save-1", request.clone())
        .unwrap_err();
    assert!(error.to_string().contains("injected"), "{error}");
    assert!(workspace.artifacts(50, 0).unwrap().is_empty());
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
    let leftovers: Vec<_> = fs::read_dir(desk.payloads())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != ".uploads.lock")
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    database
        .execute_batch("DROP TRIGGER injected_failure")
        .unwrap();
    let saved = workspace.save_artifact("save-1", request).unwrap();
    assert_eq!(contents(&workspace, &saved), expected(HANDOFF));
}

#[test]
fn an_unreadable_member_or_an_invalid_primary_saves_nothing() {
    let (desk, mut workspace) = Desk::new();
    let before = path_member("before", &desk.file("before.png", "old"));
    let missing = path_member("after", &desk.dir.path().join("missing.png"));
    let after = path_member("after", &desk.file("after.png", "new"));
    for request in [
        design(vec![before.clone(), missing], Some("before.png")),
        design(vec![before.clone(), after.clone()], None),
        design(vec![before.clone(), after.clone()], Some("cover.png")),
        design(vec![before.clone(), before.clone()], Some("before.png")),
        design(vec![], None),
    ] {
        assert!(workspace.save_artifact("save-1", request).is_err());
    }
    assert!(workspace.artifacts(50, 0).unwrap().is_empty());
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
}

/// An Artifact whose one member is a File that already exists in the Workspace.
fn pinned_file(desk: &Desk, workspace: &mut Workspace) -> (String, Artifact) {
    let file = workspace
        .import_attachment("import", desk.file("cover.png", "cover one"), None)
        .unwrap();
    // A replacement gives the File a revision that a quick second save would coalesce.
    workspace
        .update_attachment_content(&file.id, &desk.file("cover.png", "cover two"), Some("lead"))
        .unwrap();
    let saved = workspace
        .save_artifact(
            "save-1",
            design(
                vec![NewArtifactMember {
                    name: Some("cover.png".into()),
                    role: "cover".into(),
                    source: ArtifactSource::File {
                        id: file.id.clone(),
                        revision: None,
                    },
                }],
                None,
            ),
        )
        .unwrap();
    (file.id, saved)
}

const PINNED: &[(&str, &str, &str)] = &[("cover.png", "cover", "cover two")];

#[test]
fn a_file_saved_without_a_member_name_keeps_its_own() {
    let (desk, mut workspace) = Desk::new();
    let file = workspace
        .import_attachment("import", desk.file("guide.pdf", "guide"), None)
        .unwrap();
    let member = NewArtifactMember {
        name: None,
        role: "primary".into(),
        source: ArtifactSource::File {
            id: file.id,
            revision: None,
        },
    };
    let saved = workspace
        .save_artifact("save-1", design(vec![member], None))
        .unwrap();
    assert_eq!(saved.version.primary, "guide.pdf");
    assert_eq!(
        contents(&workspace, &saved),
        expected(&[("guide.pdf", "primary", "guide")])
    );
}

#[test]
fn a_quick_repeat_save_and_history_expiry_keep_the_pinned_payload() {
    let (desk, mut workspace) = Desk::new();
    let (file, saved) = pinned_file(&desk, &mut workspace);
    let pinned = &saved.version.members[0];

    // Within the ten-minute window a same-author save would normally replace the payload.
    workspace
        .update_attachment_content(&file, &desk.file("cover.png", "cover three"), Some("lead"))
        .unwrap();
    assert_eq!(contents(&workspace, &saved), expected(PINNED));

    let later = (Utc::now() + Duration::days(31)).to_rfc3339();
    workspace
        .expire_attachment_revisions(None, Some(&later))
        .unwrap();
    assert_eq!(contents(&workspace, &saved), expected(PINNED));
    let history = workspace.attachment_history(&file).unwrap();
    let revision = history
        .iter()
        .find(|revision| revision.id == pinned.revision_id)
        .unwrap();
    assert_eq!(revision.expired_at, None);
}

#[test]
fn a_payload_replaced_long_ago_stays_available_to_history_and_the_artifact() {
    let (desk, mut workspace) = Desk::new();
    let (file, saved) = pinned_file(&desk, &mut workspace);
    let long_ago = Utc::now() - Duration::days(31);
    workspace
        .update_attachment_content_at(
            &file,
            &desk.file("cover.png", "cover three"),
            Some("lead"),
            long_ago,
        )
        .unwrap();
    let history = workspace.attachment_history(&file).unwrap();
    let pinned = history
        .iter()
        .find(|revision| revision.id == saved.version.members[0].revision_id)
        .unwrap();
    assert!(!pinned.current);
    assert_eq!(pinned.expired_at, None);
    workspace
        .expire_attachment_revisions(Some(&file), None)
        .unwrap();
    assert_eq!(contents(&workspace, &saved), expected(PINNED));
}

#[test]
fn files_held_by_a_version_cannot_be_cleaned_up_or_purged() {
    let (desk, mut workspace) = Desk::new();
    let saved = workspace.save_artifact("save-1", handoff(&desk)).unwrap();
    for member in &saved.version.members {
        let usage = workspace.attachment_usage(&member.file_id).unwrap();
        assert!(!usage.eligible);
        assert_eq!(usage.protections[0].kind, "artifact_member");
        assert_eq!(usage.protections[0].owner, saved.id);
        assert!(workspace.quarantine_attachment(&member.file_id).is_err());
        assert!(workspace.purge_attachment(&member.file_id).is_err());
    }
    let unused = workspace
        .search_attachments(&ticketd_core::AttachmentQuery {
            state: ticketd_core::AttachmentState::Unused,
            limit: 50,
            ..Default::default()
        })
        .unwrap();
    assert!(unused.is_empty());
    // Editing a source after the save changes nothing.
    desk.file("after.png", "rewritten");
    assert_eq!(contents(&workspace, &saved), expected(HANDOFF));
}

#[test]
fn a_live_external_file_is_refused_until_a_copy_is_saved() {
    struct Selected;
    impl AttachmentProvider for Selected {
        fn metadata(&self, id: &str, _: Option<&str>) -> Result<DriveMetadata, DriveError> {
            Ok(DriveMetadata {
                id: id.into(),
                name: "Live plan".into(),
                mime_type: "application/vnd.google-apps.document".into(),
                size_bytes: None,
                web_url: format!("https://docs.google.com/document/d/{id}/edit"),
                resource_key: None,
            })
        }
    }
    let (desk, mut workspace) = Desk::new();
    let file = workspace
        .reference_drive_file(
            &uuid::Uuid::new_v4().to_string(),
            "live-doc",
            None,
            &Selected,
        )
        .unwrap();
    let live = NewArtifactMember {
        name: Some("plan.txt".into()),
        role: "plan".into(),
        source: ArtifactSource::File {
            id: file.id,
            revision: None,
        },
    };
    let error = workspace
        .save_artifact("save-1", design(vec![live], None))
        .unwrap_err();
    assert!(error.to_string().contains("managed snapshot"), "{error}");
    assert!(workspace.artifacts(50, 0).unwrap().is_empty());
    let copy = path_member("plan", &desk.file("plan.txt", "downloaded"));
    workspace
        .save_artifact("save-2", design(vec![copy], None))
        .unwrap();
}

#[test]
fn a_portable_backup_restores_the_complete_version_and_refuses_a_lost_payload() {
    let (desk, mut workspace) = Desk::new();
    let (file, saved) = pinned_file(&desk, &mut workspace);
    let package = workspace.save_artifact("save-2", handoff(&desk)).unwrap();
    // The pinned payload is now historical, not the File's current one.
    workspace
        .update_attachment_content(&file, &desk.file("cover.png", "cover three"), Some("other"))
        .unwrap();
    let backup = desk.dir.path().join("portable.ticketd-backup");
    workspace.backup(&backup).unwrap();

    let target = tempfile::tempdir().unwrap();
    let database = target.path().join("restored.sqlite3");
    Workspace::restore(&database, &backup).unwrap();
    let restored = Workspace::open(&database).unwrap();
    for (before, rows) in [(&saved, PINNED), (&package, HANDOFF)] {
        let read = restored.artifact(&before.id, None).unwrap();
        assert_eq!(&read, before);
        assert_eq!(contents(&restored, &read), expected(rows));
    }

    let pinned = &saved.version.members[0];
    fs::remove_file(desk.payloads().join(format!(
        "revision-{file}-{}/bytes/cover.png",
        pinned.payload_id
    )))
    .unwrap();
    assert!(
        workspace
            .export_artifact(&saved.id, None, desk.dir.path().join("partial"))
            .unwrap_err()
            .to_string()
            .contains("cover.png")
    );
    assert!(!desk.dir.path().join("partial").exists());
    let error = workspace
        .backup(desk.dir.path().join("incomplete.ticketd-backup"))
        .unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
}

#[test]
fn a_later_sync_cannot_release_the_payload_a_version_opens() {
    let desks = desks();
    let (mut first, _, file) = desks.uploaded("first");
    let mut second = desks.joined("second", AttachmentDownload::Automatic);
    let folder = tempfile::tempdir().unwrap();
    let notes = |contents: &str| {
        let path = folder.path().join("notes.txt");
        fs::write(&path, contents).unwrap();
        path
    };
    first
        .update_attachment_content(&file, &notes("reviewed"), Some("lead"))
        .unwrap();
    first.sync_now(&desks.remote).unwrap();
    second.sync_now(&desks.remote).unwrap();
    let source = ArtifactSource::File {
        id: file.clone(),
        revision: None,
    };
    let saved = second
        .save_artifact(
            "save-1",
            design(
                vec![NewArtifactMember {
                    name: Some("notes.txt".into()),
                    role: "notes".into(),
                    source,
                }],
                None,
            ),
        )
        .unwrap();

    // The first desktop knows nothing about the Artifact and replaces that payload.
    first
        .update_attachment_content(&file, &notes("coalesced"), Some("lead"))
        .unwrap();
    first.sync_now(&desks.remote).unwrap();
    second.sync_now(&desks.remote).unwrap();
    let later = (Utc::now() + Duration::days(31)).to_rfc3339();
    second
        .expire_attachment_revisions(None, Some(&later))
        .unwrap();
    assert_eq!(second.attachment(&file).unwrap().size_bytes, Some(9));
    assert_eq!(
        contents(&second, &saved),
        expected(&[("notes.txt", "notes", "reviewed")])
    );
}

#[test]
fn a_save_that_stopped_before_commit_is_removed_without_touching_saved_versions() {
    let (desk, mut workspace) = Desk::new();
    let saved = workspace.save_artifact("save-1", handoff(&desk)).unwrap();
    // What a process that died between publishing a member and committing leaves behind.
    let abandoned = desk.payloads().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(abandoned.join("bytes")).unwrap();
    fs::write(abandoned.join("bytes/after.png"), "half saved").unwrap();
    fs::write(abandoned.join(".ticketd-artifact-pending"), "").unwrap();

    assert_eq!(workspace.attachments(50, 0).unwrap().len(), 3);
    assert!(!abandoned.exists());
    assert_eq!(contents(&workspace, &saved), expected(HANDOFF));
}

#[test]
fn a_workspace_from_before_artifacts_upgrades_with_its_files_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let file = old_workspace::workspace_with_attachment(&database, 135, "old.txt", b"legacy");

    let mut workspace = Workspace::open(&database).unwrap();
    assert!(workspace.artifacts(50, 0).unwrap().is_empty());
    assert!(workspace.attachment_usage(&file).unwrap().eligible);
    let saved = workspace
        .save_artifact(
            "save-1",
            design(
                vec![NewArtifactMember {
                    name: Some("old.txt".into()),
                    role: "original".into(),
                    source: ArtifactSource::File {
                        id: file.clone(),
                        revision: None,
                    },
                }],
                None,
            ),
        )
        .unwrap();
    assert_eq!(saved.version.members[0].file_id, file);
    assert_eq!(
        contents(&workspace, &saved),
        expected(&[("old.txt", "original", "legacy")])
    );
}
