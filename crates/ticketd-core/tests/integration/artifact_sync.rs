//! Artifacts through Workspace sync on the fake storage, Google Drive and S3: the whole
//! history with its exact contents, payloads before references, and interrupted transfers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use std::{fs, io::Cursor, path::Path};

use ticketd_core::drive::DriveRemote;
use ticketd_core::s3::S3Remote;
use ticketd_core::sync::remote::*;
use ticketd_core::sync::{AttachmentDownload, S3Binding, SyncNoticeKind};
use ticketd_core::{
    Artifact, ArtifactGroupingPlan, ArtifactRevision, ArtifactSource, ArtifactSuggestionScope,
    ArtifactType, NewArtifact, NewArtifactMember, SyncRecord, UndoStatus, Workspace,
};

use crate::support::drive_sim::{DriveSim, Vault};
use crate::support::s3_sim;
use crate::support::s3_sim::{FakeCredentials, S3Sim};
use crate::support::sync_desks::desks;

fn member(role: &str, directory: &Path, name: &str, contents: &str) -> NewArtifactMember {
    let path = directory.join(name);
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: None,
        role: role.into(),
        source: ArtifactSource::Path(path),
    }
}

fn design(members: Vec<NewArtifactMember>, primary: &str) -> NewArtifact {
    NewArtifact {
        title: "Card checkout".into(),
        summary: Some("Before and after".into()),
        artifact_type: ArtifactType::Design,
        members,
        primary: Some(primary.into()),
        agent: Some("lead".into()),
        alternative_of: None,
        note: None,
    }
}

/// An Artifact of a new File and a File whose first revision was replaced afterwards.
fn handoff(workspace: &mut Workspace, directory: &Path) -> Artifact {
    let notes = workspace
        .import_attachment_bytes("notes-1", "notes.txt", b"reviewed notes", |_, _| true)
        .unwrap();
    let mut new = design(
        vec![
            member("screen", directory, "pay.png", "pay pixels"),
            NewArtifactMember {
                name: Some("notes.txt".into()),
                role: "notes".into(),
                source: ArtifactSource::File {
                    id: notes.id.clone(),
                    revision: None,
                },
            },
        ],
        "pay.png",
    );
    let saved = workspace.save_artifact("save-1", new.clone()).unwrap();
    let later = directory.join("notes.txt");
    fs::write(&later, "rewritten notes").unwrap();
    workspace
        .update_attachment_content(&notes.id, &later, None)
        .unwrap();
    new.members.clear();
    saved
}

fn contents(workspace: &Workspace, id: &str, version: Option<&str>) -> Vec<(String, String)> {
    let out = tempfile::tempdir().unwrap();
    let folder = out.path().join("export");
    let artifact = workspace.export_artifact(id, version, &folder).unwrap();
    artifact
        .version
        .members
        .iter()
        .map(|member| {
            (
                member.name.clone(),
                fs::read_to_string(folder.join(&member.name)).unwrap(),
            )
        })
        .collect()
}

fn expected() -> Vec<(String, String)> {
    vec![
        ("pay.png".into(), "pay pixels".into()),
        ("notes.txt".into(), "reviewed notes".into()),
    ]
}

fn reaches_independent_workspaces(
    origin_remote: &dyn RemoteStorage,
    reader_remote: &dyn RemoteStorage,
    connect: impl Fn(&mut Workspace),
) {
    let directory = tempfile::tempdir().unwrap();
    let desk = |name: &str| {
        let mut workspace = Workspace::open(directory.path().join(name)).unwrap();
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        connect(&mut workspace);
        workspace
    };
    let sync = |workspace: &mut Workspace, remote: &dyn RemoteStorage| {
        let status = workspace.sync_now(remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
        assert_eq!(workspace.sync_notices().unwrap(), []);
    };
    let mut origin = desk("Studio desktop");
    origin
        .sync_upload_workspace(origin_remote, "Artifacts")
        .unwrap();
    let saved = handoff(&mut origin, directory.path());
    sync(&mut origin, origin_remote);

    let folder = reader_remote.folders().unwrap().remove(0).id;
    let (mut reader, _) = desk("Reader desktop")
        .sync_download_workspace(reader_remote, &folder)
        .unwrap();
    sync(&mut reader, reader_remote);

    assert_eq!(reader.artifact(&saved.id, None).unwrap(), saved);
    assert_eq!(contents(&reader, &saved.id, None), expected());
    assert_eq!(reader.dirty_records().unwrap(), []);
    // The received payload is kept on this desktop too.
    let notes = &saved.version.members[1];
    let history = reader.attachment_history(&notes.file_id).unwrap();
    assert!(
        history
            .iter()
            .any(|revision| revision.id == notes.revision_id && revision.expired_at.is_none()),
        "{history:?}"
    );

    // The record file names members by content, never by where they were on the disk.
    let listed = reader_remote.list(&folder).unwrap();
    let file = listed
        .iter()
        .find(|file| file.key == RemoteKey::new(RemoteKind::Artifact, &saved.id))
        .unwrap();
    let mut wire = Vec::new();
    reader_remote
        .download(&folder, &file.key, &file.version, &mut wire)
        .unwrap();
    let wire = String::from_utf8(wire).unwrap();
    assert!(wire.contains("format: 17\n"), "{wire}");
    assert!(!wire.contains(directory.path().to_str().unwrap()), "{wire}");
    assert!(SyncRecord::parse(&wire).is_ok());
    assert!(SyncRecord::parse(&wire.replace("format: 17\n", "format: 99\n")).is_err());

    // A backup of the receiving Workspace restores the whole history.
    let backup = directory.path().join("reader.ticketd-backup");
    reader.backup(&backup).unwrap();
    let restored = directory.path().join("restored.sqlite3");
    drop(Workspace::open(&restored).unwrap());
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(restored).unwrap();
    assert_eq!(restored.artifact(&saved.id, None).unwrap(), saved);
    assert_eq!(contents(&restored, &saved.id, None), expected());
}

#[test]
fn an_artifact_reaches_another_workspace_through_the_fake_storage() {
    let remote = FakeRemote::new();
    reaches_independent_workspaces(&remote, &remote.clone(), |workspace| {
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
    });
}

#[test]
fn an_artifact_reaches_another_workspace_through_drive() {
    let sim = DriveSim::default();
    let connection = uuid::Uuid::new_v4().to_string();
    let a = DriveRemote::new(&connection, &Vault, &sim);
    let b = DriveRemote::new(&connection, &Vault, &sim);
    reaches_independent_workspaces(&a, &b, |workspace| {
        workspace
            .sync_connect(&connection, "test@example.com")
            .unwrap();
    });
}

#[test]
fn an_artifact_reaches_another_workspace_through_s3() {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let a = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let b = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let target = s3_sim::target();
    let binding = S3Binding {
        bucket: target.bucket().into(),
        prefix: "ticketd/".into(),
        profile: "test".into(),
        aws_cli_path: None,
        endpoint: Some(target.endpoint().unwrap_or_default().to_owned()),
    };
    reaches_independent_workspaces(&a, &b, |workspace| {
        workspace
            .sync_connect_s3(&binding, "arn:aws:iam::123456789012:user/ticketd")
            .unwrap();
    });
}

#[test]
fn no_record_names_a_payload_that_is_not_stored_and_a_retry_finishes_the_transfer() {
    // Fail each write of the run in turn, until a run has no write left to fail.
    for nth in 1.. {
        let desks = desks();
        let mut origin = desks.desk("A");
        origin.sync_upload_workspace(&desks.remote, "Test").unwrap();
        origin.sync_now(&desks.remote).unwrap();
        let saved = handoff(&mut origin, desks.directory.path());
        let writes = |remote: &FakeRemote| {
            let calls = remote.calls();
            calls.iter().filter(|op| **op == RemoteOp::Write).count()
        };
        let before = writes(&desks.remote);
        desks
            .remote
            .fail(RemoteOp::Write, nth, RemoteError::Other("cut off".into()));
        origin.sync_now(&desks.remote).unwrap();
        // Past the run's last write: every write of it has been failed once.
        if writes(&desks.remote) - before < nth {
            assert!(nth > saved.version.members.len(), "{nth}");
            break;
        }
        let folder = desks.folder();
        let stored: Vec<_> = desks
            .remote
            .list(&folder)
            .unwrap()
            .into_iter()
            .map(|file| file.key)
            .collect();
        if stored.contains(&RemoteKey::new(RemoteKind::Artifact, &saved.id)) {
            for member in &saved.version.members {
                assert!(
                    stored.contains(&RemoteKey::new(RemoteKind::Attachment, &member.payload_id)),
                    "write {nth}: {member:?}"
                );
            }
        }
        origin.sync_now(&desks.remote).unwrap();
        let mut reader = desks.joined("B", AttachmentDownload::Automatic);
        reader.sync_now(&desks.remote).unwrap();
        assert_eq!(
            contents(&reader, &saved.id, None),
            expected(),
            "write {nth}"
        );
        assert!(nth < 20);
    }
}

#[test]
fn a_member_that_fails_to_download_is_named_and_can_be_retried() {
    let desks = desks();
    let mut origin = desks.desk("A");
    origin.sync_upload_workspace(&desks.remote, "Test").unwrap();
    let saved = handoff(&mut origin, desks.directory.path());
    origin.sync_now(&desks.remote).unwrap();

    let screen = &saved.version.members[0];
    let mut reader = desks.joined("B", AttachmentDownload::OnOpen);
    reader.sync_now(&desks.remote).unwrap();
    // The history arrived complete; its contents did not.
    assert_eq!(reader.artifact(&saved.id, None).unwrap(), saved);
    let out = desks.directory.path().join("out");
    let error = reader
        .export_artifact(&saved.id, None, &out)
        .unwrap_err()
        .to_string();
    assert!(error.contains("pay.png"), "{error}");
    assert!(!out.exists());

    desks.remote.fail_download_for(
        RemoteKey::new(RemoteKind::Attachment, &screen.payload_id),
        RemoteError::Other("offline".into()),
    );
    reader
        .download_artifact(&desks.remote, &saved.id, None)
        .unwrap();
    assert!(reader.export_artifact(&saved.id, None, &out).is_err());
}

/// The shared manifest need not name every stored payload: a newer ticketd can write a File
/// history this one cannot read. A desktop without the contents then asks the storage.
#[test]
fn a_stored_payload_the_manifest_does_not_name_holds_no_edit_back() {
    let desks = desks();
    let mut origin = desks.desk("A");
    origin.sync_upload_workspace(&desks.remote, "Test").unwrap();
    let notes = origin
        .import_attachment_bytes("notes-1", "notes.txt", b"draft", |_, _| true)
        .unwrap();
    let reviewed = desks.directory.path().join("notes.txt");
    fs::write(&reviewed, "reviewed notes").unwrap();
    origin
        .update_attachment_content(&notes.id, &reviewed, None)
        .unwrap();
    let member = NewArtifactMember {
        name: Some("notes.txt".into()),
        role: "notes".into(),
        source: ArtifactSource::File {
            id: notes.id.clone(),
            revision: None,
        },
    };
    let saved = origin
        .save_artifact("save-1", design(vec![member], "notes.txt"))
        .unwrap();
    origin.sync_now(&desks.remote).unwrap();
    let mut reader = desks.joined("B", AttachmentDownload::OnOpen);
    reader.sync_now(&desks.remote).unwrap();

    let files = RemoteKey::new(RemoteKind::Devices, "attachments");
    let (version, manifest) = desks.file(&files);
    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert!(manifest["histories"][&notes.id].is_object());
    manifest["histories"][&notes.id] = serde_json::json!({ "written by": "a newer ticketd" });
    desks
        .remote
        .write(
            &desks.folder(),
            &files,
            "attachments.json",
            Some(&version),
            &mut Cursor::new(manifest.to_string().into_bytes()),
        )
        .unwrap();
    reader.set_artifact_favorite(&saved.id, true).unwrap();
    reader.sync_now(&desks.remote).unwrap();

    assert_eq!(reader.sync_notices().unwrap(), []);
    assert_eq!(reader.dirty_records().unwrap(), []);
    origin.sync_now(&desks.remote).unwrap();
    assert!(origin.artifact(&saved.id, None).unwrap().favorite);
}

#[test]
fn a_skipped_member_is_no_longer_reported_once_it_arrives() {
    let desks = desks();
    let mut origin = desks.desk("A");
    origin.sync_upload_workspace(&desks.remote, "Test").unwrap();
    let saved = handoff(&mut origin, desks.directory.path());
    origin.sync_now(&desks.remote).unwrap();
    let mut reader = desks.joined("B", AttachmentDownload::OnOpen);
    reader.sync_now(&desks.remote).unwrap();
    let folder = desks.folder();
    let [screen, notes] = [0, 1].map(|index| {
        RemoteKey::new(
            RemoteKind::Attachment,
            &saved.version.members[index].payload_id,
        )
    });
    let mut skipped = || {
        reader
            .download_artifact(&desks.remote, &saved.id, None)
            .unwrap();
        let mut paths: Vec<_> = reader
            .sync_notices()
            .unwrap()
            .into_iter()
            .map(|notice| match notice.notice {
                SyncNoticeKind::UnreadableFile { path, .. } => path,
                other => panic!("{other:?}"),
            })
            .collect();
        paths.sort();
        paths
    };

    assert!(desks.remote.remove_file(&folder, &screen));
    assert!(desks.remote.remove_file(&folder, &notes));
    assert_eq!(skipped(), ["artifacts/notes.txt", "artifacts/pay.png"]);
    assert!(desks.remote.restore_file(&folder, &screen));
    assert_eq!(skipped(), ["artifacts/notes.txt"]);
    assert!(desks.remote.restore_file(&folder, &notes));
    assert_eq!(skipped(), Vec::<String>::new());
    assert_eq!(contents(&reader, &saved.id, None), expected());
}

#[test]
fn an_artifact_listed_before_its_files_waits_for_them() {
    let desks = desks();
    let mut origin = desks.desk("A");
    origin.sync_upload_workspace(&desks.remote, "Test").unwrap();
    origin.sync_now(&desks.remote).unwrap();
    let mut reader = desks.joined("B", AttachmentDownload::Automatic);
    reader.sync_now(&desks.remote).unwrap();
    let files = RemoteKey::new(RemoteKind::Devices, "attachments");

    // A listing read while the other desktop was uploading can hold the Artifact alone.
    let saved = handoff(&mut origin, desks.directory.path());
    origin.sync_now(&desks.remote).unwrap();
    desks
        .remote
        .omit_from_next_listing(std::slice::from_ref(&files));
    reader.sync_now(&desks.remote).unwrap();
    assert!(reader.artifact(&saved.id, None).is_err());
    assert_eq!(reader.sync_notices().unwrap(), []);
    reader.sync_now(&desks.remote).unwrap();
    assert_eq!(reader.artifact(&saved.id, None).unwrap(), saved);
    assert_eq!(contents(&reader, &saved.id, None), expected());

    // The same for a new version: the one already here stays until all of it arrived,
    // and what the person did meanwhile is kept.
    let revision = ArtifactRevision {
        expected_version_id: saved.version.id.clone(),
        members: vec![member("screen", desks.directory.path(), "paid.png", "paid")],
        primary: Some("paid.png".into()),
        agent: Some("lead".into()),
        note: None,
    };
    let revised = origin
        .revise_artifact("save-2", &saved.id, revision)
        .unwrap()
        .artifact
        .version;
    let folder = desks.remote.folders().unwrap().remove(0).id;
    let before = desks.remote.stored_versions(&folder)[&files].clone();
    origin.sync_now(&desks.remote).unwrap();
    desks.remote.age_in_next_listing(files, &before);
    reader.sync_now(&desks.remote).unwrap();
    assert_eq!(reader.artifact(&saved.id, None).unwrap(), saved);
    reader.set_artifact_favorite(&saved.id, true).unwrap();
    reader.sync_now(&desks.remote).unwrap();
    let received = reader.artifact(&saved.id, None).unwrap();
    assert_eq!(received.version, revised);
    assert_eq!(reader.sync_notices().unwrap(), []);
    origin.sync_now(&desks.remote).unwrap();
    assert_eq!(origin.artifact(&saved.id, None).unwrap(), received);
    assert_eq!(origin.dirty_records().unwrap(), []);
}

#[test]
fn a_desktop_that_has_not_downloaded_a_version_can_still_be_backed_up() {
    let desks = desks();
    let mut origin = desks.desk("A");
    origin.sync_upload_workspace(&desks.remote, "Test").unwrap();
    let saved = handoff(&mut origin, desks.directory.path());
    origin.sync_now(&desks.remote).unwrap();

    let mut reader = desks.joined("B", AttachmentDownload::OnOpen);
    reader.sync_now(&desks.remote).unwrap();
    let backup = desks.directory.path().join("reader.ticketd-backup");
    reader.backup(&backup).unwrap();

    // The restored Workspace still knows the version.
    let restored = desks.directory.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(restored.artifact(&saved.id, None).unwrap(), saved);
    reader
        .download_artifact(&desks.remote, &saved.id, None)
        .unwrap();
    assert_eq!(contents(&reader, &saved.id, None), expected());

    // Once downloaded, the contents are part of every backup again.
    let complete = desks.directory.path().join("complete.ticketd-backup");
    reader.backup(&complete).unwrap();
    let copy = desks.directory.path().join("copy.sqlite3");
    Workspace::restore(&copy, &complete).unwrap();
    assert_eq!(
        contents(&Workspace::open(&copy).unwrap(), &saved.id, None),
        expected()
    );
}

#[test]
fn a_grouped_artifact_syncs_with_its_history_and_undo_reaches_the_other_desktop() {
    let remote = FakeRemote::new();
    let directory = tempfile::tempdir().unwrap();
    let desk = |name: &str| {
        let mut workspace = Workspace::open(directory.path().join(name)).unwrap();
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
        workspace
    };
    let sync = |workspace: &mut Workspace| {
        let status = workspace.sync_now(&remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
        assert_eq!(workspace.sync_notices().unwrap(), []);
    };
    let mut origin = desk("Studio desktop");
    origin.sync_upload_workspace(&remote, "Artifacts").unwrap();
    let ticket = origin.create_ticket("Checkout").unwrap().reference;
    for (request, name, contents) in [("a", "pay.txt", "one"), ("b", "pay-v2.txt", "two")] {
        let file = origin
            .import_attachment_bytes(request, name, contents.as_bytes(), |_, _| true)
            .unwrap();
        origin
            .set_ticket_attachment(&ticket, &file.id, true)
            .unwrap();
    }
    let proposals = origin
        .suggest_artifact_groups(&ArtifactSuggestionScope::Workspace)
        .unwrap()
        .proposals;
    let grouped = origin
        .confirm_artifact_groups("group-1", ArtifactGroupingPlan { proposals }, None)
        .unwrap();
    let id = grouped.groups[0].artifact_id.clone().unwrap();
    sync(&mut origin);

    let folder = remote.folders().unwrap().remove(0).id;
    let (mut reader, _) = desk("Reader desktop")
        .sync_download_workspace(&remote, &folder)
        .unwrap();
    sync(&mut reader);
    // A linear history: the other desktop has one current version and nothing to choose.
    let saved = origin.artifact(&id, None).unwrap();
    assert_eq!(saved.version.number, 2);
    assert_eq!(reader.artifact(&id, None).unwrap(), saved);
    assert_eq!(
        contents(&reader, &id, None),
        vec![("pay-v2.txt".into(), "two".into())]
    );

    let undone = origin
        .undo_artifact_grouping(&grouped.grouping_id.unwrap())
        .unwrap();
    assert_eq!(undone.artifacts[0].status, UndoStatus::Removed);
    sync(&mut origin);
    sync(&mut reader);
    sync(&mut origin);
    assert!(origin.artifact(&id, None).is_err());
    assert_eq!(origin.dirty_records().unwrap(), []);
    assert!(reader.artifact(&id, None).is_err());
}
