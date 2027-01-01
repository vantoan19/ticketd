//! Sync setup, the device registry, Attachment transfer, recovery states and
//! the status model, through the shared-core interface against the fake storage.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use std::io::Cursor;
use std::path::PathBuf;

use ticketd_core::{
    BatchOperation, Error, TicketPatch, Workspace,
    sync::{
        AttachmentAvailabilityState, AttachmentDownload, RecordKind, S3Binding, SyncConnection,
        SyncDirection, SyncFolder, SyncNoticeKind, SyncProvider, SyncRecovery, SyncRecoveryAction,
        SyncState, SyncStatus,
        remote::{
            FakeRemote, RemoteError, RemoteFolder, RemoteKey, RemoteKind, RemoteOp, RemoteStorage,
        },
    },
};

use crate::support::sync_desks::{BYTES, Desks, desks};

fn retitle(workspace: &mut Workspace, reference: &str, title: &str) {
    workspace
        .change_ticket(
            reference,
            TicketPatch {
                title: Some(title.into()),
                ..Default::default()
            },
        )
        .unwrap();
}

fn unreadable(workspace: &Workspace) -> Vec<String> {
    workspace
        .sync_notices()
        .unwrap()
        .into_iter()
        .map(|notice| match notice.notice {
            SyncNoticeKind::UnreadableFile { path, .. } => path,
            other => format!("{other:?}"),
        })
        .collect()
}

fn unreadable_reasons(workspace: &Workspace) -> Vec<String> {
    workspace
        .sync_notices()
        .unwrap()
        .into_iter()
        .map(|notice| match notice.notice {
            SyncNoticeKind::UnreadableFile { reason, .. } => reason,
            other => format!("{other:?}"),
        })
        .collect()
}

fn titles(workspace: &Workspace) -> Vec<String> {
    workspace
        .list_tickets()
        .unwrap()
        .into_iter()
        .map(|ticket| ticket.title)
        .collect()
}

fn fresh_automatic_reader(desks: &Desks, desktop: &str) -> Workspace {
    let mut folders = desks.remote.folders().unwrap();
    assert_eq!(folders.len(), 1);
    let RemoteFolder { id, name } = folders.pop().unwrap();
    desks.empty_peer(desktop, &SyncFolder { id, name })
}

#[test]
fn empty_peer_matches_a_real_download_before_the_first_sync() {
    let desks = desks();
    let mut sender = desks.desk("Sender");
    sender.create_ticket("Shared").unwrap();
    sender
        .sync_upload_workspace(&desks.remote, "Shared")
        .unwrap();
    assert_eq!(sender.sync_now(&desks.remote).unwrap().recovery, None);

    let mut downloaded = desks.joined("Downloaded", AttachmentDownload::Automatic);
    let mut peer = fresh_automatic_reader(&desks, "Seeded");
    assert_eq!(
        peer.sync_status().unwrap(),
        downloaded.sync_status().unwrap()
    );
    assert_eq!(
        peer.attachment_workspace_id().unwrap(),
        downloaded.attachment_workspace_id().unwrap()
    );
    for (reader, name) in [(&mut downloaded, "Downloaded"), (&mut peer, "Seeded")] {
        let settings = reader.sync_settings().unwrap();
        assert_eq!(
            (
                settings.desktop_name.as_str(),
                settings.poll_interval_secs,
                settings.attachment_download
            ),
            (name, 60, AttachmentDownload::Automatic),
        );
        assert!(titles(reader).is_empty());
        assert_eq!(reader.sync_now(&desks.remote).unwrap().recovery, None);
        assert_eq!(titles(reader), ["Shared"]);
    }
    assert_ne!(
        peer.device_code().unwrap(),
        downloaded.device_code().unwrap()
    );
    peer.create_ticket("Local only").unwrap();
    assert_eq!(titles(&downloaded), ["Shared"]);
}

#[test]
fn a_new_upload_has_a_distinct_name_from_existing_workspaces() {
    let desks = desks();
    let existing = [
        ("existing-workspace", "ticketd Workspace"),
        ("existing-workspace-2", "ticketd Workspace (2)"),
        ("existing-workspace-4", "ticketd Workspace (4)"),
    ];
    for (id, name) in existing {
        desks.remote.ensure_folder(id, name).unwrap();
    }
    let mut desk = desks.desk("Desk A");

    let status = desk
        .sync_upload_workspace(&desks.remote, "ticketd Workspace")
        .unwrap();
    let uploaded = status.folder.unwrap();
    assert_eq!(uploaded.name, "ticketd Workspace (3)");
    desk.sync_now(&desks.remote).unwrap();

    let mut another = desks.desk("Desk B");
    let next = another
        .sync_upload_workspace(&desks.remote, "ticketd Workspace")
        .unwrap()
        .folder
        .unwrap();
    assert_eq!(next.name, "ticketd Workspace (5)");
    assert_ne!(uploaded.id, next.id);
    let folders = desks.remote.folders().unwrap();
    assert_eq!(folders.len(), 5);
    for (id, name) in existing {
        assert_eq!(
            folders.iter().find(|folder| folder.id == id).unwrap().name,
            name
        );
    }
    for uploaded in [uploaded, next] {
        assert!(
            folders
                .iter()
                .any(|folder| { folder.id == uploaded.id && folder.name == uploaded.name })
        );
    }
    assert_eq!(
        another
            .sync_setup_options(&desks.remote)
            .unwrap()
            .existing
            .len(),
        5
    );
}

#[test]
fn uploading_again_keeps_the_existing_folder_identity_and_name() {
    let desks = desks();
    let (mut desk, reference, _) = desks.uploaded("Desk A");
    let original = desk.sync_status().unwrap().folder.unwrap();
    desk.sync_disconnect().unwrap();
    desk.sync_connect("connection-1", "person@example.com")
        .unwrap();

    let status = desk
        .sync_upload_workspace(&desks.remote, "A different requested name")
        .unwrap();
    assert_eq!(status.folder.unwrap(), original);
    desk.sync_now(&desks.remote).unwrap();
    assert_eq!(desks.remote.folders().unwrap().len(), 1);
    assert_eq!(desk.show_ticket(&reference).unwrap().title, "Login");
}

#[test]
fn a_workspace_is_uploaded_to_its_own_folder_and_another_desk_replaces_its_own_with_it() {
    let desks = desks();
    let a = desks.desk("Desk A");
    let choosing = a.sync_status().unwrap();
    assert_eq!(choosing.connection, SyncConnection::Choosing);
    assert_eq!(choosing.account.as_deref(), Some("person@example.com"));
    assert_eq!(choosing.state, SyncState::SavedLocally);
    drop(a);

    let (a, reference, attachment) = desks.uploaded("Desk A");
    let status = a.sync_status().unwrap();
    assert_eq!(status.connection, SyncConnection::Connected);
    assert_eq!(status.folder.unwrap().name, "ticketd Home");
    assert_eq!(status.state, SyncState::Uploaded);
    assert!(status.last_synced_at.is_some());
    assert_eq!((status.pending_uploads, status.first_sync), (vec![], None));

    // The other desk has work of its own, and sees what the storage holds.
    let mut b = desks.desk("Desk B");
    b.create_ticket("Only on desk B").unwrap();
    let options = b.sync_setup_options(&desks.remote).unwrap();
    assert_eq!((options.local.tickets, options.existing.len()), (1, 1));
    let existing = &options.existing[0];
    assert_eq!(existing.folder_name, "ticketd Home");
    assert_eq!(
        (
            existing.counts.tickets,
            existing.counts.attachments,
            existing.devices
        ),
        (1, 1, 1)
    );
    assert_eq!(existing.last_synced_by.as_deref(), Some("Desk A"));
    assert!(existing.last_synced_at.is_some());

    let (mut b, safety) = b
        .sync_download_workspace(&desks.remote, &existing.folder_id)
        .unwrap();
    // Nothing is merged: its own work is in the safety backup only.
    assert!(safety.is_some_and(|path| path.is_file()));
    assert_eq!(titles(&b), Vec::<String>::new());
    let status = b.sync_status().unwrap();
    assert_eq!(status.connection, SyncConnection::Connected);
    assert_eq!(status.account.as_deref(), Some("person@example.com"));
    assert_eq!(
        status.first_sync.unwrap().direction,
        SyncDirection::Download
    );
    assert_eq!(b.sync_settings().unwrap().desktop_name, "Desk B");

    let status = b.sync_now(&desks.remote).unwrap();
    assert_eq!(
        (status.state, status.first_sync),
        (SyncState::Uploaded, None)
    );
    assert_eq!(titles(&b), ["Login"]);
    // Both desks started with the same device code; the one joining took another.
    assert_ne!(b.device_code().unwrap(), a.device_code().unwrap());
    assert_eq!(
        a.sync_setup_options(&desks.remote).unwrap().existing[0].devices,
        2
    );

    // The Attachment arrived with its bytes, attached and linked as on desk A.
    let attached = b.ticket_attachments(&reference).unwrap();
    assert_eq!(attached.len(), 1);
    assert_eq!(
        (attached[0].id.as_str(), attached[0].display_name.as_str()),
        (attachment.as_str(), "notes.txt")
    );
    assert_eq!(
        std::fs::read(b.attachment_open_path(&attachment).unwrap()).unwrap(),
        BYTES
    );
    let uri = a.attachment_uri(&attachment).unwrap();
    assert_eq!(b.resolve_attachment_uri(&uri).unwrap().id, attachment);
    assert!(b.show_ticket(&reference).unwrap().body.contains(&uri));
    assert_eq!(b.sync_notices().unwrap(), []);
    assert_eq!(b.sync_now(&desks.remote).unwrap().pending_uploads, []);

    // Disconnecting forgets the folder and nothing else.
    let status = b.sync_disconnect().unwrap();
    assert_eq!(status.connection, SyncConnection::NotConnected);
    assert_eq!(titles(&b), ["Login"]);
    assert_eq!(desks.remote.folders().unwrap().len(), 1);
    assert!(matches!(b.sync_now(&desks.remote), Err(Error::Sync(_))));
}

#[test]
fn a_saved_change_is_pending_until_the_next_run_uploads_it() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");

    let id = a
        .change_ticket(
            &reference,
            TicketPatch {
                title: Some("Sign in".into()),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let extra = a
        .import_attachment_bytes("request-2", "more.txt", b"more", |_, _| true)
        .unwrap()
        .id;

    let status = a.sync_status().unwrap();
    assert_eq!(status.state, SyncState::UploadPending);
    let pending: Vec<_> = status
        .pending_uploads
        .iter()
        .map(|item| {
            (
                item.kind,
                item.id.as_str(),
                item.reference.as_deref(),
                item.title.as_str(),
                item.size_bytes,
            )
        })
        .collect();
    assert_eq!(
        pending,
        [
            (
                RecordKind::Ticket,
                id.as_str(),
                Some(reference.as_str()),
                "Sign in",
                None,
            ),
            (
                RecordKind::Attachment,
                extra.as_str(),
                None,
                "more.txt",
                Some(4)
            ),
        ]
    );

    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(
        (status.state, status.pending_uploads),
        (SyncState::Uploaded, vec![])
    );
    // The ticket's file carries its readable name in the storage.
    let listed = desks.remote.list(&desks.folder()).unwrap();
    assert!(
        listed
            .iter()
            .any(|file| file.name == format!("{reference} Sign in.md"))
    );
}

#[test]
fn settings_keep_a_name_and_a_poll_interval_of_thirty_seconds_or_more() {
    let desks = desks();
    let mut a = Workspace::open(desks.directory.path().join("a")).unwrap();
    let settings = a.sync_settings().unwrap();
    assert!(!settings.desktop_name.is_empty());
    assert_eq!(
        (settings.poll_interval_secs, settings.attachment_download),
        (60, AttachmentDownload::Automatic)
    );
    assert_eq!(settings.device_code, a.device_code().unwrap());

    assert!(matches!(
        a.set_sync_settings("Studio", 29, AttachmentDownload::OnOpen),
        Err(Error::Sync(_))
    ));
    assert!(matches!(
        a.set_sync_settings("  ", 30, AttachmentDownload::OnOpen),
        Err(Error::Sync(_))
    ));
    let settings = a
        .set_sync_settings("Studio", 30, AttachmentDownload::OnOpen)
        .unwrap();
    assert_eq!(
        (
            settings.desktop_name.as_str(),
            settings.poll_interval_secs,
            settings.attachment_download
        ),
        ("Studio", 30, AttachmentDownload::OnOpen)
    );
}

#[test]
fn two_desks_writing_the_device_registry_at_once_both_stay_in_it() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    // Desk B's listing predates desk A's registry, so its write meets a file
    // it did not know of.
    desks
        .remote
        .omit_from_next_listing(&[RemoteKey::new(RemoteKind::Devices, "devices")]);
    b.sync_now(&desks.remote).unwrap();

    let (_, registry) = desks.file(&RemoteKey::new(RemoteKind::Devices, "devices"));
    let registry = String::from_utf8(registry).unwrap();
    assert!(
        registry.contains("Desk A") && registry.contains("Desk B"),
        "{registry}"
    );

    // A renamed desk is renamed in the registry by its next run.
    a.set_sync_settings("Studio", 60, AttachmentDownload::Automatic)
        .unwrap();
    a.create_ticket("Another").unwrap();
    a.sync_now(&desks.remote).unwrap();
    let existing = a.sync_setup_options(&desks.remote).unwrap().existing;
    assert_eq!(
        (existing[0].devices, existing[0].last_synced_by.as_deref()),
        (2, Some("Studio"))
    );
}

#[test]
fn merged_links_survive_fresh_sync_and_a_late_source_replacement() {
    let desks = desks();
    let (mut first, owner, old) = desks.uploaded("Desk A");
    let new = first
        .import_attachment_bytes("target", "notes-final.txt", b"new current", |_, _| true)
        .unwrap();
    let kept = first
        .keep_attachment_version(&old, None, "Reviewed", None, None)
        .unwrap();
    let prior_pin = first.attachment_version_uri(&old, &kept.id).unwrap();
    let old_uri = first.attachment_uri(&old).unwrap();
    let new_uri = first.attachment_uri(&new.id).unwrap();
    let path = desks.directory.path().join("edited.txt");
    std::fs::write(&path, b"frozen OLD").unwrap();
    first.update_attachment_content(&old, &path, None).unwrap();
    first.set_attachment_tag(&old, "source", true).unwrap();
    first.set_attachment_tag(&new.id, "target", true).unwrap();
    first.sync_now(&desks.remote).unwrap();
    let mut stale = fresh_automatic_reader(&desks, "Stale");
    stale.sync_now(&desks.remote).unwrap();

    let merged = first
        .merge_attachment(&old, &new.id, Some("codex"))
        .unwrap();
    let merged_pin = first
        .attachment_version_uri(&new.id, &merged.revision_id)
        .unwrap();
    first.sync_now(&desks.remote).unwrap();
    std::fs::write(&path, b"late replacement").unwrap();
    stale
        .update_attachment_content(&old, &path, Some("codex"))
        .unwrap();
    stale.sync_now(&desks.remote).unwrap();
    first.sync_now(&desks.remote).unwrap();

    let mut fresh = fresh_automatic_reader(&desks, "Fresh");
    fresh.sync_now(&desks.remote).unwrap();
    for workspace in [&first, &stale, &fresh] {
        let bytes =
            |link: &str| std::fs::read(workspace.attachment_open_path(link).unwrap()).unwrap();
        assert_eq!(bytes(&old_uri), b"frozen OLD");
        assert_eq!(bytes(&prior_pin), BYTES);
        assert_eq!(bytes(&merged_pin), b"frozen OLD");
        assert_eq!(bytes(&new_uri), b"new current");
        assert_eq!(workspace.ticket_attachments(&owner).unwrap()[0].id, old);
        assert_eq!(workspace.attachment_tags(&new.id).unwrap(), ["target"]);
        assert!(workspace.attachment_tags(&old).unwrap().is_empty());
        let history = workspace.attachment_history(&new.id).unwrap();
        assert!(history.iter().any(|entry| {
            entry
                .merged_source
                .as_ref()
                .is_some_and(|source| source.id == old && source.tags == ["source"])
        }));
    }
    let (_, manifest) = desks.file(&RemoteKey::new(RemoteKind::Devices, "attachments"));
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(manifest["format"], 4);

    first.undo_attachment_merge(&merged).unwrap();
    first.sync_now(&desks.remote).unwrap();
    fresh.sync_now(&desks.remote).unwrap();
    assert_eq!(
        std::fs::read(fresh.attachment_open_path(&merged_pin).unwrap()).unwrap(),
        b"frozen OLD"
    );
    assert_eq!(
        std::fs::read(fresh.attachment_open_path(&old_uri).unwrap()).unwrap(),
        b"late replacement"
    );
    assert_eq!(fresh.attachment_tags(&old).unwrap(), ["source"]);
}

#[test]
fn a_synced_merge_does_not_block_finishing_an_existing_local_purge() {
    let desks = desks();
    let mut writer = desks.desk("Writer");
    let source = writer
        .import_attachment_bytes("source", "source.txt", BYTES, |_, _| true)
        .unwrap();
    let target = writer
        .import_attachment_bytes("target", "target.txt", b"target", |_, _| true)
        .unwrap();
    writer
        .sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    writer.sync_now(&desks.remote).unwrap();

    let mut reader = desks.joined("Reader", AttachmentDownload::Automatic);
    reader.sync_now(&desks.remote).unwrap();
    reader.quarantine_attachment(&source.id).unwrap();
    let faults = rusqlite::Connection::open(desks.directory.path().join("Reader")).unwrap();
    faults
        .execute_batch(
            "CREATE TRIGGER fail_purge_completion BEFORE UPDATE OF purge_state ON attachments
             WHEN new.purge_state = 'purged' BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        )
        .unwrap();
    assert!(reader.purge_attachment(&source.id).is_err());
    assert_eq!(
        reader.attachment(&source.id).unwrap().purge_state,
        ticketd_core::AttachmentPurgeState::Pending
    );
    faults
        .execute_batch("DROP TRIGGER fail_purge_completion")
        .unwrap();

    let merged = writer
        .merge_attachment(&source.id, &target.id, None)
        .unwrap();
    let pin = writer
        .attachment_version_uri(&target.id, &merged.revision_id)
        .unwrap();
    assert!(
        writer
            .purge_attachment(&source.id)
            .unwrap_err()
            .to_string()
            .contains("was merged")
    );
    writer.sync_now(&desks.remote).unwrap();
    reader.sync_now(&desks.remote).unwrap();
    assert!(
        reader
            .attachment_history(&target.id)
            .unwrap()
            .iter()
            .any(|entry| {
                entry
                    .merged_source
                    .as_ref()
                    .is_some_and(|merged| merged.id == source.id)
            })
    );

    for _ in 0..2 {
        assert_eq!(
            reader.purge_attachment(&source.id).unwrap().purge_state,
            ticketd_core::AttachmentPurgeState::Purged
        );
    }
    assert_eq!(
        std::fs::read(reader.attachment_open_path(&pin).unwrap()).unwrap(),
        BYTES
    );
    reader
        .backup(desks.directory.path().join("after-purge.sqlite3"))
        .unwrap();
}

#[test]
fn new_pinned_markdown_links_use_the_kept_payload_on_an_on_demand_device() {
    let desks = desks();
    let (mut writer, reference, id) = desks.uploaded("Writer");
    let kept = writer
        .keep_attachment_version(&id, None, "Reviewed", None, None)
        .unwrap();
    let pin = writer.attachment_version_uri(&id, &kept.id).unwrap();
    writer.sync_now(&desks.remote).unwrap();

    let mut reader = desks.joined("Reader", AttachmentDownload::OnOpen);
    reader.sync_now(&desks.remote).unwrap();
    reader
        .download_attachment_revision(&desks.remote, &id, &kept.id)
        .unwrap();
    assert!(reader.attachment_open_path(&id).is_err());
    let brief = format!("[Reviewed file]({pin})");
    let activity = reader.add_activity(&reference, &brief, None).unwrap();
    assert_eq!(reader.embedded_attachments(&activity.id).unwrap()[0].id, id);
    assert_eq!(reader.attachment_version_uri(&id, &kept.id).unwrap(), pin);

    reader.download_attachment(&desks.remote, &id).unwrap();
    std::fs::remove_file(reader.attachment_revision_path(&id, &kept.id).unwrap()).unwrap();
    assert!(reader.attachment_open_path(&id).is_ok());
    assert!(reader.add_activity(&reference, &brief, None).is_err());
    assert!(reader.attachment_version_uri(&id, &kept.id).is_err());
}

#[test]
fn a_fresh_device_recovers_current_and_historical_file_payloads() {
    let desks = desks();
    let (mut a, reference, id) = desks.uploaded("Desk A");
    let uri = a.attachment_uri(&id).unwrap();
    let source = desks.directory.path().join("replacement.txt");
    std::fs::write(&source, b"new bytes").unwrap();
    a.update_attachment_content(&id, &source, Some("codex"))
        .unwrap();
    a.sync_now(&desks.remote).unwrap();

    let mut b = fresh_automatic_reader(&desks, "Desk B");
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(b.resolve_attachment_uri(&uri).unwrap().id, id);
    assert_eq!(b.ticket_attachments(&reference).unwrap().len(), 1);
    assert_eq!(
        std::fs::read(b.attachment_open_path(&id).unwrap()).unwrap(),
        b"new bytes"
    );
    let history = b.attachment_history(&id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        std::fs::read(b.attachment_revision_path(&id, &history[1].id).unwrap()).unwrap(),
        BYTES
    );
    let (_, manifest) = desks.file(&RemoteKey::new(RemoteKind::Devices, "attachments"));
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(manifest["format"], 3);
}

#[test]
fn a_fresh_device_opens_a_migrated_kept_link_without_a_replacement() {
    let desks = desks();
    let path = desks.directory.path().join("Desk A");
    let id =
        crate::support::old_workspace::workspace_with_attachment(&path, 130, "review.txt", BYTES);
    let mut first = desks.desk("Desk A");
    let pin = first.attachment_version_uri(&id, &id).unwrap();
    let uri = first.attachment_uri(&id).unwrap();
    first
        .sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    first.sync_now(&desks.remote).unwrap();

    let mut fresh = fresh_automatic_reader(&desks, "Desk B");
    assert_eq!(fresh.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(
        std::fs::read(fresh.attachment_open_path(&uri).unwrap()).unwrap(),
        BYTES,
    );
    assert_eq!(
        std::fs::read(fresh.attachment_open_path(&pin).unwrap()).unwrap(),
        BYTES,
    );
    let history = fresh.attachment_history(&id).unwrap();
    let [version] = history.as_slice() else {
        panic!("migration should preserve a single kept version");
    };
    assert_eq!(version.id, id);
    assert_eq!(version.label.as_deref(), Some("v1"));
}

#[test]
fn synced_expiry_reclaims_stale_bytes_and_keeps_a_fresh_device_from_fetching_them() {
    let desks = desks();
    let (mut a, _, id) = desks.uploaded("Desk A");
    let source = desks.directory.path().join("replacement.txt");
    let first = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    for (days, bytes) in [(0, b"first".as_slice()), (10, b"current".as_slice())] {
        std::fs::write(&source, bytes).unwrap();
        a.update_attachment_content_at(
            &id,
            &source,
            Some("codex"),
            first + chrono::Duration::days(days),
        )
        .unwrap();
    }
    a.sync_now(&desks.remote).unwrap();

    let mut stale = fresh_automatic_reader(&desks, "Desk B");
    stale.sync_now(&desks.remote).unwrap();
    let earlier = stale.attachment_history(&id).unwrap()[1].id.clone();
    let old_path = stale.attachment_revision_path(&id, &earlier).unwrap();

    a.upkeep(Some(&(first + chrono::Duration::days(40)).to_rfc3339()))
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    let (_, manifest) = desks.file(&RemoteKey::new(RemoteKind::Devices, "attachments"));
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(manifest["format"], 3);
    assert!(manifest["histories"][&id]["entries"][&earlier]["revision"]["expired_at"].is_string());
    stale.sync_now(&desks.remote).unwrap();
    assert!(!old_path.exists());
    assert!(
        stale.attachment_history(&id).unwrap()[1]
            .expired_at
            .is_some()
    );

    let mut fresh = fresh_automatic_reader(&desks, "Desk C");
    assert_eq!(fresh.sync_now(&desks.remote).unwrap().recovery, None);
    assert!(
        fresh.attachment_history(&id).unwrap()[1]
            .expired_at
            .is_some()
    );
    assert!(
        fresh
            .download_attachment_revision(&desks.remote, &id, &earlier)
            .is_err()
    );
    assert_eq!(
        std::fs::read(fresh.attachment_open_path(&id).unwrap()).unwrap(),
        b"current"
    );
}

#[test]
fn a_replace_after_observing_a_head_syncs_even_with_a_behind_clock() {
    let desks = desks();
    let (mut a, _, id) = desks.uploaded("Desk A");
    let source = desks.directory.path().join("replacement.txt");
    let observed_at = chrono::DateTime::parse_from_rfc3339("2099-01-20T00:00:00Z")
        .unwrap()
        .to_utc();
    std::fs::write(&source, b"observed bytes").unwrap();
    a.update_attachment_content_at(&id, &source, Some("codex"), observed_at)
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    let observed = a.attachment_history(&id).unwrap()[0].id.clone();

    let mut b = fresh_automatic_reader(&desks, "Desk B");
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(b.attachment_history(&id).unwrap()[0].id, observed);
    let behind = observed_at - chrono::Duration::days(45);
    std::fs::write(&source, b"behind-clock bytes").unwrap();
    b.update_attachment_content_at(&id, &source, Some("codex"), behind)
        .unwrap();
    let behind_revision = b.attachment_history(&id).unwrap()[0].id.clone();
    assert_ne!(behind_revision, observed);
    assert_eq!(
        std::fs::read(b.attachment_revision_path(&id, &observed).unwrap()).unwrap(),
        b"observed bytes"
    );

    std::fs::write(&source, b"coalesced behind-clock bytes").unwrap();
    b.update_attachment_content_at(
        &id,
        &source,
        Some("codex"),
        behind + chrono::Duration::minutes(9),
    )
    .unwrap();
    assert_eq!(b.attachment_history(&id).unwrap()[0].id, behind_revision);
    b.sync_now(&desks.remote).unwrap();

    a.sync_now(&desks.remote).unwrap();
    let mut fresh = fresh_automatic_reader(&desks, "Desk C");
    fresh.sync_now(&desks.remote).unwrap();
    for workspace in [&a, &fresh] {
        assert_eq!(
            workspace.attachment_history(&id).unwrap()[0].id,
            behind_revision
        );
        assert_eq!(
            std::fs::read(workspace.attachment_open_path(&id).unwrap()).unwrap(),
            b"coalesced behind-clock bytes"
        );
        assert_eq!(
            std::fs::read(workspace.attachment_revision_path(&id, &observed).unwrap()).unwrap(),
            b"observed bytes"
        );
    }

    std::fs::write(&source, b"first bytes after the window").unwrap();
    b.update_attachment_content_at(
        &id,
        &source,
        Some("codex"),
        behind + chrono::Duration::minutes(10),
    )
    .unwrap();
    assert_ne!(b.attachment_history(&id).unwrap()[0].id, behind_revision);
}

#[test]
fn a_skewed_desktop_cannot_expire_the_elected_current_revision() {
    let desks = desks();
    let (mut a, _, id) = desks.uploaded("Desk A");
    let source = desks.directory.path().join("replacement.txt");
    let elected_at = chrono::DateTime::parse_from_rfc3339("2099-01-20T00:00:00Z")
        .unwrap()
        .to_utc();
    std::fs::write(&source, b"elected bytes").unwrap();
    a.update_attachment_content_at(&id, &source, Some("codex"), elected_at)
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    let elected = a.attachment_history(&id).unwrap()[0].id.clone();

    let mut skewed = fresh_automatic_reader(&desks, "Desk B");
    skewed.sync_now(&desks.remote).unwrap();

    // Desk B has the first payload of this revision. Desk A coalesces a later save
    // into the same revision while Desk B is still working from the old payload.
    std::fs::write(&source, b"coalesced elected bytes").unwrap();
    a.update_attachment_content_at(
        &id,
        &source,
        Some("codex"),
        elected_at + chrono::Duration::minutes(2),
    )
    .unwrap();
    assert_eq!(a.attachment_history(&id).unwrap()[0].id, elected);
    a.sync_now(&desks.remote).unwrap();

    std::fs::write(&source, b"older peer bytes").unwrap();
    let peer_time = elected_at - chrono::Duration::days(10);
    skewed
        .update_attachment_content_at(&id, &source, Some("codex"), peer_time)
        .unwrap();
    skewed
        .upkeep(Some(&(peer_time + chrono::Duration::days(30)).to_rfc3339()))
        .unwrap();
    assert!(
        skewed.attachment_history(&id).unwrap()[1]
            .expired_at
            .is_some()
    );
    skewed.sync_now(&desks.remote).unwrap();

    let mut fresh = fresh_automatic_reader(&desks, "Desk C");
    assert_eq!(fresh.sync_now(&desks.remote).unwrap().recovery, None);
    for workspace in [&skewed, &fresh] {
        let history = workspace.attachment_history(&id).unwrap();
        assert_eq!(history[0].id, elected);
        assert!(history[0].expired_at.is_none());
        assert_eq!(
            std::fs::read(workspace.attachment_open_path(&id).unwrap()).unwrap(),
            b"coalesced elected bytes"
        );
    }
}

#[test]
fn a_file_first_synced_after_expiry_still_has_its_timeline_and_current_bytes() {
    let desks = desks();
    let mut a = desks.desk("Desk A");
    let original = a
        .import_attachment_bytes("request", "first.txt", BYTES, |_, _| true)
        .unwrap();
    let source = desks.directory.path().join("updated.txt");
    std::fs::write(&source, b"current").unwrap();
    let replacement = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    a.update_attachment_content_at(&original.id, &source, Some("codex"), replacement)
        .unwrap();
    a.upkeep(Some(
        &(replacement + chrono::Duration::days(30)).to_rfc3339(),
    ))
    .unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();

    let mut fresh = fresh_automatic_reader(&desks, "Desk B");
    assert_eq!(fresh.sync_now(&desks.remote).unwrap().recovery, None);
    let timeline = fresh.attachment_history(&original.id).unwrap();
    assert_eq!(timeline.len(), 2);
    assert_eq!(timeline[1].id, original.id);
    assert!(timeline[1].expired_at.is_some());
    assert_eq!(
        std::fs::read(fresh.attachment_open_path(&original.id).unwrap()).unwrap(),
        b"current"
    );
}

#[test]
fn pinned_file_link_and_current_resolve_on_a_fresh_device_after_keep() {
    let desks = desks();
    let (mut first, _, id) = desks.uploaded("Writer");
    let kept = first
        .keep_attachment_version(&id, None, "Exact upload", None, None)
        .unwrap();
    let pin = first.attachment_version_uri(&id, &kept.id).unwrap();
    let bare = first.attachment_uri(&id).unwrap();
    assert_eq!(
        first
            .attachment_history(&id)
            .unwrap()
            .iter()
            .filter(|version| version.current)
            .count(),
        1
    );
    let source = desks.directory.path().join("later.txt");
    std::fs::write(&source, b"later").unwrap();
    first.update_attachment_content(&id, &source, None).unwrap();
    assert_eq!(first.sync_now(&desks.remote).unwrap().recovery, None);
    let mut second = fresh_automatic_reader(&desks, "Reader");
    assert_eq!(second.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(
        std::fs::read(second.attachment_open_path(&pin).unwrap()).unwrap(),
        BYTES
    );
    assert_eq!(
        std::fs::read(second.attachment_open_path(&bare).unwrap()).unwrap(),
        b"later"
    );
}

#[test]
fn oversized_attachment_history_syncs_and_remains_readable_on_a_fresh_desktop() {
    let desks = desks();
    let (mut writer, reference, id) = desks.uploaded("Writer");
    // A synthetic label crosses the real limit without creating thousands of payloads.
    let label = "a".repeat(8 * 1024 * 1024);
    let kept = writer
        .keep_attachment_version(&id, None, &label, None, None)
        .unwrap();
    let pinned = writer.attachment_version_uri(&id, &kept.id).unwrap();
    let source = desks.directory.path().join("later.txt");
    std::fs::write(&source, b"new bytes").unwrap();
    writer
        .update_attachment_content(&id, &source, None)
        .unwrap();
    assert_eq!(writer.sync_now(&desks.remote).unwrap().recovery, None);

    let root_key = RemoteKey::new(RemoteKind::Devices, "attachments");
    let (_, root) = desks.file(&root_key);
    assert!(root.len() <= 8 * 1024 * 1024, "oversized manifest root");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&root).unwrap()["format"],
        5
    );
    retitle(&mut writer, &reference, "Still syncing");
    assert_eq!(writer.sync_now(&desks.remote).unwrap().recovery, None);

    let mut reader = fresh_automatic_reader(&desks, "Reader");
    assert_eq!(reader.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(titles(&reader), ["Still syncing"]);
    assert_eq!(
        std::fs::read(reader.attachment_open_path(&id).unwrap()).unwrap(),
        b"new bytes"
    );
    assert_eq!(
        std::fs::read(reader.attachment_open_path(&pinned).unwrap()).unwrap(),
        BYTES
    );
    assert!(
        reader
            .attachment_history(&id)
            .unwrap()
            .iter()
            .any(|version| {
                version.id == kept.id && version.label.as_deref() == Some(label.as_str())
            })
    );
}

#[test]
fn retry_reuses_uploaded_manifest_pages_before_committing_the_root() {
    let desks = desks();
    let (mut writer, _, id) = desks.uploaded("Writer");
    let kept = writer
        .keep_attachment_version(&id, None, &"b".repeat(8 * 1024 * 1024), None, None)
        .unwrap();
    let pinned = writer.attachment_version_uri(&id, &kept.id).unwrap();
    let folder = desks.folder();
    let root = RemoteKey::new(RemoteKind::Devices, "attachments");
    let original = desks.remote.stored_versions(&folder)[&root].clone();
    // The kept payload goes up first. Lose the response to the first page write.
    desks
        .remote
        .drop_write(2, RemoteError::Other("response lost".into()));
    let _ = writer.sync_now(&desks.remote);
    let interrupted = desks.remote.stored_versions(&folder);
    assert_eq!(interrupted[&root], original);
    let (page, version) = interrupted
        .iter()
        .find(|(key, _)| key.kind == RemoteKind::Devices && key.id.starts_with("content-page-"))
        .unwrap();

    assert_eq!(writer.sync_now(&desks.remote).unwrap().recovery, None);
    let committed = desks.remote.stored_versions(&folder);
    assert_ne!(committed[&root], original);
    assert_eq!(&committed[page], version);
    let mut reader = fresh_automatic_reader(&desks, "Reader");
    assert_eq!(reader.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(
        std::fs::read(reader.attachment_open_path(&pinned).unwrap()).unwrap(),
        BYTES
    );
}

#[test]
fn incoming_file_replacement_waits_for_a_local_quarantine_to_be_restored_or_purged() {
    let desks = desks();
    let mut a = desks.desk("Desk A");
    let file = a
        .import_attachment_bytes("request", "original.txt", BYTES, |_, _| true)
        .unwrap();
    let id = &file.id;
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();

    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    let mut c = desks.joined("Desk C", AttachmentDownload::Automatic);
    c.sync_now(&desks.remote).unwrap();
    b.quarantine_attachment(id).unwrap();
    c.quarantine_attachment(id).unwrap();

    let source = desks.directory.path().join("replacement.txt");
    std::fs::write(&source, b"new bytes").unwrap();
    a.update_attachment_content(id, &source, Some("codex"))
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    b.sync_now(&desks.remote).unwrap();
    c.sync_now(&desks.remote).unwrap();

    assert_eq!(b.attachment(id).unwrap().locator, file.locator);
    assert_eq!(c.attachment(id).unwrap().locator, file.locator);
    let purged = c.purge_attachment(id).unwrap();
    assert_eq!(
        purged.purge_state,
        ticketd_core::AttachmentPurgeState::Purged
    );
    c.sync_now(&desks.remote).unwrap();
    assert!(c.attachment_open_path(id).is_err());

    b.restore_attachment(id).unwrap();
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(
        std::fs::read(b.attachment_open_path(id).unwrap()).unwrap(),
        b"new bytes",
    );
    let history = b.attachment_history(id).unwrap();
    assert_eq!(
        std::fs::read(b.attachment_revision_path(id, &history[1].id).unwrap()).unwrap(),
        BYTES,
    );
}

#[test]
fn an_unreadable_remote_revision_does_not_block_other_history() {
    let desks = desks();
    let (mut a, _, uploaded) = desks.uploaded("Desk A");
    let added = a
        .import_attachment_bytes("other", "notes.txt", BYTES, |_, _| true)
        .unwrap()
        .id;
    // The manifest visits IDs in sorted order: the unavailable history comes first.
    let (failed, other) = if uploaded < added {
        (uploaded, added)
    } else {
        (added, uploaded)
    };
    let source = desks.directory.path().join("replacement.txt");
    std::fs::write(&source, b"new bytes").unwrap();
    for id in [&failed, &other] {
        a.update_attachment_content(id, &source, Some("codex"))
            .unwrap();
    }
    a.sync_now(&desks.remote).unwrap();
    let broken_object = RemoteKey::new(RemoteKind::Attachment, &failed);

    for (desk, error) in [
        ("MISSING", RemoteError::NotFound),
        (
            "PROVIDER FAILURE",
            RemoteError::Other("cannot fetch this object".into()),
        ),
    ] {
        desks.remote.fail_download_for(broken_object.clone(), error);
        let mut desktop = fresh_automatic_reader(&desks, desk);
        let status = desktop.sync_now(&desks.remote).unwrap();

        assert_eq!(status.recovery, None, "{desk}");
        let history = desktop.attachment_history(&other).unwrap();
        assert_eq!(
            std::fs::read(
                desktop
                    .attachment_revision_path(&other, &history[1].id)
                    .unwrap()
            )
            .unwrap(),
            BYTES,
            "{desk}",
        );
        let unavailable = desktop.attachment_history(&failed).unwrap();
        assert!(
            desktop
                .attachment_revision_path(&failed, &unavailable[1].id)
                .is_err(),
            "{desk}"
        );
        assert!(!unreadable(&desktop).is_empty(), "{desk}");
    }
}

#[test]
fn an_attachment_is_downloaded_on_demand_when_downloads_are_not_automatic() {
    let desks = desks();
    let (_a, reference, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);

    let status = b.sync_now(&desks.remote).unwrap();
    // Not downloading is the chosen resting state, not pending work.
    assert_eq!(status.state, SyncState::Uploaded);
    assert_eq!(status.attachment_downloads.count, 0);
    assert_eq!(b.ticket_attachments(&reference).unwrap().len(), 1);
    let availability = |workspace: &Workspace| {
        workspace
            .attachment_availability(&[attachment.clone(), "unknown".into()])
            .unwrap()
            .into_iter()
            .map(|found| (found.id, found.state))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        availability(&b),
        [(
            attachment.clone(),
            AttachmentAvailabilityState::NotDownloaded
        )]
    );
    assert!(b.attachment_open_path(&attachment).is_err());
    // A backup of a Workspace that does not hold every file is still a backup.
    b.backup(desks.directory.path().join("backup.sqlite3"))
        .unwrap();

    b.download_attachment(&desks.remote, &attachment).unwrap();

    assert_eq!(
        availability(&b),
        [(attachment.clone(), AttachmentAvailabilityState::Downloaded)]
    );
    assert_eq!(
        std::fs::read(b.attachment_open_path(&attachment).unwrap()).unwrap(),
        BYTES
    );
    // Nothing is fetched or uploaded twice.
    let before = desks.remote.calls().len();
    b.download_attachment(&desks.remote, &attachment).unwrap();
    assert_eq!(desks.remote.calls().len(), before);
    b.sync_now(&desks.remote).unwrap();
    let writes = |calls: &[RemoteOp]| calls.iter().filter(|op| **op == RemoteOp::Write).count();
    assert_eq!(writes(&desks.remote.calls()[before..]), 0);
}

#[test]
fn downloaded_bytes_that_are_not_the_uploaded_ones_are_refused() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    // The storage hands out other bytes than the manifest describes.
    let manifest = RemoteKey::new(RemoteKind::Devices, "attachments");
    let (version, described) = desks.file(&manifest);
    let described = String::from_utf8(described).unwrap();
    let (_, hash) = described.split_once("\"sha256\":\"").unwrap();
    let tampered = described.replace(&hash[..64], &"0".repeat(64));
    desks
        .remote
        .write(
            &desks.folder(),
            &manifest,
            "attachments.json",
            Some(&version),
            &mut Cursor::new(tampered.as_bytes()),
        )
        .unwrap();
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);

    // The run itself succeeds; the one file is reported and left out.
    let status = b.sync_now(&desks.remote).unwrap();

    assert_eq!(status.state, SyncState::NeedsAttention);
    // Given up on, so it no longer counts as a download still to come (F35).
    assert_eq!(status.attachment_downloads.count, 0);
    let availability = b
        .attachment_availability(std::slice::from_ref(&attachment))
        .unwrap()
        .remove(0);
    assert_eq!(
        availability.state,
        AttachmentAvailabilityState::NotDownloaded
    );
    // The viewer says it couldn't download, with the reason the Inbox tells.
    assert!(
        availability
            .failure
            .as_deref()
            .is_some_and(|reason| reason.contains("not the ones that were uploaded")),
        "{:?}",
        availability.failure
    );
    assert!(b.attachment_open_path(&attachment).is_err());
    let notices = b.sync_notices().unwrap();
    assert!(matches!(
        &notices[..],
        [notice] if matches!(&notice.notice, SyncNoticeKind::UnreadableFile { path, .. } if path == "attachments/notes.txt")
    ));
    // The same bad bytes are not fetched again by every run, only when asked for.
    let before = desks.remote.calls().len();
    b.sync_now(&desks.remote).unwrap();
    assert!(!desks.remote.calls()[before..].contains(&RemoteOp::Download));
    assert!(matches!(
        b.download_attachment(&desks.remote, &attachment),
        Err(Error::Attachment(_))
    ));
    assert_eq!(b.sync_notices().unwrap().len(), 1);
}

fn recovered(status: &SyncStatus) -> (Option<SyncRecovery>, SyncState) {
    (status.recovery, status.state)
}

#[test]
fn a_storage_failure_becomes_a_recovery_state_that_keeps_local_work_until_a_run_succeeds() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    for (error, recovery, state, action) in [
        (
            RemoteError::Unauthorized,
            SyncRecovery::AuthorizationExpired,
            SyncState::NeedsAttention,
            SyncRecoveryAction::Reconnect,
        ),
        (
            RemoteError::StorageFull,
            SyncRecovery::StorageFull,
            SyncState::NeedsAttention,
            SyncRecoveryAction::Retry,
        ),
        (
            RemoteError::Offline,
            SyncRecovery::Offline,
            SyncState::SavedLocally,
            SyncRecoveryAction::Retry,
        ),
        (
            RemoteError::RateLimited { retry_after: None },
            SyncRecovery::RateLimited,
            SyncState::SavedLocally,
            SyncRecoveryAction::Retry,
        ),
    ] {
        let title = format!("Saved during {recovery:?}");
        a.change_ticket(
            &reference,
            TicketPatch {
                title: Some(title.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        // The failure strikes at the upload, after the run has begun.
        desks.remote.fail(RemoteOp::Write, 1, error);

        let status = a.sync_now(&desks.remote).unwrap();

        assert_eq!(recovered(&status), (Some(recovery), state));
        assert_eq!(recovery.action(), action);
        assert_eq!(status.pending_uploads.len(), 1);
        assert_eq!(a.show_ticket(&reference).unwrap().title, title);
        // The status publisher can read the complete failure and recovery.
        assert_eq!(a.sync_status().unwrap(), status);

        let status = a.sync_recover(&desks.remote).unwrap();
        assert_eq!(recovered(&status), (None, SyncState::Uploaded));
        assert_eq!(status.pending_uploads, []);
        assert_eq!(a.sync_status().unwrap(), status);
    }
}

#[test]
fn a_missing_folder_or_an_emptied_one_is_uploaded_again_and_never_read_as_deletions() {
    let desks = desks();
    let (mut a, reference, attachment) = desks.uploaded("Desk A");
    let folder = desks.folder();
    let records = |remote: &FakeRemote| {
        remote
            .list(&folder)
            .unwrap()
            .into_iter()
            .filter(|file| !matches!(file.key.kind, RemoteKind::Attachment | RemoteKind::Devices))
            .collect::<Vec<_>>()
    };

    // Every record file is gone although the folder is there.
    for file in records(&desks.remote) {
        assert!(desks.remote.remove_file(&folder, &file.key));
    }
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::FolderMissing), SyncState::NeedsAttention)
    );
    assert_eq!(
        SyncRecovery::FolderMissing.action(),
        SyncRecoveryAction::Reupload
    );
    assert_eq!(titles(&a), ["Login"]);
    let status = a.sync_recover(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
    assert_eq!(records(&desks.remote).len(), 3);

    // The whole folder is gone.
    desks.remote.remove_folder(&folder);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::FolderMissing), SyncState::NeedsAttention)
    );
    assert_eq!(titles(&a), ["Login"]);
    assert_eq!(a.ticket_attachments(&reference).unwrap().len(), 1);
    let status = a.sync_recover(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
    assert_eq!(records(&desks.remote).len(), 3);

    // Another desk gets all of it from the folder that was made again.
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(titles(&b), ["Login"]);
    assert_eq!(
        std::fs::read(b.attachment_open_path(&attachment).unwrap()).unwrap(),
        BYTES
    );
}

#[test]
fn a_conflict_needs_attention_and_names_the_record_to_review() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    let retitle = |workspace: &mut Workspace, title: &str| {
        workspace
            .change_ticket(
                &reference,
                TicketPatch {
                    title: Some(title.into()),
                    ..Default::default()
                },
            )
            .unwrap();
    };
    retitle(&mut a, "Sign in");
    retitle(&mut b, "Log on");
    a.sync_now(&desks.remote).unwrap();

    let status = b.sync_now(&desks.remote).unwrap();

    assert_eq!(recovered(&status), (None, SyncState::NeedsAttention));
    let review: Vec<_> = status
        .needs_review
        .iter()
        .map(|item| (item.kind, item.reference.as_deref(), item.title.as_str()))
        .collect();
    assert_eq!(
        review,
        [(RecordKind::Ticket, Some(reference.as_str()), "Log on")]
    );
}

/// The fake storage, doing something of the test's each time Attachment
/// bytes are being fetched.
struct Hooked<'a> {
    remote: FakeRemote,
    during_download: Box<dyn Fn() + Send + Sync + 'a>,
    /// Called while the folder is being listed, which is after a run read
    /// what this Workspace stores about itself.
    during_listing: Option<Box<dyn Fn() + Send + Sync + 'a>>,
    /// Called when half the bytes have been handed over; says whether the
    /// rest follows.
    halfway: Option<Box<dyn Fn() -> bool + Send + Sync + 'a>>,
}

impl RemoteStorage for Hooked<'_> {
    fn capabilities(&self) -> ticketd_core::sync::remote::RemoteCapabilities {
        self.remote.capabilities()
    }

    fn check_usable(&self) -> Result<(), RemoteError> {
        self.remote.check_usable()
    }

    fn folders(&self) -> Result<Vec<ticketd_core::sync::remote::RemoteFolder>, RemoteError> {
        self.remote.folders()
    }

    fn ensure_folder(&self, folder: &str, name: &str) -> Result<(), RemoteError> {
        self.remote.ensure_folder(folder, name)
    }

    fn list(
        &self,
        folder: &str,
    ) -> Result<Vec<ticketd_core::sync::remote::RemoteFile>, RemoteError> {
        if let Some(during_listing) = &self.during_listing {
            during_listing();
        }
        self.remote.list(folder)
    }

    fn download(
        &self,
        folder: &str,
        key: &RemoteKey,
        version: &str,
        output: &mut dyn std::io::Write,
    ) -> Result<(), RemoteError> {
        if key.kind != RemoteKind::Attachment {
            return self.remote.download(folder, key, version, output);
        }
        (self.during_download)();
        let Some(halfway) = &self.halfway else {
            return self.remote.download(folder, key, version, output);
        };
        let mut bytes = Vec::new();
        self.remote.download(folder, key, version, &mut bytes)?;
        let (first, rest) = bytes.split_at(bytes.len() / 2);
        output.write_all(first).unwrap();
        if halfway() {
            output.write_all(rest).unwrap();
        }
        Ok(())
    }

    fn write(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn ticketd_core::sync::remote::RemoteContent,
    ) -> Result<ticketd_core::sync::remote::RemoteFile, RemoteError> {
        self.remote.write(folder, key, name, expected, content)
    }

    fn revisions(
        &self,
        folder: &str,
        key: &RemoteKey,
    ) -> Result<Vec<ticketd_core::sync::remote::RemoteRevision>, RemoteError> {
        self.remote.revisions(folder, key)
    }
}

#[test]
fn an_attachment_shows_as_downloading_while_its_bytes_arrive_and_not_downloaded_if_they_stop() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    // A second connection looks at the Workspace while the bytes arrive.
    let seen = std::sync::Mutex::new(Vec::new());
    let watching = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {
            let other = Workspace::open(desks.directory.path().join("Desk B")).unwrap();
            let found = other
                .attachment_availability(std::slice::from_ref(&attachment))
                .unwrap();
            seen.lock().unwrap().push(found[0].state);
        }),
        halfway: None,
        during_listing: None,
    };
    let state = |workspace: &Workspace| {
        workspace
            .attachment_availability(std::slice::from_ref(&attachment))
            .unwrap()[0]
            .state
    };

    // The connection drops mid-download: the file is not half there.
    desks
        .remote
        .fail(RemoteOp::Download, 1, RemoteError::Offline);
    assert!(matches!(
        b.download_attachment(&watching, &attachment),
        Err(Error::Remote(RemoteError::Offline))
    ));
    assert_eq!(state(&b), AttachmentAvailabilityState::NotDownloaded);

    b.download_attachment(&watching, &attachment).unwrap();

    assert_eq!(
        *seen.lock().unwrap(),
        [AttachmentAvailabilityState::Downloading; 2]
    );
    assert_eq!(state(&b), AttachmentAvailabilityState::Downloaded);
}

#[test]
fn an_older_download_cannot_mark_replacement_bytes_downloaded() {
    let desks = desks();
    let (mut a, _, id) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    let source = desks.directory.path().join("replacement.txt");
    std::fs::write(&source, b"replacement bytes").unwrap();
    a.update_attachment_content(&id, &source, None).unwrap();
    a.sync_now(&desks.remote).unwrap();

    let watching = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {
            let mut other = Workspace::open(desks.directory.path().join("Desk B")).unwrap();
            assert_eq!(other.sync_now(&desks.remote).unwrap().recovery, None);
        }),
        halfway: None,
        during_listing: None,
    };
    b.download_attachment(&watching, &id).unwrap();
    b.download_attachment(&desks.remote, &id).unwrap();

    assert_eq!(
        std::fs::read(b.attachment_open_path(&id).unwrap()).unwrap(),
        b"replacement bytes"
    );
}

#[test]
fn the_host_reads_its_sync_destination_and_unread_count_without_a_status() {
    let desks = desks();
    let a = desks.desk("Desk A");
    assert_eq!(a.sync_binding().unwrap(), None);
    drop(a);

    let (mut a, reference, _) = desks.uploaded("Desk A");
    let binding = a.sync_binding().unwrap().unwrap();
    assert_eq!(
        (
            binding.folder_id,
            binding.connection_id.as_deref(),
            binding.device_name.as_str(),
            binding.poll_secs
        ),
        (desks.folder(), Some("connection-1"), "Desk A", 60)
    );

    // One record in conflict (however many fields) and one notice.
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    for (desk, title) in [(&mut a, "Sign in"), (&mut b, "Log on")] {
        desk.change_ticket(
            &reference,
            TicketPatch {
                title: Some(title.into()),
                body: Some(title.into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    a.sync_now(&desks.remote).unwrap();
    assert_eq!(b.sync_unread_count().unwrap(), 0);
    let stray = RemoteKey::new(RemoteKind::Ticket, "0c8f3a51-6f0e-4a0b-9d55-2f1f6f3f8a10");
    desks
        .remote
        .write(
            &desks.folder(),
            &stray,
            "stray.md",
            None,
            &mut Cursor::new(b"not a ticket"),
        )
        .unwrap();
    b.sync_now(&desks.remote).unwrap();

    assert_eq!(b.sync_unread_count().unwrap(), 2);
    let conflict = b.sync_conflicts().unwrap().remove(0).id;
    b.set_sync_read(&[conflict], true).unwrap();
    assert_eq!(b.sync_unread_count().unwrap(), 1);
}

#[test]
fn a_failure_with_no_state_of_its_own_needs_attention_until_a_run_succeeds() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    a.create_ticket("Saved meanwhile").unwrap();
    desks.remote.fail(
        RemoteOp::List,
        1,
        RemoteError::Other("the storage answered nonsense".into()),
    );

    let status = a.sync_now(&desks.remote).unwrap();

    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::Error), SyncState::NeedsAttention)
    );
    assert!(
        status
            .recovery_message
            .as_deref()
            .unwrap()
            .contains("the storage answered nonsense")
    );
    assert_eq!(SyncRecovery::Error.action(), SyncRecoveryAction::Retry);
    assert_eq!(status.pending_uploads.len(), 1);
    // What the desktop receives.
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["recovery"], "error");
    assert!(json["recovery_message"].is_string());
    // A later launch finds it too.
    assert_eq!(a.sync_status().unwrap(), status);

    let status = a.sync_recover(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
    assert_eq!(status.recovery_message, None);
}

#[test]
fn a_service_that_changed_stops_sync_with_its_own_state_and_the_way_out_is_disconnect() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    a.create_ticket("Saved meanwhile").unwrap();
    let said = "This profile now points to another S3 service: it reaches http://127.0.0.1:9001, and this Workspace's bucket was connected through http://127.0.0.1:9000.";
    desks
        .remote
        .fail(RemoteOp::List, 1, RemoteError::ServiceChanged(said.into()));

    let status = a.sync_now(&desks.remote).unwrap();

    assert_eq!(
        recovered(&status),
        (
            Some(SyncRecovery::ServiceChanged),
            SyncState::NeedsAttention
        )
    );
    // The sentence as it was written: no "sync storage: storage:" in front of it.
    assert_eq!(status.recovery_message.as_deref(), Some(said));
    assert_eq!(
        SyncRecovery::ServiceChanged.action(),
        SyncRecoveryAction::Disconnect
    );
    assert_eq!(status.pending_uploads.len(), 1);
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["recovery"], "service_changed");
    // A later launch finds it too, and a run that works clears it.
    assert_eq!(a.sync_status().unwrap(), status);
    let status = a.sync_recover(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
    assert_eq!(status.recovery_message, None);
}

#[test]
fn an_aws_program_that_cannot_be_used_stops_sync_and_the_way_out_is_choosing_it() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    a.create_ticket("Saved meanwhile").unwrap();
    let said =
        "The AWS CLI was not found. Install AWS CLI version 2, or choose where the aws program is.";
    desks
        .remote
        .fail(RemoteOp::List, 1, RemoteError::CliUnavailable(said.into()));

    let status = a.sync_now(&desks.remote).unwrap();

    assert_eq!(
        recovered(&status),
        (
            Some(SyncRecovery::CliUnavailable),
            SyncState::NeedsAttention
        )
    );
    assert_eq!(status.recovery_message.as_deref(), Some(said));
    assert_eq!(
        SyncRecovery::CliUnavailable.action(),
        SyncRecoveryAction::ChooseProgram
    );
    assert_eq!(
        serde_json::to_value(&status).unwrap()["recovery"],
        "cli_unavailable"
    );
    let status = a.sync_recover(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
}

#[test]
fn an_attachment_whose_bytes_are_gone_here_is_reported_and_holds_nothing_up() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    let lost = a
        .import_attachment_bytes("request-2", "lost.txt", b"lost", |_, _| true)
        .unwrap()
        .id;
    let root = desks.directory.path().join("Desk A.attachments");
    std::fs::remove_dir_all(root.join(&lost)).unwrap();
    retitle(&mut a, &reference, "Sign in");

    let status = a.sync_now(&desks.remote).unwrap();

    // The run went through: the ticket is uploaded, the file is named once.
    assert_eq!(recovered(&status), (None, SyncState::NeedsAttention));
    assert_eq!((status.pending_uploads, status.pending_total), (vec![], 0));
    assert!(status.last_synced_at.is_some());
    assert_eq!(unreadable(&a), ["attachments/lost.txt"]);
    let listed = desks.remote.list(&desks.folder()).unwrap();
    assert!(
        listed
            .iter()
            .any(|file| file.name == format!("{reference} Sign in.md"))
    );
    a.sync_now(&desks.remote).unwrap();
    assert_eq!(unreadable(&a).len(), 1);
}

#[test]
fn an_attachment_that_cannot_be_saved_here_is_reported_and_records_still_sync() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    // Something is in the way of where this Attachment's bytes go.
    let root = desks.directory.path().join("Desk B.attachments");
    std::fs::create_dir_all(root.join(&attachment).join("in the way")).unwrap();
    let state = |workspace: &Workspace| {
        workspace
            .attachment_availability(std::slice::from_ref(&attachment))
            .unwrap()[0]
            .state
    };

    let status = b.sync_now(&desks.remote).unwrap();

    assert_eq!(recovered(&status), (None, SyncState::NeedsAttention));
    assert!(status.last_synced_at.is_some());
    assert_eq!(titles(&b), ["Login"]);
    assert_eq!(unreadable(&b), ["attachments/notes.txt"]);
    assert_eq!(state(&b), AttachmentAvailabilityState::NotDownloaded);

    // With the way clear, the next run fetches it and withdraws the notice.
    std::fs::remove_dir_all(root.join(&attachment)).unwrap();
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(state(&b), AttachmentAvailabilityState::Downloaded);
    assert_eq!(b.sync_notices().unwrap(), []);
}

#[test]
fn one_attachment_is_fetched_once_when_a_run_and_an_open_ask_for_it_together() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    b.set_sync_settings("Desk B", 60, AttachmentDownload::Automatic)
        .unwrap();
    let path = desks.directory.path().join("Desk B");
    let downloads = |remote: &FakeRemote| {
        remote
            .calls()
            .into_iter()
            .filter(|op| *op == RemoteOp::Download)
            .count()
    };
    let before = downloads(&desks.remote);

    // While the person's open is fetching the bytes, a scheduled run starts on
    // another connection, and a second open waits on a third.
    let waiting = std::sync::Mutex::new(None);
    let racing = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {
            let scheduled = Workspace::open(&path)
                .unwrap()
                .sync_now(&desks.remote)
                .unwrap();
            assert_eq!(scheduled.recovery, None);
            let (path, remote, id) = (path.clone(), desks.remote.clone(), attachment.clone());
            *waiting.lock().unwrap() = Some(std::thread::spawn(move || {
                Workspace::open(path)
                    .unwrap()
                    .download_attachment(&remote, &id)
            }));
            // Lets the second open find the download under way; it must pass either way.
            std::thread::sleep(std::time::Duration::from_millis(200));
        }),
        halfway: None,
        during_listing: None,
    };
    b.download_attachment(&racing, &attachment).unwrap();
    let second = waiting.lock().unwrap().take().unwrap().join().unwrap();

    second.unwrap();
    assert_eq!(downloads(&desks.remote) - before, 1);
    assert_eq!(
        std::fs::read(b.attachment_open_path(&attachment).unwrap()).unwrap(),
        BYTES
    );
    assert_eq!(b.sync_notices().unwrap(), []);
}

#[test]
fn a_download_cut_off_by_the_app_closing_is_taken_up_after_the_launch_reset() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    b.set_sync_settings("Desk B", 60, AttachmentDownload::Automatic)
        .unwrap();
    // What a download leaves when the app stops in the middle of it.
    rusqlite::Connection::open(desks.directory.path().join("Desk B"))
        .unwrap()
        .execute("UPDATE sync_attachments SET state = 'downloading'", [])
        .unwrap();
    let state = |workspace: &Workspace| {
        workspace
            .attachment_availability(std::slice::from_ref(&attachment))
            .unwrap()[0]
            .state
    };

    // A run leaves a download alone that another connection may own.
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(state(&b), AttachmentAvailabilityState::Downloading);

    b.reset_interrupted_downloads().unwrap();
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(state(&b), AttachmentAvailabilityState::Downloaded);
}

#[test]
fn renaming_an_attachment_that_is_not_downloaded_here_reaches_the_other_desks() {
    let desks = desks();
    let (mut a, reference, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();

    b.rename_attachment(&attachment, "meeting notes.txt")
        .unwrap();
    b.sync_now(&desks.remote).unwrap();
    a.sync_now(&desks.remote).unwrap();

    for desk in [&a, &b] {
        assert_eq!(
            desk.ticket_attachments(&reference).unwrap()[0].display_name,
            "meeting notes.txt"
        );
    }
    assert_eq!(b.dirty_records().unwrap(), []);
}

#[test]
fn restoring_a_backup_turns_sync_off_and_offers_to_reconnect_to_the_folder_it_used() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let path = desks.directory.path().join("Desk A");
    let backup = desks.directory.path().join("backup.sqlite3");
    a.backup(&backup).unwrap();
    a.create_ticket("After the backup").unwrap();
    a.sync_now(&desks.remote).unwrap();
    drop(a);

    Workspace::restore(&path, &backup).unwrap();
    let mut a = Workspace::open(&path).unwrap();

    // Signed in still, but no folder: a run cannot quietly bring back what
    // the restore went back on.
    let status = a.sync_status().unwrap();
    assert_eq!(
        (status.connection, status.folder),
        (SyncConnection::Choosing, None)
    );
    assert_eq!(a.sync_binding().unwrap(), None);
    assert!(matches!(a.sync_now(&desks.remote), Err(Error::Sync(_))));
    assert_eq!(titles(&a), ["Login"]);

    // The folder it used is offered to go back to, beside Upload and Download.
    let options = a.sync_setup_options(&desks.remote).unwrap();
    let offered = options.reconnect.unwrap();
    assert_eq!(
        (offered.id.as_str(), offered.name.as_str()),
        (desks.folder().as_str(), "ticketd Home")
    );
    // Going back merges what is here with the folder: what the restore went back
    // on returns, nothing is replaced.
    a.sync_reconnect(&desks.remote).unwrap();
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, None);
    let mut merged = titles(&a);
    merged.sort();
    assert_eq!(merged, ["After the backup", "Login"]);
}

#[test]
fn a_restore_point_from_before_sync_still_offers_the_folder_the_replaced_workspace_used() {
    let desks = desks();
    let path = desks.directory.path().join("Desk A");
    let mut a = Workspace::open(&path).unwrap();
    a.create_ticket("Login").unwrap();
    // Saved before this Workspace ever synced: no sign-in, no folder.
    let before = desks.directory.path().join("before-sync.sqlite3");
    a.backup(&before).unwrap();
    a.set_sync_settings("Desk A", 60, AttachmentDownload::Automatic)
        .unwrap();
    a.sync_connect("connection-1", "person@example.com")
        .unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    drop(a);

    Workspace::restore(&path, &before).unwrap();
    let a = Workspace::open(&path).unwrap();

    // This computer's own sign-in stays with it; only the content went back.
    let status = a.sync_status().unwrap();
    assert_eq!(
        (status.connection, status.account.as_deref()),
        (SyncConnection::Choosing, Some("person@example.com"))
    );
    let offered = a
        .sync_setup_options(&desks.remote)
        .unwrap()
        .reconnect
        .unwrap();
    assert_eq!(offered.name, "ticketd Home");
}

#[test]
fn a_backup_of_another_workspace_is_not_offered_the_folder_of_the_replaced_one() {
    let desks = desks();
    let (a, _, _) = desks.uploaded("Desk A");
    let mut other = desks.desk("Desk C");
    let backup = desks.directory.path().join("other.sqlite3");
    other.backup(&backup).unwrap();
    drop(other);
    drop(a);
    let path = desks.directory.path().join("Desk A");

    Workspace::restore(&path, &backup).unwrap();
    let a = Workspace::open(&path).unwrap();

    // It is not the Workspace that folder belongs to: merging it in would mix the two.
    assert_eq!(a.sync_setup_options(&desks.remote).unwrap().reconnect, None);
    assert_eq!(a.sync_binding().unwrap(), None);
}

/// A replaced Workspace of a format before sync's columns (or before sync) has no sign-in
/// to keep: the restore goes ahead. Any other reason its sync state cannot be read stops it.
#[test]
fn restoring_over_a_workspace_of_an_older_format_has_nothing_to_keep_and_goes_ahead() {
    let desks = desks();
    let mut other = desks.desk("Other Mac");
    let backup = desks.directory.path().join("other.sqlite3");
    other.backup(&backup).unwrap();
    drop(other);
    // 57 has no sync state at all; 64 has it without the last-synced columns.
    for format in [57, 64] {
        let path = desks.directory.path().join(format!("old-{format}.sqlite3"));
        ticketd_core::create_workspace_at_format_version(&path, format).unwrap();

        Workspace::restore(&path, &backup).unwrap();

        let restored = Workspace::open(&path).unwrap();
        // Nothing of this computer's was kept over it: the backup's own sign-in stands.
        assert_eq!(
            restored.sync_status().unwrap().connection_id.as_deref(),
            Some("connection-1")
        );
    }
}

#[test]
fn a_sync_state_that_cannot_be_read_stops_a_restore_before_the_workspace_changes() {
    let desks = desks();
    let path = desks.directory.path().join("Desk A");
    let mut a = desks.desk("Desk A");
    a.sync_connect("connection-1", "person@example.com")
        .unwrap();
    let mut other = desks.desk("Other Mac");
    let backup = desks.directory.path().join("other.sqlite3");
    other.backup(&backup).unwrap();
    drop((a, other));
    // A value the sync state cannot be read with: not a missing table or column.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE sync_state SET poll_interval_secs = 'soon'", [])
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let files_before = std::fs::read_dir(desks.directory.path()).unwrap().count();

    let error = Workspace::restore(&path, &backup).unwrap_err();

    assert!(!error.to_string().is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // No safety copy was made either: nothing was replaced.
    assert_eq!(
        std::fs::read_dir(desks.directory.path()).unwrap().count(),
        files_before
    );
}

/// ADR 0011: the sign-in and sync settings are this computer's, whatever the backup is of.
/// A backup of another Workspace (or from another computer) names a sign-in that is not here.
#[test]
fn restoring_a_backup_of_another_workspace_keeps_this_computers_sign_in_and_settings() {
    let desks = desks();
    let path = desks.directory.path().join("Desk A");
    let mut a = desks.desk("Desk A");
    a.set_sync_settings("Desk A", 300, AttachmentDownload::OnOpen)
        .unwrap();
    a.sync_connect("connection-1", "person@example.com")
        .unwrap();
    let mut other = Workspace::open(desks.directory.path().join("Other Mac")).unwrap();
    other
        .set_sync_settings("Other Mac", 45, AttachmentDownload::Automatic)
        .unwrap();
    other
        .sync_connect("connection-2", "someone-else@example.com")
        .unwrap();
    let backup = desks.directory.path().join("other.sqlite3");
    other.backup(&backup).unwrap();
    drop((a, other));

    Workspace::restore(&path, &backup).unwrap();
    let a = Workspace::open(&path).unwrap();

    let status = a.sync_status().unwrap();
    assert_eq!(status.connection_id.as_deref(), Some("connection-1"));
    assert_eq!(status.account.as_deref(), Some("person@example.com"));
    let settings = a.sync_settings().unwrap();
    assert_eq!(
        (
            settings.desktop_name.as_str(),
            settings.poll_interval_secs,
            settings.attachment_download
        ),
        ("Desk A", 300, AttachmentDownload::OnOpen)
    );
    // It is still not offered a folder that belongs to another Workspace.
    assert_eq!(a.sync_binding().unwrap(), None);
    assert_eq!(a.sync_setup_options(&desks.remote).unwrap().reconnect, None);
}

#[test]
fn a_run_that_changes_nothing_leaves_the_change_token_and_a_long_queue_is_paged() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    a.sync_now(&desks.remote).unwrap();
    let token = a.change_token().unwrap();

    a.sync_now(&desks.remote).unwrap();
    assert_eq!(a.change_token().unwrap(), token);

    // Keep each fixture batch well within the public batch deadline.
    for range in [0..30, 30..60] {
        a.apply_batch(
            range
                .map(|number| BatchOperation::Create {
                    name: number.to_string(),
                    title: format!("Ticket {number}"),
                    project_id: None,
                })
                .collect(),
        )
        .unwrap();
    }
    let status = a.sync_status().unwrap();
    assert_eq!(status.state, SyncState::UploadPending);
    assert_eq!(
        (status.pending_uploads.len(), status.pending_total),
        (50, 60)
    );
    assert_eq!(status.pending_uploads[0].title, "Ticket 0");
}

#[test]
fn a_device_code_given_up_stays_in_the_registry_and_is_not_taken_by_a_desk_joining() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let registry = RemoteKey::new(RemoteKind::Devices, "devices");
    let first = a.device_code().unwrap();
    a.renew_device_code().unwrap();
    a.sync_now(&desks.remote).unwrap();

    let (version, stored) = desks.file(&registry);
    let stored: serde_json::Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(stored["retired"], serde_json::json!([first]));

    // A desk joining with a code that was given up takes another.
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    let joining = b.device_code().unwrap();
    let mut edited = stored.clone();
    edited["retired"] = serde_json::json!([first, joining]);
    desks
        .remote
        .write(
            &desks.folder(),
            &registry,
            "devices.json",
            Some(&version),
            &mut Cursor::new(serde_json::to_vec(&edited).unwrap()),
        )
        .unwrap();
    b.sync_now(&desks.remote).unwrap();

    assert_ne!(b.device_code().unwrap(), joining);
    assert_ne!(b.device_code().unwrap(), first);
}

#[test]
fn a_shared_file_from_a_newer_ticketd_stops_the_run_and_is_not_rewritten() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let registry = RemoteKey::new(RemoteKind::Devices, "devices");
    let (version, stored) = desks.file(&registry);
    let mut newer: serde_json::Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(newer["format"], 1);
    // An entry this version does not know survives a rewrite by this version.
    newer["settings"] = serde_json::json!({ "shared": true });
    let write = |value: &serde_json::Value, expected: &str| {
        desks
            .remote
            .write(
                &desks.folder(),
                &registry,
                "devices.json",
                Some(expected),
                &mut Cursor::new(serde_json::to_vec(value).unwrap()),
            )
            .unwrap()
            .version
    };
    let version = write(&newer, &version);
    a.set_sync_settings("Studio", 60, AttachmentDownload::Automatic)
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    let (rewritten, stored) = desks.file(&registry);
    assert_ne!(rewritten, version);
    let stored: serde_json::Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(stored["settings"]["shared"], true);

    // A higher format is not this version's to rewrite at all.
    let mut newer = stored;
    newer["format"] = 2.into();
    let version = write(&newer, &rewritten);
    a.set_sync_settings("Den", 60, AttachmentDownload::Automatic)
        .unwrap();
    let status = a.sync_now(&desks.remote).unwrap();

    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::Error), SyncState::NeedsAttention)
    );
    assert!(status.recovery_message.unwrap().contains("newer ticketd"));
    assert_eq!(desks.file(&registry).0, version);
}

/// F49: the device list and the Attachment list are small files. One that is
/// larger than any record may be is not read into memory, and not replaced:
/// the run stops and says which file it is.
#[test]
fn a_shared_file_larger_than_a_record_may_be_stops_the_run_unread() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let registry = RemoteKey::new(RemoteKind::Devices, "devices");
    let (version, _) = desks.file(&registry);
    let huge = desks
        .remote
        .write(
            &desks.folder(),
            &registry,
            "devices.json",
            Some(&version),
            &mut Cursor::new(vec![b' '; 8 * 1024 * 1024 + 1]),
        )
        .unwrap()
        .version;
    let calls = desks.remote.calls().len();

    let status = a.sync_now(&desks.remote).unwrap();

    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::Error), SyncState::NeedsAttention)
    );
    let message = status.recovery_message.unwrap();
    assert!(message.contains("devices.json"), "{message}");
    assert!(!desks.remote.calls()[calls..].contains(&RemoteOp::Download));
    assert_eq!(desks.file(&registry).0, huge);
}

#[test]
fn an_attachment_upload_whose_answer_is_lost_repeats_without_a_second_copy() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    let extra = a
        .import_attachment_bytes("request-2", "more.txt", b"more", |_, _| true)
        .unwrap()
        .id;
    a.set_ticket_attachment(&reference, &extra, true).unwrap();
    let key = RemoteKey::new(RemoteKind::Attachment, extra.clone());

    // The bytes reach the storage, the answer does not; the next run stops
    // before it starts.
    desks.remote.drop_write(1, RemoteError::Offline);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::Offline), SyncState::SavedLocally)
    );
    assert!(status.pending_uploads.iter().any(|item| item.id == extra));
    desks.remote.fail(
        RemoteOp::List,
        1,
        RemoteError::RateLimited { retry_after: None },
    );
    a.sync_now(&desks.remote).unwrap();

    let status = a.sync_now(&desks.remote).unwrap();

    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
    assert_eq!(
        desks.remote.revisions(&desks.folder(), &key).unwrap().len(),
        1
    );
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(b.ticket_attachments(&reference).unwrap().len(), 2);
    assert_eq!(
        std::fs::read(b.attachment_open_path(&extra).unwrap()).unwrap(),
        b"more"
    );
}

fn registered(desks: &Desks) -> serde_json::Value {
    let (_, stored) = desks.file(&RemoteKey::new(RemoteKind::Devices, "devices"));
    serde_json::from_slice(&stored).unwrap()
}

#[test]
fn a_workspace_file_copied_to_another_desktop_joins_as_a_desktop_of_its_own() {
    let desks = desks();
    let mut a = desks.desk("Desk A");
    a.create_ticket("Login").unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    drop(a);
    let path = |name: &str| desks.directory.path().join(name);
    std::fs::copy(path("Desk A"), path("Desk C")).unwrap();
    let mut a = Workspace::open(path("Desk A")).unwrap();
    let mut copy = Workspace::open(path("Desk C")).unwrap();
    let shared = a.device_code().unwrap();
    assert_eq!(copy.device_code().unwrap(), shared);

    // Whichever of the two runs after the other has synced is the one that
    // finds out and gives way.
    copy.sync_now(&desks.remote).unwrap();
    a.sync_now(&desks.remote).unwrap();
    copy.sync_now(&desks.remote).unwrap();

    let codes = [a.device_code().unwrap(), copy.device_code().unwrap()];
    assert_ne!(codes[0], codes[1]);
    assert!(codes.contains(&shared), "{codes:?}");
    let registry = registered(&desks);
    assert_eq!(registry["devices"].as_object().unwrap().len(), 2);
    // The code both held is still in use, so it is not given up.
    assert_eq!(registry.get("retired"), None);

    let from_a = a.create_ticket("From A").unwrap().reference;
    let from_copy = copy.create_ticket("From the copy").unwrap().reference;
    assert_ne!(from_a, from_copy);
    a.sync_now(&desks.remote).unwrap();
    for desk in [&mut copy, &mut a] {
        let status = desk.sync_now(&desks.remote).unwrap();
        assert_eq!(status.state, SyncState::Uploaded);
    }
    for desk in [&a, &copy] {
        let mut all = titles(desk);
        all.sort();
        assert_eq!(all, ["From A", "From the copy", "Login"]);
        assert_eq!(desk.show_ticket("T-KQ1").unwrap().title, "Login");
    }
    // Neither changes again once they are apart.
    assert_eq!(
        codes,
        [a.device_code().unwrap(), copy.device_code().unwrap()]
    );
    assert_eq!(registered(&desks)["devices"].as_object().unwrap().len(), 2);
}

#[test]
fn a_desktop_that_synced_before_run_tokens_existed_keeps_its_identity() {
    let desks = desks();
    let mut a = desks.desk("Desk A");
    a.create_ticket("Login").unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    let code = a.device_code().unwrap();

    // What an earlier ticketd left: no run token here or in the registry.
    rusqlite::Connection::open(desks.directory.path().join("Desk A"))
        .unwrap()
        .execute(
            "UPDATE sync_state SET run_token = NULL, run_previous = NULL, run_due = 1",
            [],
        )
        .unwrap();
    let key = RemoteKey::new(RemoteKind::Devices, "devices");
    let (version, _) = desks.file(&key);
    let mut earlier = registered(&desks);
    for device in earlier["devices"].as_object_mut().unwrap().values_mut() {
        device.as_object_mut().unwrap().remove("run");
    }
    desks
        .remote
        .write(
            &desks.folder(),
            &key,
            "devices.json",
            Some(&version),
            &mut Cursor::new(serde_json::to_vec(&earlier).unwrap()),
        )
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    a.sync_now(&desks.remote).unwrap();

    assert_eq!(a.device_code().unwrap(), code);
    let registry = registered(&desks);
    assert_eq!(registry["devices"].as_object().unwrap().len(), 1);
}

#[test]
fn a_record_held_back_by_a_newer_format_file_is_not_a_pending_upload_and_is_put_back_if_the_file_goes()
 {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    let key = RemoteKey::new(RemoteKind::Ticket, a.show_ticket(&reference).unwrap().id);
    let (version, synced) = desks.file(&key);
    let newer = String::from_utf8(synced)
        .unwrap()
        .replacen("format: 1\n", "format: 999\n", 1);
    desks
        .remote
        .write(
            &desks.folder(),
            &key,
            "Login.md",
            Some(&version),
            &mut Cursor::new(newer.as_bytes()),
        )
        .unwrap();
    // A second file, so the folder is not taken for an emptied one later.
    a.create_ticket("Other").unwrap();
    a.sync_now(&desks.remote).unwrap();
    retitle(&mut a, &reference, "Changed here");

    let status = a.sync_now(&desks.remote).unwrap();

    // Nothing this desktop can send: it is told as a file it cannot read.
    assert_eq!((status.pending_uploads.len(), status.pending_total), (0, 0));
    assert_eq!(status.state, SyncState::NeedsAttention);
    assert_eq!(unreadable(&a).len(), 1);
    assert_eq!(desks.file(&key).1, newer.as_bytes());
    // Reading the notice does not make the held change synced.
    let notice = a.sync_notices().unwrap()[0].id.clone();
    a.set_sync_read(&[notice], true).unwrap();
    assert_eq!(a.sync_status().unwrap().state, SyncState::NeedsAttention);

    // With the file gone there is nothing left to protect.
    desks.remote.remove_file(&desks.folder(), &key);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(
        (status.pending_total, status.state),
        (0, SyncState::Uploaded)
    );
    assert_eq!(unreadable(&a), [] as [&str; 0]);
    let restored = String::from_utf8(desks.file(&key).1).unwrap();
    assert!(restored.contains("Changed here"), "{restored}");
}

/// L2: a downloaded Workspace says which file it could not take, and why.
#[test]
fn downloading_a_workspace_names_the_file_it_could_not_read_until_the_file_is_replaced() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    a.create_ticket("Other").unwrap();
    a.sync_now(&desks.remote).unwrap();
    let key = RemoteKey::new(RemoteKind::Ticket, a.show_ticket(&reference).unwrap().id);
    let (version, synced) = desks.file(&key);
    let edited = String::from_utf8(synced)
        .unwrap()
        .replacen("ref:", "priority: high\nref:", 1);
    desks
        .remote
        .write(
            &desks.folder(),
            &key,
            "Login.md",
            Some(&version),
            &mut Cursor::new(edited.as_bytes()),
        )
        .unwrap();

    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    let status = b.sync_now(&desks.remote).unwrap();

    assert_eq!(titles(&b), ["Other"]);
    assert_eq!(status.state, SyncState::NeedsAttention);
    let notices = b.sync_notices().unwrap();
    assert!(
        matches!(&notices[..], [notice] if matches!(&notice.notice, SyncNoticeKind::UnreadableFile { path, reason } if path == "tickets/Login.md" && reason.contains("unknown field 'priority'"))),
        "{notices:?}"
    );

    // The next change on a desktop that holds the ticket brings it over.
    a.sync_now(&desks.remote).unwrap();
    retitle(&mut a, &reference, "Login again");
    a.sync_now(&desks.remote).unwrap();
    let status = b.sync_now(&desks.remote).unwrap();
    assert_eq!(titles(&b).len(), 2);
    assert_eq!(unreadable(&b), [] as [&str; 0]);
    assert_ne!(status.state, SyncState::NeedsAttention);
}

fn availability_of(workspace: &Workspace, attachment: &str) -> AttachmentAvailabilityState {
    workspace
        .attachment_availability(&[attachment.to_owned()])
        .unwrap()[0]
        .state
}

#[test]
fn a_passing_storage_failure_during_an_attachment_download_fails_the_run_and_leaves_no_notice() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    b.set_sync_settings("Desk B", 60, AttachmentDownload::Automatic)
        .unwrap();

    // The storage answers with a failure of its own.
    desks.remote.fail(
        RemoteOp::Download,
        1,
        RemoteError::Other("the storage answered 503".into()),
    );
    let status = b.sync_now(&desks.remote).unwrap();
    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::Error), SyncState::NeedsAttention)
    );

    // The transfer ends before all the bytes arrived.
    let cut = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {}),
        halfway: Some(Box::new(|| false)),
        during_listing: None,
    };
    let status = b.sync_now(&cut).unwrap();
    assert_eq!(
        recovered(&status),
        (Some(SyncRecovery::Error), SyncState::NeedsAttention)
    );
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::NotDownloaded
    );

    // Neither is a fault of the file: the next run fetches it, and nothing is left to read.
    let status = b.sync_now(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::Uploaded));
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::Downloaded
    );
    assert_eq!(b.sync_notices().unwrap(), []);
}

#[test]
fn an_attachment_folder_that_cannot_be_made_here_is_reported() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    // A file sits where this Workspace keeps its Attachments.
    let root = desks.directory.path().join("Desk B.attachments");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::write(&root, "in the way").unwrap();

    let status = b.sync_now(&desks.remote).unwrap();

    assert_eq!(recovered(&status), (None, SyncState::NeedsAttention));
    assert_eq!(unreadable(&b), ["attachments/notes.txt"]);

    std::fs::remove_file(&root).unwrap();
    b.sync_now(&desks.remote).unwrap();
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::Downloaded
    );
}

#[test]
fn a_download_under_way_in_a_backup_or_at_disconnect_does_not_stay_under_way() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    let path = desks.directory.path().join("Desk B");
    let under_way = || {
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("UPDATE sync_attachments SET state = 'downloading'", [])
            .unwrap();
    };

    under_way();
    b.sync_disconnect().unwrap();
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::NotDownloaded
    );

    under_way();
    let backup = desks.directory.path().join("backup.sqlite3");
    b.backup(&backup).unwrap();
    drop(b);
    Workspace::restore(&path, &backup).unwrap();
    let b = Workspace::open(&path).unwrap();
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::NotDownloaded
    );
}

#[test]
fn a_slow_download_shows_it_is_moving_well_before_a_megabyte_arrived() {
    let desks = desks();
    let mut a = desks.desk("Desk A");
    let reference = a.create_ticket("Login").unwrap().reference;
    let large = vec![7_u8; 200 * 1024];
    let attachment = a
        .import_attachment_bytes("request-1", "large.bin", &large, |_, _| true)
        .unwrap()
        .id;
    a.set_ticket_attachment(&reference, &attachment, true)
        .unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();

    assert_eq!(b.sync_status().unwrap().attachment_downloads.count, 0);

    // Claiming the download moves the token. Later progress must be visible
    // while the token stays at the value from the claim.
    let started = std::sync::Mutex::new(None);
    let seen = std::sync::Mutex::new(None);
    let slow = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {
            let other = Workspace::open(desks.directory.path().join("Desk B")).unwrap();
            let downloading = other.sync_status().unwrap().attachment_downloads;
            assert_eq!((downloading.count, downloading.bytes_left), (1, 200 * 1024));
            *started.lock().unwrap() = Some(other.change_token().unwrap());
        }),
        during_listing: None,
        halfway: Some(Box::new(|| {
            let other = Workspace::open(desks.directory.path().join("Desk B")).unwrap();
            let found = other
                .attachment_availability(std::slice::from_ref(&attachment))
                .unwrap();
            assert_eq!(
                other.change_token().unwrap(),
                started.lock().unwrap().unwrap()
            );
            let downloading = other.sync_status().unwrap().attachment_downloads;
            assert_eq!((downloading.count, downloading.bytes_left), (1, 100 * 1024));
            *seen.lock().unwrap() = found[0].progress;
            true
        })),
    };
    b.download_attachment(&slow, &attachment).unwrap();

    let progress = seen.lock().unwrap().unwrap();
    assert!((1..=50).contains(&progress), "{progress}");
    assert_eq!(b.sync_status().unwrap().attachment_downloads.count, 0);
}

#[test]
fn tickets_made_on_both_copies_before_the_copy_is_detected_are_reported_not_merged() {
    let desks = desks();
    let mut a = desks.desk("Desk A");
    a.create_ticket("Login").unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    drop(a);
    let path = |name: &str| desks.directory.path().join(name);
    std::fs::copy(path("Desk A"), path("Desk C")).unwrap();
    let mut a = Workspace::open(path("Desk A")).unwrap();
    let mut copy = Workspace::open(path("Desk C")).unwrap();
    let from_a = a.create_ticket("From A").unwrap().reference;
    let from_copy = copy.create_ticket("From the copy").unwrap().reference;
    assert_eq!(from_a, from_copy);

    a.sync_now(&desks.remote).unwrap();
    copy.sync_now(&desks.remote).unwrap();
    a.sync_now(&desks.remote).unwrap();

    assert_eq!(a.show_ticket(&from_a).unwrap().title, "From A");
    assert_eq!(copy.show_ticket(&from_a).unwrap().title, "From the copy");
    for desk in [&a, &copy] {
        assert_eq!(titles(desk).len(), 2);
        assert_eq!(unreadable(desk).len(), 1);
    }
    assert_ne!(a.device_code().unwrap(), copy.device_code().unwrap());
}

#[test]
fn runs_with_nothing_to_send_write_nothing_after_the_first_of_an_app_session() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let writes = |desks: &Desks| {
        desks
            .remote
            .calls()
            .into_iter()
            .filter(|op| *op == RemoteOp::Write)
            .count()
    };

    let before = writes(&desks);
    for _ in 0..3 {
        a.sync_now(&desks.remote).unwrap();
    }
    assert_eq!(writes(&desks), before);

    // The next launch writes this desk's run token once.
    let token = registered(&desks)["devices"].clone();
    a = desks.launched_again("Desk A");
    for _ in 0..3 {
        a.sync_now(&desks.remote).unwrap();
    }
    assert_eq!(writes(&desks), before + 1);
    assert_ne!(registered(&desks)["devices"], token);
}

fn identity(desks: &Desks, desk: &Workspace) -> (Vec<String>, String) {
    let devices = registered(desks)["devices"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    (devices, desk.device_code().unwrap())
}

#[test]
fn a_run_token_write_that_fails_or_whose_answer_is_lost_does_not_make_a_desktop_a_copy() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let before = identity(&desks, &a);
    assert_eq!(before.0.len(), 1);

    // The write arrives, its answer does not.
    a = desks.launched_again("Desk A");
    desks.remote.drop_write(1, RemoteError::Offline);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, Some(SyncRecovery::Offline));
    assert_eq!(a.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(identity(&desks, &a), before);

    // The write does not arrive.
    a = desks.launched_again("Desk A");
    desks.remote.fail(RemoteOp::Write, 1, RemoteError::Offline);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, Some(SyncRecovery::Offline));
    assert_eq!(a.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(a.sync_now(&desks.remote).unwrap().recovery, None);
    assert_eq!(identity(&desks, &a), before);
}

#[test]
fn two_processes_on_one_workspace_file_starting_together_stay_one_desktop() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let before = identity(&desks, &a);
    a = desks.launched_again("Desk A");
    // A second process runs its first sync between this run reading what the
    // Workspace stores and reading the registry.
    let once = std::sync::atomic::AtomicBool::new(false);
    let overlapping = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {}),
        halfway: None,
        during_listing: Some(Box::new(|| {
            if !once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let mut other = desks.launched_again("Desk A");
                assert_eq!(other.sync_now(&desks.remote).unwrap().recovery, None);
            }
        })),
    };

    assert_eq!(a.sync_now(&overlapping).unwrap().recovery, None);
    assert_eq!(a.sync_now(&desks.remote).unwrap().recovery, None);

    assert_eq!(identity(&desks, &a), before);
}

#[test]
fn a_run_never_overlaps_another_run_of_the_same_workspace_file() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    retitle(&mut a, &reference, "Renamed");
    // While `a` lists the folder, another handle on the same file asks to run.
    let refused: std::sync::Mutex<Option<(SyncStatus, usize)>> = std::sync::Mutex::new(None);
    let overlapping = Hooked {
        remote: desks.remote.clone(),
        during_download: Box::new(|| {}),
        halfway: None,
        during_listing: Some(Box::new(|| {
            let mut guard = refused.lock().unwrap();
            if guard.is_none() {
                let mut other = Workspace::open(desks.directory.path().join("Desk A")).unwrap();
                let calls = desks.remote.calls().len();
                let status = other.sync_now(&desks.remote).unwrap();
                *guard = Some((status, desks.remote.calls().len() - calls));
            }
        })),
    };

    let status = a.sync_now(&overlapping).unwrap();
    assert!(!status.run_in_progress);
    assert_eq!(status.pending_uploads, []);

    // The second run did nothing: no call to the storage, the change still
    // waiting, and the status says why.
    let (second, calls) = refused.lock().unwrap().take().unwrap();
    assert_eq!(calls, 0);
    assert!(second.run_in_progress);
    assert_eq!(second.pending_total, 1);
    assert_eq!(second.recovery, None);

    // Once the run has ended, the Workspace file can run again.
    let mut again = Workspace::open(desks.directory.path().join("Desk A")).unwrap();
    assert!(!again.sync_now(&desks.remote).unwrap().run_in_progress);
}

#[test]
fn a_run_ending_in_a_recovery_state_gives_the_workspace_file_back() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    desks.remote.fail(RemoteOp::List, 1, RemoteError::Offline);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, Some(SyncRecovery::Offline));
    assert!(!status.run_in_progress);

    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!((status.recovery, status.run_in_progress), (None, false));
}

#[test]
fn the_first_run_after_a_launch_begins_the_session_without_being_asked() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    b.set_sync_settings("Desk B", 60, AttachmentDownload::Automatic)
        .unwrap();
    drop(b);
    // What a download leaves when the app stops in the middle of it.
    let cut_off = || {
        rusqlite::Connection::open(desks.directory.path().join("Desk B"))
            .unwrap()
            .execute("UPDATE sync_attachments SET state = 'downloading'", [])
            .unwrap();
    };
    let state = |workspace: &Workspace| {
        workspace
            .attachment_availability(std::slice::from_ref(&attachment))
            .unwrap()[0]
            .state
    };
    cut_off();
    let mut launched = desks.launched_again("Desk B");
    assert_eq!(state(&launched), AttachmentAvailabilityState::Downloading);

    launched.sync_now(&desks.remote).unwrap();
    assert_eq!(state(&launched), AttachmentAvailabilityState::Downloaded);

    // Only the first run of a launch does that: a download under way later
    // may belong to another connection.
    cut_off();
    launched.sync_now(&desks.remote).unwrap();
    assert_eq!(state(&launched), AttachmentAvailabilityState::Downloading);
}

#[test]
fn an_attachment_download_that_keeps_failing_becomes_a_notice_and_runs_succeed_again() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    b.set_sync_settings("Desk B", 60, AttachmentDownload::Automatic)
        .unwrap();
    let refuse = || {
        desks.remote.fail(
            RemoteOp::Download,
            1,
            RemoteError::Other("the storage refuses this file".into()),
        );
    };

    // The first failures may pass, so they fail the run, naming the Attachment.
    for _ in 0..2 {
        refuse();
        let status = b.sync_now(&desks.remote).unwrap();
        assert_eq!(status.recovery, Some(SyncRecovery::Error));
        let message = status.recovery_message.unwrap();
        assert!(message.contains("notes.txt"), "{message}");
        assert_eq!(b.sync_notices().unwrap(), []);
    }

    // The third is this one file's trouble: told once, and the run succeeds.
    refuse();
    let status = b.sync_now(&desks.remote).unwrap();
    assert_eq!(recovered(&status), (None, SyncState::NeedsAttention));
    assert!(status.last_synced_at.is_some());
    assert_eq!(unreadable(&b), ["attachments/notes.txt"]);

    // Runs leave it alone from here on.
    let before = desks.remote.calls().len();
    let status = b.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, None);
    assert_eq!(status.attachment_downloads.count, 0);
    assert!(!desks.remote.calls()[before..].contains(&RemoteOp::Download));

    // Asking for it still tries, and a success is a success.
    b.download_attachment(&desks.remote, &attachment).unwrap();
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::Downloaded
    );
    // Its failure is no longer true, so the notice is withdrawn (F35).
    assert_eq!(b.sync_notices().unwrap(), []);
}

/// F47: the folder is deleted and one desktop uploads everything again. Every
/// file is then a new one, made after the files the desktops last synced, so
/// the others keep their merge base: edits to different fields combine and
/// nobody is asked anything.
#[test]
fn a_folder_uploaded_again_by_one_desk_merges_the_others_edits_without_review() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    let mut c = desks.joined("Desk C", AttachmentDownload::Automatic);
    for desk in [&mut b, &mut c, &mut a] {
        assert_eq!(desk.sync_now(&desks.remote).unwrap().recovery, None);
    }
    let folder = desks.folder();
    retitle(&mut b, &reference, "Sign in");
    c.change_ticket(
        &reference,
        TicketPatch {
            status: Some(ticketd_core::Status::InProgress),
            ..Default::default()
        },
    )
    .unwrap();

    desks.remote.remove_folder(&folder);
    let status = a.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, Some(SyncRecovery::FolderMissing));
    desks.remote.set_now("2026-01-02T00:00:00Z");
    assert_eq!(a.sync_recover(&desks.remote).unwrap().recovery, None);

    for _ in 0..3 {
        for desk in [&mut b, &mut c, &mut a] {
            let status = desk.sync_now(&desks.remote).unwrap();
            assert_eq!(status.recovery, None);
            assert_eq!(status.needs_review, []);
        }
    }
    for desk in [&a, &b, &c] {
        let ticket = desk.show_ticket(&reference).unwrap();
        assert_eq!(ticket.title, "Sign in");
        assert_eq!(ticket.status, ticketd_core::Status::InProgress);
        assert_eq!(desk.sync_conflicts().unwrap(), []);
    }
}

/// F40: format 61 was in use before `sync_attachments.attempts` joined it, so a
/// Workspace at 61 can lack the column. Format 62 adds it.
#[test]
fn a_format_61_workspace_without_download_attempts_gains_the_column() {
    let desks = desks();
    let path = synced_workspace_at_format(&desks, 61);
    let mut desk = Workspace::open(&path).unwrap();
    assert_eq!(desk.sync_now(&desks.remote).unwrap().recovery, None);
    drop(desk);
    let migrated = rusqlite::Connection::open(&path).unwrap();
    let attempts: i64 = migrated
        .query_row(
            "SELECT COALESCE(SUM(attempts), 0) FROM sync_attachments",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(attempts, 0);
}

/// F42: bytes that arrive but cannot be saved on this device (a full disk,
/// something in the way) must not be fetched again by every run.
#[test]
fn an_attachment_that_cannot_be_saved_here_is_not_downloaded_again_by_every_run() {
    let desks = desks();
    let (_a, _, attachment) = desks.uploaded("Desk A");
    let mut b = desks.joined("Desk B", AttachmentDownload::OnOpen);
    b.sync_now(&desks.remote).unwrap();
    // Something else sits where the Attachment's files go.
    let taken = desks
        .directory
        .path()
        .join("Desk B.attachments")
        .join(&attachment);
    std::fs::create_dir_all(taken.join("in the way")).unwrap();
    b.set_sync_settings("Desk B", 60, AttachmentDownload::Automatic)
        .unwrap();
    let downloads = |b: &mut Workspace| {
        let before = desks.remote.calls().len();
        let status = b.sync_now(&desks.remote).unwrap();
        let fetched = desks.remote.calls()[before..]
            .iter()
            .filter(|op| **op == RemoteOp::Download)
            .count();
        (fetched, status)
    };

    let tried: usize = (0..5).map(|_| downloads(&mut b).0).sum();
    assert_eq!(tried, 3);
    let (fetched, status) = downloads(&mut b);
    assert_eq!(fetched, 0);
    assert_eq!(status.attachment_downloads.count, 0);
    assert_eq!(unreadable(&b), ["attachments/notes.txt"]);
    // The viewer is told why, from the same notice.
    let failure = b
        .attachment_availability(std::slice::from_ref(&attachment))
        .unwrap()
        .remove(0)
        .failure;
    assert!(failure.is_some_and(|reason| !reason.is_empty()));

    // With the way clear, asking for it fetches it and withdraws the notice.
    std::fs::remove_dir_all(&taken).unwrap();
    b.download_attachment(&desks.remote, &attachment).unwrap();
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::Downloaded
    );
    assert_eq!(b.sync_notices().unwrap(), []);
}

/// L2: a desktop that disconnected goes back to its folder as after a long
/// time offline, instead of uploading or downloading a Workspace again.
#[test]
fn reconnecting_to_the_folder_last_synced_merges_both_sides_and_keeps_this_desktops_identity() {
    let desks = desks();
    let (mut a, login, attachment) = desks.uploaded("Desk A");
    let search = a.create_ticket("Search").unwrap().reference;
    a.sync_now(&desks.remote).unwrap();
    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    let code = b.device_code().unwrap();
    let devices = registered(&desks);
    let folder = desks.folder();

    b.sync_disconnect().unwrap();
    // Signed out and in again, also through "Use another account" on the way.
    b.sync_connect("connection-2", "person@example.com")
        .unwrap();
    b.sync_disconnect().unwrap();
    b.sync_connect("connection-2", "person@example.com")
        .unwrap();
    let in_progress = TicketPatch {
        status: Some(ticketd_core::Status::InProgress),
        ..Default::default()
    };
    a.change_ticket(&login, in_progress).unwrap();
    retitle(&mut b, &login, "Log on");
    retitle(&mut a, &search, "Find");
    retitle(&mut b, &search, "Look up");
    a.create_ticket("Made on A").unwrap();
    b.create_ticket("Made on B").unwrap();
    a.sync_now(&desks.remote).unwrap();

    let options = b.sync_setup_options(&desks.remote).unwrap();
    let offered = options.reconnect.unwrap();
    assert_eq!(
        (offered.id.as_str(), offered.name.as_str()),
        (folder.as_str(), "ticketd Home")
    );
    // Upload and Download are still there to choose.
    assert_eq!(options.existing.len(), 1);

    let status = b.sync_reconnect(&desks.remote).unwrap();
    assert_eq!(
        (status.connection, status.first_sync),
        (SyncConnection::Connected, None)
    );
    let status = b.sync_now(&desks.remote).unwrap();

    assert_eq!(status.recovery, None);
    let review: Vec<_> = status
        .needs_review
        .iter()
        .map(|item| (item.reference.as_deref(), item.title.as_str()))
        .collect();
    assert_eq!(review, [(Some(search.as_str()), "Look up")]);
    let merged = b.show_ticket(&login).unwrap();
    assert_eq!(
        (merged.title.as_str(), merged.status),
        ("Log on", ticketd_core::Status::InProgress)
    );
    a.sync_now(&desks.remote).unwrap();
    assert_eq!(a.show_ticket(&login).unwrap().title, "Log on");
    for desk in [&a, &b] {
        let mut all = titles(desk);
        all.sort();
        assert_eq!(all.len(), 4, "{all:?}");
        assert!(all.contains(&"Made on A".into()) && all.contains(&"Made on B".into()));
    }
    // The same desktop as before: its code, its entry, its files.
    assert_eq!(b.device_code().unwrap(), code);
    let after = registered(&desks);
    assert_eq!(
        after["devices"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        devices["devices"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>()
    );
    assert_eq!(after.get("retired"), devices.get("retired"));
    assert_eq!(
        availability_of(&b, &attachment),
        AttachmentAvailabilityState::Downloaded
    );
    assert_eq!(
        std::fs::read(b.attachment_open_path(&attachment).unwrap()).unwrap(),
        BYTES
    );
    assert_eq!(desks.remote.folders().unwrap().len(), 1);
}

#[test]
fn reconnect_is_not_offered_to_another_account_or_a_missing_folder() {
    let desks = desks();
    let (mut a, _, _) = desks.uploaded("Desk A");
    let offered = |desk: &Workspace| desk.sync_setup_options(&desks.remote).unwrap().reconnect;
    // Never disconnected: nothing to go back to.
    assert_eq!(offered(&desks.desk("Desk B")), None);

    a.sync_disconnect().unwrap();
    a.sync_connect("connection-2", "other@example.com").unwrap();
    assert_eq!(offered(&a), None);
    assert!(matches!(
        a.sync_reconnect(&desks.remote),
        Err(Error::Sync(_))
    ));
    assert_eq!(
        a.sync_status().unwrap().connection,
        SyncConnection::Choosing
    );

    a.sync_connect("connection-3", "person@example.com")
        .unwrap();
    assert!(offered(&a).is_some());

    let mut b = desks.joined("Desk B", AttachmentDownload::Automatic);
    b.sync_now(&desks.remote).unwrap();
    b.sync_disconnect().unwrap();
    b.sync_connect("connection-1", "person@example.com")
        .unwrap();
    assert!(offered(&b).is_some());
    desks.remote.remove_folder(&desks.folder());
    assert_eq!(offered(&b), None);
    assert!(matches!(
        b.sync_reconnect(&desks.remote),
        Err(Error::Sync(_))
    ));
}

/// Format 65 remembers the folder a disconnected Workspace last synced with.
#[test]
fn a_format_64_workspace_gains_the_remembered_folder() {
    let desks = desks();
    let path = synced_workspace_at_format(&desks, 64);
    let mut desk = Workspace::open(&path).unwrap();
    desk.sync_disconnect().unwrap();
    desk.sync_connect("connection-1", "person@example.com")
        .unwrap();
    let options = desk.sync_setup_options(&desks.remote).unwrap();
    assert_eq!(options.reconnect.unwrap().name, "ticketd Home");
}

fn s3(bucket: &str, prefix: &str, profile: &str) -> S3Binding {
    S3Binding {
        bucket: bucket.into(),
        prefix: prefix.into(),
        profile: profile.into(),
        aws_cli_path: Some("/opt/homebrew/bin/aws".into()),
        // AWS's own S3, recorded as the empty endpoint.
        endpoint: Some(String::new()),
    }
}

const IDENTITY: &str = "arn:aws:sts::123456789012:assumed-role/Admin/mina";

/// Format 98 records which storage the binding uses; every earlier binding is
/// a Google Drive one.
#[test]
fn a_format_97_workspace_with_a_drive_binding_becomes_a_google_drive_binding_and_keeps_syncing() {
    let desks = desks();
    let path = desks.directory.path().join("a");
    ticketd_core::create_workspace_at_format_version(&path, 97).unwrap();
    let fixture = rusqlite::Connection::open(&path).unwrap();
    let folder: String = fixture
        .query_row("SELECT id FROM attachment_workspace", [], |row| row.get(0))
        .unwrap();
    desks.remote.ensure_folder(&folder, "ticketd Home").unwrap();
    fixture
        .execute(
            "UPDATE sync_state SET connection = 'connection-1', account = 'person@example.com',
             folder = ?1, folder_name = 'ticketd Home'",
            [&folder],
        )
        .unwrap();
    drop(fixture);

    let mut desk = Workspace::open(&path).unwrap();
    let binding = desk.sync_binding().unwrap().unwrap();
    assert_eq!(binding.provider, SyncProvider::GoogleDrive);
    assert_eq!(binding.s3, None);
    assert_eq!(binding.folder_id, folder);
    let status = desk.sync_status().unwrap();
    assert_eq!(status.provider, SyncProvider::GoogleDrive);
    assert_eq!(status.s3, None);

    let added = desk.create_ticket("After the upgrade").unwrap().reference;
    let status = desk.sync_now(&desks.remote).unwrap();
    assert_eq!((status.recovery, status.state), (None, SyncState::Uploaded));
    let mut other = desks.joined("b", AttachmentDownload::Automatic);
    other.sync_now(&desks.remote).unwrap();
    assert_eq!(
        other.show_ticket(&added).unwrap().title,
        "After the upgrade"
    );
}

/// Format 99 records which S3 service the bucket was reached through. A binding made before
/// has none recorded, and the desktop records it from the profile on its next successful build.
#[test]
fn a_format_98_s3_binding_has_no_endpoint_recorded_until_the_desktop_records_one() {
    let desks = desks();
    let path = desks.directory.path().join("a");
    ticketd_core::create_workspace_at_format_version(&path, 98).unwrap();
    let fixture = rusqlite::Connection::open(&path).unwrap();
    fixture
        .execute(
            "UPDATE sync_state SET provider = 's3', s3_bucket = 'notes-bucket', s3_prefix = 'ticketd/',
             aws_profile = 'work', account = ?1, folder = (SELECT id FROM attachment_workspace),
             folder_name = 'ticketd Home'",
            [IDENTITY],
        )
        .unwrap();
    drop(fixture);

    let mut desk = Workspace::open(&path).unwrap();
    let bound = desk.sync_binding().unwrap().unwrap().s3.unwrap();
    assert_eq!(bound.endpoint, None);
    assert_eq!(bound.bucket, "notes-bucket");

    desk.sync_record_s3_endpoint("http://minio.example.com:9000")
        .unwrap();
    let recorded = |desk: &Workspace| desk.sync_binding().unwrap().unwrap().s3.unwrap().endpoint;
    assert_eq!(
        recorded(&desk).as_deref(),
        Some("http://minio.example.com:9000")
    );
    // What is recorded is never replaced by a later build: a changed profile is refused instead.
    desk.sync_record_s3_endpoint("").unwrap();
    assert_eq!(
        recorded(&desk).as_deref(),
        Some("http://minio.example.com:9000")
    );
}

#[test]
fn a_bound_workspace_keeps_the_s3_service_it_was_connected_through() {
    let desks = desks();
    let mut desk = Workspace::open(desks.directory.path().join("a")).unwrap();
    let on = |endpoint: &str, profile: &str| S3Binding {
        endpoint: Some(endpoint.into()),
        ..s3("one", "ticketd/", profile)
    };
    // Before a folder is chosen the connection is only a choice, so another service is fine.
    desk.sync_connect_s3(&on("", "work"), IDENTITY).unwrap();
    let status = desk
        .sync_connect_s3(&on("http://minio.example.com:9000", "work"), IDENTITY)
        .unwrap();
    assert_eq!(
        status.s3.unwrap().endpoint.as_deref(),
        Some("http://minio.example.com:9000")
    );
    desk.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();

    // The same service through another profile is this desktop's own choice.
    desk.sync_connect_s3(&on("http://minio.example.com:9000", "personal"), IDENTITY)
        .unwrap();
    // Another service is the person's decision to make, by disconnecting.
    for other in ["", "http://other.example.com:9000"] {
        let refused = desk.sync_connect_s3(&on(other, "work"), IDENTITY);
        assert!(
            matches!(&refused, Err(Error::Sync(message)) if message.contains("disconnect")),
            "{other}: {refused:?}"
        );
    }
    // A caller that does not know the endpoint leaves the recorded one.
    let status = desk
        .sync_connect_s3(
            &S3Binding {
                endpoint: None,
                ..on("", "again")
            },
            IDENTITY,
        )
        .unwrap();
    assert_eq!(
        status.s3.unwrap().endpoint.as_deref(),
        Some("http://minio.example.com:9000")
    );

    // After a disconnect the bucket may be connected through another service.
    desk.sync_disconnect().unwrap();
    let status = desk.sync_connect_s3(&on("", "work"), IDENTITY).unwrap();
    assert_eq!(status.s3.unwrap().endpoint.as_deref(), Some(""));
}

#[test]
fn a_binding_to_s3_reports_its_provider_and_location_in_status_and_binding() {
    let desks = desks();
    let mut desk = Workspace::open(desks.directory.path().join("a")).unwrap();
    let bucket = s3("notes-bucket", "ticketd/", "work");
    let choosing = desk.sync_connect_s3(&bucket, IDENTITY).unwrap();
    assert_eq!(choosing.connection, SyncConnection::Choosing);
    assert_eq!(choosing.provider, SyncProvider::S3);
    assert_eq!(choosing.s3, Some(bucket.clone()));
    assert_eq!(choosing.account.as_deref(), Some(IDENTITY));
    assert_eq!(desk.sync_binding().unwrap(), None);

    desk.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    let binding = desk.sync_binding().unwrap().unwrap();
    assert_eq!(binding.provider, SyncProvider::S3);
    assert_eq!(binding.s3, Some(bucket.clone()));
    assert_eq!(binding.connection_id, None);
    let status = desk.sync_now(&desks.remote).unwrap();
    assert_eq!(
        (status.provider, status.s3),
        (SyncProvider::S3, Some(bucket))
    );

    // Signing out forgets the location; Google Drive is what is offered again.
    let status = desk.sync_disconnect().unwrap();
    assert_eq!(
        (status.provider, status.s3),
        (SyncProvider::GoogleDrive, None)
    );
}

#[test]
fn the_aws_program_chosen_before_connecting_is_kept_for_this_desktop_and_recorded_on_connect() {
    let desks = desks();
    let mut desk = Workspace::open(desks.directory.path().join("a")).unwrap();
    assert_eq!(desk.sync_aws_cli_path().unwrap(), None);

    // Chosen while nothing is connected yet.
    desk.set_sync_aws_cli_path(Some("/Users/mina/.local/bin/aws"))
        .unwrap();
    assert_eq!(
        desk.sync_aws_cli_path().unwrap().as_deref(),
        Some("/Users/mina/.local/bin/aws")
    );

    // Connecting records it as the binding's program.
    let mut bucket = s3("notes-bucket", "ticketd/", "work");
    bucket.aws_cli_path = Some("/Users/mina/.local/bin/aws".into());
    let status = desk.sync_connect_s3(&bucket, IDENTITY).unwrap();
    assert_eq!(status.s3, Some(bucket));

    // Choosing another program while connected changes the one sync runs.
    desk.set_sync_aws_cli_path(Some("/opt/pipx/bin/aws"))
        .unwrap();
    let status = desk.sync_status().unwrap();
    assert_eq!(
        status.s3.unwrap().aws_cli_path.as_deref(),
        Some("/opt/pipx/bin/aws")
    );

    // It is this desktop's, not the binding's: disconnecting keeps it.
    desk.sync_disconnect().unwrap();
    assert_eq!(
        desk.sync_aws_cli_path().unwrap().as_deref(),
        Some("/opt/pipx/bin/aws")
    );
    desk.set_sync_aws_cli_path(None).unwrap();
    assert_eq!(desk.sync_aws_cli_path().unwrap(), None);
}

#[test]
fn a_bucket_or_prefix_the_s3_storage_would_refuse_is_not_recorded_as_a_binding() {
    let desks = desks();
    let mut desk = Workspace::open(desks.directory.path().join("a")).unwrap();
    for (bucket, prefix) in [
        ("My_Bucket", "ticketd/"),
        ("ab", "ticketd/"),
        ("notes-bucket", "my prefix/"),
        ("notes-bucket", "team//ticketd/"),
        ("notes-bucket", "/ticketd/"),
    ] {
        assert!(
            matches!(
                desk.sync_connect_s3(&s3(bucket, prefix, "work"), IDENTITY),
                Err(Error::Sync(_))
            ),
            "{bucket} {prefix}"
        );
    }
    // Nothing was recorded, so the Workspace still offers the choice of a storage.
    assert_eq!(desk.sync_status().unwrap().s3, None);
}

#[test]
fn a_bound_workspace_is_not_connected_to_another_storage_or_bucket() {
    let desks = desks();
    let mut desk = Workspace::open(desks.directory.path().join("a")).unwrap();
    desk.sync_connect_s3(&s3("one", "ticketd/", "work"), IDENTITY)
        .unwrap();
    desk.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();

    for other in [s3("two", "ticketd/", "work"), s3("one", "other/", "work")] {
        assert!(matches!(
            desk.sync_connect_s3(&other, IDENTITY),
            Err(Error::Sync(_))
        ));
    }
    assert!(matches!(
        desk.sync_connect("connection-1", "person@example.com"),
        Err(Error::Sync(_))
    ));
    // Another profile reaching the same bucket is this desktop's own choice.
    let status = desk
        .sync_connect_s3(&s3("one", "ticketd/", "personal"), IDENTITY)
        .unwrap();
    assert_eq!(status.s3.unwrap().profile, "personal");
}

#[test]
fn a_folder_bound_by_another_connection_while_s3_is_connected_is_not_given_another_bucket() {
    // `sync_connect_s3` reads the binding, then writes: another connection to the same
    // Workspace file that binds a folder in between must not be overwritten.
    let desks = desks();
    let path = desks.directory.path().join("a");
    let mut desk = Workspace::open(&path).unwrap();
    desk.sync_connect_s3(&s3("one", "ticketd/", "work"), IDENTITY)
        .unwrap();

    let other = rusqlite::Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let connecting = std::thread::spawn(move || {
        let outcome = desk.sync_connect_s3(&s3("two", "ticketd/", "work"), IDENTITY);
        (desk, outcome)
    });
    // The connect is under way, held up by the other connection's write lock.
    std::thread::sleep(std::time::Duration::from_millis(400));
    other
        .execute_batch(
            "UPDATE sync_state SET folder = 'bound-by-other', folder_name = 'Home', s3_bucket = 'one'; COMMIT",
        )
        .unwrap();

    let (desk, outcome) = connecting.join().unwrap();
    assert!(matches!(outcome, Err(Error::Sync(_))), "{outcome:?}");
    assert_eq!(desk.sync_status().unwrap().s3.unwrap().bucket, "one");
}

#[test]
fn a_folder_bound_by_another_connection_while_drive_is_connected_is_not_kept_by_drive() {
    // `sync_connect` reads the binding, then writes: another connection to the same
    // Workspace file that binds an S3 folder in between must not have its folder kept by a
    // Drive update that clears the S3 settings.
    let desks = desks();
    let path = desks.directory.path().join("a");
    let mut desk = Workspace::open(&path).unwrap();
    desk.sync_connect_s3(&s3("one", "ticketd/", "work"), IDENTITY)
        .unwrap();

    let other = rusqlite::Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let connecting = std::thread::spawn(move || {
        let outcome = desk.sync_connect("connection-1", "person@example.com");
        (desk, outcome)
    });
    // The connect is under way, held up by the other connection's write lock.
    std::thread::sleep(std::time::Duration::from_millis(400));
    other
        .execute_batch(
            "UPDATE sync_state SET folder = 'bound-by-other', folder_name = 'Home'; COMMIT",
        )
        .unwrap();

    let (desk, outcome) = connecting.join().unwrap();
    assert!(matches!(outcome, Err(Error::Sync(_))), "{outcome:?}");
    assert_eq!(desk.sync_status().unwrap().provider, SyncProvider::S3);
}

#[test]
fn reconnect_is_offered_for_the_same_bucket_prefix_and_folder_of_an_s3_binding() {
    let desks = desks();
    let mut desk = Workspace::open(desks.directory.path().join("a")).unwrap();
    desk.sync_connect_s3(&s3("one", "ticketd/", "work"), IDENTITY)
        .unwrap();
    desk.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    desk.sync_now(&desks.remote).unwrap();
    let folder = desks.folder();
    let offered = |desk: &Workspace| desk.sync_setup_options(&desks.remote).unwrap().reconnect;

    desk.sync_disconnect().unwrap();
    for other in [s3("two", "ticketd/", "work"), s3("one", "other/", "work")] {
        desk.sync_connect_s3(&other, IDENTITY).unwrap();
        assert_eq!(offered(&desk), None);
        assert!(matches!(
            desk.sync_reconnect(&desks.remote),
            Err(Error::Sync(_))
        ));
    }
    // Another provider offers nothing, whatever its account.
    desk.sync_connect("connection-1", "person@example.com")
        .unwrap();
    assert_eq!(offered(&desk), None);

    // The same bucket and prefix, through another profile and another identity.
    desk.sync_connect_s3(
        &s3("one", "ticketd/", "personal"),
        "arn:aws:iam::123456789012:user/mina",
    )
    .unwrap();
    assert_eq!(offered(&desk).unwrap().id, folder);
    let status = desk.sync_reconnect(&desks.remote).unwrap();
    assert_eq!(status.connection, SyncConnection::Connected);
    assert_eq!(status.folder.unwrap().id, folder);
    assert_eq!(status.provider, SyncProvider::S3);
    let status = desk.sync_now(&desks.remote).unwrap();
    assert_eq!(status.recovery, None);

    // The folder is gone from the bucket.
    desk.sync_disconnect().unwrap();
    desk.sync_connect_s3(&s3("one", "ticketd/", "work"), IDENTITY)
        .unwrap();
    desks.remote.remove_folder(&folder);
    assert_eq!(offered(&desk), None);
}

#[test]
fn downloading_a_workspace_keeps_this_desktops_s3_binding() {
    let desks = desks();
    let (uploaded, _, _) = desks.uploaded("a");
    drop(uploaded);
    let mut desk = Workspace::open(desks.directory.path().join("b")).unwrap();
    let bucket = s3("one", "ticketd/", "work");
    desk.sync_connect_s3(&bucket, IDENTITY).unwrap();
    let (mut desk, _) = desk
        .sync_download_workspace(&desks.remote, &desks.folder())
        .unwrap();
    let binding = desk.sync_binding().unwrap().unwrap();
    assert_eq!(
        (binding.provider, binding.s3),
        (SyncProvider::S3, Some(bucket))
    );
    assert_eq!(
        desk.sync_status().unwrap().account.as_deref(),
        Some(IDENTITY)
    );
    assert_eq!(desk.sync_now(&desks.remote).unwrap().recovery, None);
}

fn synced_workspace_at_format(desks: &Desks, format: i64) -> PathBuf {
    let current = "current";
    let (desk, _, _) = desks.uploaded(current);
    drop(desk);
    let path = desks.directory.path().join("historical.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, format).unwrap();
    let fixture = rusqlite::Connection::open(&path).unwrap();
    fixture
        .execute(
            "ATTACH DATABASE ?1 AS synced",
            [desks.directory.path().join(current).to_string_lossy()],
        )
        .unwrap();
    fixture
        .execute_batch(
            "UPDATE sync_state SET (connection, account, folder, folder_name, device_id, device_name,
                                    last_synced_at, run_token, run_previous, run_due) = (
                 SELECT connection, account, folder, folder_name, device_id, device_name,
                        last_synced_at, run_token, run_previous, run_due FROM synced.sync_state
                 WHERE id = 1
             ) WHERE id = 1;",
        )
        .unwrap();
    path
}

/// What a restore leaves to decide after Reconnect: the one record that differs, with the
/// folder's value still held beside this computer's, whatever the restore went back on.
fn restored_title_in_review(
    workspace: &Workspace,
    status: &ticketd_core::sync::SyncStatus,
) -> (String, String) {
    assert_eq!(status.recovery, None);
    assert_eq!(status.needs_review.len(), 1, "{:?}", status.needs_review);
    let conflict = workspace
        .sync_conflict(ticketd_core::SyncKind::Ticket, &status.needs_review[0].id)
        .unwrap();
    let titles: Vec<_> = conflict
        .fields
        .iter()
        .filter(|field| field.field == "title")
        .collect();
    assert_eq!(titles.len(), 1, "the title is in conflict");
    let text = |value: &Option<ticketd_core::SyncValue>| format!("{value:?}");
    (text(&titles[0].local), text(&titles[0].remote))
}

/// C3: a restore drops the last-synced copies, so after Reconnect a record the folder changed
/// since the backup differs from the restored one with nothing to say which side is newer. It
/// goes to review with both values kept, instead of one side silently taking the other.
#[test]
fn reconnecting_after_a_restore_sends_a_record_the_folder_changed_since_to_review() {
    let desks = desks();
    let (mut a, login, _) = desks.uploaded("Desk A");
    a.sync_now(&desks.remote).unwrap();
    let path = desks.directory.path().join("Desk A");
    let backup = desks.directory.path().join("backup.sqlite3");
    a.backup(&backup).unwrap();
    retitle(&mut a, &login, "Log on");
    a.sync_now(&desks.remote).unwrap();
    drop(a);

    Workspace::restore(&path, &backup).unwrap();
    let mut a = Workspace::open(&path).unwrap();
    assert_eq!(a.show_ticket(&login).unwrap().title, "Login");
    a.sync_reconnect(&desks.remote).unwrap();
    let status = a.sync_now(&desks.remote).unwrap();

    let (local, remote) = restored_title_in_review(&a, &status);
    assert!(local.contains("Login"), "{local}");
    assert!(remote.contains("Log on"), "{remote}");
}

/// C3: the same for a restore point saved before the Workspace ever synced and then edited here.
#[test]
fn reconnecting_after_a_restore_from_before_sync_sends_differing_records_to_review() {
    let desks = desks();
    let path = desks.directory.path().join("Desk A");
    let mut a = Workspace::open(&path).unwrap();
    let login = a.create_ticket("Login").unwrap().reference;
    let before = desks.directory.path().join("before-sync.sqlite3");
    a.backup(&before).unwrap();
    a.set_sync_settings("Desk A", 60, AttachmentDownload::Automatic)
        .unwrap();
    a.sync_connect("connection-1", "person@example.com")
        .unwrap();
    a.sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    a.sync_now(&desks.remote).unwrap();
    retitle(&mut a, &login, "Log on");
    a.sync_now(&desks.remote).unwrap();
    drop(a);

    Workspace::restore(&path, &before).unwrap();
    let mut a = Workspace::open(&path).unwrap();
    retitle(&mut a, &login, "Sign in");
    a.sync_reconnect(&desks.remote).unwrap();
    let status = a.sync_now(&desks.remote).unwrap();

    let (local, remote) = restored_title_in_review(&a, &status);
    assert!(local.contains("Sign in"), "{local}");
    assert!(remote.contains("Log on"), "{remote}");
}

struct HistoricalDownloadHook<'a> {
    remote: FakeRemote,
    current_payload_id: String,
    current_downloaded: std::sync::atomic::AtomicBool,
    current_downloaded_before_first_historical: std::sync::atomic::AtomicBool,
    historical_seen: std::sync::atomic::AtomicUsize,
    historical_downloaded: std::sync::Mutex<std::collections::BTreeSet<String>>,
    on_first_historical: Box<dyn Fn() + Send + Sync + 'a>,
    corrupt_historical: bool,
}

impl RemoteStorage for HistoricalDownloadHook<'_> {
    fn capabilities(&self) -> ticketd_core::sync::remote::RemoteCapabilities {
        self.remote.capabilities()
    }

    fn check_usable(&self) -> Result<(), RemoteError> {
        self.remote.check_usable()
    }

    fn folders(&self) -> Result<Vec<RemoteFolder>, RemoteError> {
        self.remote.folders()
    }

    fn ensure_folder(&self, folder: &str, name: &str) -> Result<(), RemoteError> {
        self.remote.ensure_folder(folder, name)
    }

    fn list(
        &self,
        folder: &str,
    ) -> Result<Vec<ticketd_core::sync::remote::RemoteFile>, RemoteError> {
        self.remote.list(folder)
    }

    fn download(
        &self,
        folder: &str,
        key: &RemoteKey,
        version: &str,
        output: &mut dyn std::io::Write,
    ) -> Result<(), RemoteError> {
        if key.kind == RemoteKind::Attachment {
            if key.id == self.current_payload_id {
                self.current_downloaded
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            } else {
                if let Ok(mut seen) = self.historical_downloaded.lock() {
                    seen.insert(key.id.clone());
                }
                if self
                    .historical_seen
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    == 0
                {
                    let saw_current = self
                        .current_downloaded
                        .load(std::sync::atomic::Ordering::SeqCst);
                    self.current_downloaded_before_first_historical
                        .store(saw_current, std::sync::atomic::Ordering::SeqCst);
                    (self.on_first_historical)();
                }
            }
        }
        if self.corrupt_historical
            && key.kind == RemoteKind::Attachment
            && key.id != self.current_payload_id
        {
            let mut bytes = Vec::new();
            self.remote.download(folder, key, version, &mut bytes)?;
            if let Some(first) = bytes.first_mut() {
                *first ^= 0xff;
            }
            return output
                .write_all(&bytes)
                .map_err(|error| RemoteError::Other(error.to_string()));
        }
        self.remote.download(folder, key, version, output)
    }

    fn write(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn ticketd_core::sync::remote::RemoteContent,
    ) -> Result<ticketd_core::sync::remote::RemoteFile, RemoteError> {
        self.remote.write(folder, key, name, expected, content)
    }

    fn revisions(
        &self,
        folder: &str,
        key: &RemoteKey,
    ) -> Result<Vec<ticketd_core::sync::remote::RemoteRevision>, RemoteError> {
        self.remote.revisions(folder, key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConcurrentUploadCase {
    RecoverViaHistory,
    RecoverViaRevisionPath,
    RecoverViaFileList,
    DamagedManifest,
}

fn uuid_directories(root: &std::path::Path) -> std::collections::BTreeSet<String> {
    if !root.exists() {
        return std::collections::BTreeSet::new();
    }
    std::fs::read_dir(root)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            uuid::Uuid::parse_str(&name).ok().map(|_| name)
        })
        .collect()
}

fn publish_concurrent_interrupted_upload(
    workspace_path: &std::path::Path,
    attachments_root: &std::path::Path,
    damage_manifest: bool,
) -> String {
    let mut second = Workspace::open(workspace_path).unwrap();
    let before = uuid_directories(attachments_root);
    let faults = rusqlite::Connection::open(workspace_path).unwrap();
    faults
        .execute_batch(
            "CREATE TRIGGER fail_concurrent_upload BEFORE INSERT ON attachments
             BEGIN SELECT RAISE(ABORT, 'interrupted concurrent upload'); END;",
        )
        .unwrap();
    assert!(
        second
            .import_attachment_bytes(
                "concurrent-retry",
                "concurrent.txt",
                b"concurrent payload",
                |_, _| true,
            )
            .is_err()
    );
    faults
        .execute_batch("DROP TRIGGER fail_concurrent_upload;")
        .unwrap();
    let after = uuid_directories(attachments_root);
    let published = after.difference(&before).next().unwrap().clone();
    if damage_manifest {
        std::fs::write(
            attachments_root
                .join(&published)
                .join(".ticketd-upload.json"),
            b"{damaged",
        )
        .unwrap();
    }
    published
}

#[test]
fn historical_sync_downloads_all_three_versions_alongside_interrupted_concurrent_upload() {
    for case in [
        ConcurrentUploadCase::RecoverViaHistory,
        ConcurrentUploadCase::RecoverViaRevisionPath,
        ConcurrentUploadCase::RecoverViaFileList,
        ConcurrentUploadCase::DamagedManifest,
    ] {
        let desks = desks();
        let (mut a, _, id) = desks.uploaded("Desk A");
        let base_time = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
            .unwrap()
            .to_utc();
        let source = desks.directory.path().join("replacement.txt");
        let history_versions: Vec<(&[u8], i64)> = vec![
            (b"historical version two", 1),
            (b"historical version three", 2),
            (b"current version four", 3),
        ];
        for (bytes, hours) in &history_versions {
            std::fs::write(&source, bytes).unwrap();
            a.update_attachment_content_at(
                &id,
                &source,
                Some("codex"),
                base_time + chrono::Duration::hours(*hours),
            )
            .unwrap();
        }
        a.sync_now(&desks.remote).unwrap();

        let expected = a.attachment_history(&id).unwrap();
        assert_eq!(expected.len(), 4, "{case:?}");
        let current_payload_id = expected
            .iter()
            .find(|revision| revision.current)
            .unwrap()
            .id
            .clone();
        assert_ne!(current_payload_id, id, "{case:?}");
        assert!(
            a.attachment(&id)
                .unwrap()
                .locator
                .starts_with(&format!("revision-{id}-{current_payload_id}/bytes/")),
            "{case:?}"
        );
        let historical_ids: Vec<(&str, &[u8])> = vec![
            (&expected[3].id, BYTES),
            (&expected[2].id, b"historical version two"),
            (&expected[1].id, b"historical version three"),
        ];
        let expected_historical: std::collections::BTreeSet<String> = historical_ids
            .iter()
            .map(|(rev_id, _)| (*rev_id).to_owned())
            .collect();

        let mut b = fresh_automatic_reader(&desks, "Desk B");
        let b_path = desks.directory.path().join("Desk B");
        let b_root = PathBuf::from(format!("{}.attachments", b_path.display()));
        let concurrent_id = std::sync::Mutex::new(None);
        let damage = case == ConcurrentUploadCase::DamagedManifest;
        let remote = HistoricalDownloadHook {
            remote: desks.remote.clone(),
            current_payload_id,
            current_downloaded: std::sync::atomic::AtomicBool::new(false),
            current_downloaded_before_first_historical: std::sync::atomic::AtomicBool::new(false),
            historical_seen: std::sync::atomic::AtomicUsize::new(0),
            historical_downloaded: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            on_first_historical: Box::new(|| {
                let published = publish_concurrent_interrupted_upload(&b_path, &b_root, damage);
                *concurrent_id.lock().unwrap() = Some(published);
            }),
            corrupt_historical: false,
        };

        let status = b.sync_now(&remote).unwrap();
        assert_eq!(
            status.recovery, None,
            "{case:?}: {:?}",
            status.recovery_message
        );
        assert!(
            remote
                .current_downloaded
                .load(std::sync::atomic::Ordering::SeqCst),
            "{case:?}"
        );
        assert!(
            remote
                .current_downloaded_before_first_historical
                .load(std::sync::atomic::Ordering::SeqCst),
            "{case:?}"
        );
        assert_eq!(
            remote
                .historical_seen
                .load(std::sync::atomic::Ordering::SeqCst),
            3,
            "{case:?}"
        );
        assert_eq!(
            *remote.historical_downloaded.lock().unwrap(),
            expected_historical,
            "{case:?}"
        );
        for (rev_id, expected_bytes) in historical_ids {
            let path = b.attachment_revision_path(&id, rev_id).unwrap();
            assert_eq!(std::fs::read(path).unwrap(), expected_bytes, "{case:?}");
        }

        let uploaded_id = concurrent_id.lock().unwrap().clone().unwrap();
        let db = rusqlite::Connection::open_with_flags(
            &b_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let recorded_before_read: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1)",
                [&uploaded_id],
                |row| row.get(0),
            )
            .unwrap();
        drop(db);
        assert!(!recorded_before_read, "{case:?}");

        match case {
            ConcurrentUploadCase::DamagedManifest => {
                assert!(b.attachment_history(&uploaded_id).is_err(), "{case:?}");
                assert!(b.attachments(50, 0).is_err(), "{case:?}");
                assert_eq!(
                    std::fs::read(b_root.join(&uploaded_id).join("bytes/concurrent.txt")).unwrap(),
                    b"concurrent payload",
                    "{case:?}"
                );
            }
            ConcurrentUploadCase::RecoverViaHistory => {
                let history = b.attachment_history(&uploaded_id).unwrap();
                assert_eq!(history.len(), 1, "{case:?}");
                assert_eq!(history[0].id, uploaded_id, "{case:?}");
            }
            ConcurrentUploadCase::RecoverViaRevisionPath => {
                let path = b
                    .attachment_revision_path(&uploaded_id, &uploaded_id)
                    .unwrap();
                assert_eq!(
                    std::fs::read(path).unwrap(),
                    b"concurrent payload",
                    "{case:?}"
                );
            }
            ConcurrentUploadCase::RecoverViaFileList => {
                let files = b.attachments(50, 0).unwrap();
                assert!(files.iter().any(|file| file.id == uploaded_id), "{case:?}");
            }
        }
        if case != ConcurrentUploadCase::DamagedManifest {
            let retried = b
                .import_attachment_bytes(
                    "concurrent-retry",
                    "concurrent.txt",
                    b"concurrent payload",
                    |_, _| true,
                )
                .unwrap();
            assert_eq!(retried.id, uploaded_id, "{case:?}");
        }
    }
}

const HISTORY_VERSIONS: [&[u8]; 3] = [
    b"historical version two",
    b"historical version three",
    b"current version four",
];

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A File on Desk A with three replacements, synced, and a fresh reader B ready to download.
struct HistoryFixture {
    desks: Desks,
    id: String,
    current_payload_id: String,
    /// Original revision first, then the two replaced ones, with their bytes.
    historical: Vec<(String, Vec<u8>)>,
    a_root: PathBuf,
    b: Workspace,
    b_path: PathBuf,
    b_root: PathBuf,
}

fn history_fixture() -> HistoryFixture {
    let desks = desks();
    let (mut a, _, id) = desks.uploaded("Desk A");
    let base_time = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    let source = desks.directory.path().join("replacement.txt");
    for (hours, bytes) in (1..).zip(HISTORY_VERSIONS) {
        std::fs::write(&source, bytes).unwrap();
        a.update_attachment_content_at(
            &id,
            &source,
            Some("codex"),
            base_time + chrono::Duration::hours(hours),
        )
        .unwrap();
    }
    a.sync_now(&desks.remote).unwrap();
    let expected = a.attachment_history(&id).unwrap();
    assert_eq!(expected.len(), 4);
    let current_payload_id = expected
        .iter()
        .find(|revision| revision.current)
        .unwrap()
        .id
        .clone();
    let historical = vec![
        (expected[3].id.clone(), BYTES.to_vec()),
        (expected[2].id.clone(), HISTORY_VERSIONS[0].to_vec()),
        (expected[1].id.clone(), HISTORY_VERSIONS[1].to_vec()),
    ];
    let a_path = desks.directory.path().join("Desk A");
    let b = fresh_automatic_reader(&desks, "Desk B");
    let b_path = desks.directory.path().join("Desk B");
    HistoryFixture {
        a_root: PathBuf::from(format!("{}.attachments", a_path.display())),
        b_root: PathBuf::from(format!("{}.attachments", b_path.display())),
        desks,
        id,
        current_payload_id,
        historical,
        b,
        b_path,
    }
}

impl HistoryFixture {
    fn hook<'a>(
        &self,
        corrupt_historical: bool,
        on_first_historical: impl Fn() + Send + Sync + 'a,
    ) -> HistoricalDownloadHook<'a> {
        HistoricalDownloadHook {
            remote: self.desks.remote.clone(),
            current_payload_id: self.current_payload_id.clone(),
            current_downloaded: std::sync::atomic::AtomicBool::new(false),
            current_downloaded_before_first_historical: std::sync::atomic::AtomicBool::new(false),
            historical_seen: std::sync::atomic::AtomicUsize::new(0),
            historical_downloaded: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            on_first_historical: Box::new(on_first_historical),
            corrupt_historical,
        }
    }

    fn payload_directory(&self, revision_id: &str) -> PathBuf {
        if revision_id == self.id {
            self.b_root.join(&self.id)
        } else {
            self.b_root
                .join(format!("revision-{}-{revision_id}", self.id))
        }
    }

    /// Reopens B and checks IDs, sizes and digests of the current and historical payloads.
    fn assert_all_payloads_intact(&mut self, case: &str) {
        let reopened = Workspace::open(&self.b_path).unwrap();
        let ids: Vec<String> = reopened
            .attachment_history(&self.id)
            .unwrap()
            .into_iter()
            .map(|revision| revision.id)
            .collect();
        assert_eq!(ids.len(), 4, "{case}");
        let current = reopened
            .attachment_revision_path(&self.id, &self.current_payload_id)
            .unwrap();
        let current_bytes = std::fs::read(current).unwrap();
        assert_eq!(
            (current_bytes.len(), sha256_hex(&current_bytes)),
            (HISTORY_VERSIONS[2].len(), sha256_hex(HISTORY_VERSIONS[2])),
            "{case}"
        );
        for (revision_id, expected) in &self.historical {
            assert!(ids.contains(revision_id), "{case}");
            let bytes = std::fs::read(
                reopened
                    .attachment_revision_path(&self.id, revision_id)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                (bytes.len(), sha256_hex(&bytes)),
                (expected.len(), sha256_hex(expected)),
                "{case}"
            );
        }
        self.b = reopened;
    }
}

fn staged_uploads(root: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".upload-"))
        .collect()
}

#[test]
fn a_paused_historical_download_does_not_hold_the_upload_lock_or_register_uploads() {
    use fs2::FileExt;
    for damage in [false, true] {
        let case = format!("damaged={damage}");
        let mut fixture = history_fixture();
        let lock_path = fixture.b_root.join(".uploads.lock");
        let lock_was_free = std::sync::atomic::AtomicBool::new(false);
        let published = std::sync::Mutex::new(None);
        let remote = fixture.hook(false, || {
            // The transfer is paused here: another handle must be able to take the lock.
            let other = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)
                .unwrap();
            other.try_lock_exclusive().unwrap();
            other.unlock().unwrap();
            lock_was_free.store(true, std::sync::atomic::Ordering::SeqCst);
            *published.lock().unwrap() = Some(publish_concurrent_interrupted_upload(
                &fixture.b_path,
                &fixture.b_root,
                damage,
            ));
        });
        let status = fixture.b.sync_now(&remote).unwrap();
        assert_eq!(status.recovery, None, "{case}");
        assert!(
            lock_was_free.load(std::sync::atomic::Ordering::SeqCst),
            "{case}"
        );
        drop(remote);
        let uploaded_id = published.lock().unwrap().clone().unwrap();
        // Observe registration independently, before any Workspace read can recover.
        let db = rusqlite::Connection::open_with_flags(
            &fixture.b_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let registered: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1)",
                [&uploaded_id],
                |row| row.get(0),
            )
            .unwrap();
        drop(db);
        assert!(!registered, "{case}");
        assert!(staged_uploads(&fixture.b_root).is_empty(), "{case}");

        fixture.assert_all_payloads_intact(&case);
        if damage {
            assert!(fixture.b.attachment_history(&uploaded_id).is_err());
            assert_eq!(
                std::fs::read(
                    fixture
                        .b_root
                        .join(&uploaded_id)
                        .join("bytes/concurrent.txt")
                )
                .unwrap(),
                b"concurrent payload"
            );
        } else {
            // The later read recovers it once, under its original request identity.
            let history = fixture.b.attachment_history(&uploaded_id).unwrap();
            assert_eq!(history.len(), 1);
            let retried = fixture
                .b
                .import_attachment_bytes(
                    "concurrent-retry",
                    "concurrent.txt",
                    b"concurrent payload",
                    |_, _| true,
                )
                .unwrap();
            assert_eq!(retried.id, uploaded_id);
            let count: i64 = rusqlite::Connection::open(&fixture.b_path)
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM attachments WHERE id = ?1",
                    [&uploaded_id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1);
        }
    }
}

/// The File is referenced, so the public quarantine and purge commands refuse it.
fn set_attachment_state(workspace: &std::path::Path, id: &str, statement: &str) {
    rusqlite::Connection::open(workspace)
        .unwrap()
        .execute(statement, [id])
        .unwrap();
}

#[derive(Debug, Clone, Copy)]
enum LocalChange {
    Obsolete,
    Expired,
    Quarantined,
    Purged,
}

#[test]
fn a_paused_historical_download_skips_a_target_that_became_invalid() {
    for change in [
        LocalChange::Obsolete,
        LocalChange::Expired,
        LocalChange::Quarantined,
        LocalChange::Purged,
    ] {
        let case = format!("{change:?}");
        let mut fixture = history_fixture();
        let revision_ids: Vec<String> = fixture
            .historical
            .iter()
            .map(|(revision_id, _)| revision_id.clone())
            .collect();
        let id = fixture.id.clone();
        let b_path = fixture.b_path.clone();
        let new_payload = uuid::Uuid::new_v4().to_string();
        let remote = fixture.hook(false, || {
            match change {
                LocalChange::Obsolete | LocalChange::Expired => {
                    let sql = rusqlite::Connection::open(&b_path).unwrap();
                    for revision_id in &revision_ids {
                        if matches!(change, LocalChange::Obsolete) {
                            sql.execute(
                                "UPDATE attachment_revisions SET payload_id = ?3 WHERE attachment_id = ?1 AND id = ?2",
                                rusqlite::params![id, revision_id, new_payload],
                            )
                            .unwrap();
                        } else {
                            sql.execute(
                                "UPDATE attachment_revisions SET expired_at = '2000-01-01T00:00:00Z' WHERE attachment_id = ?1 AND id = ?2",
                                [&id, revision_id],
                            )
                            .unwrap();
                        }
                    }
                }
                LocalChange::Quarantined => {
                    set_attachment_state(&b_path, &id, "UPDATE attachments SET quarantined = 1 WHERE id = ?1");
                }
                LocalChange::Purged => {
                    // A purge that has started but not finished.
                    set_attachment_state(
                        &b_path,
                        &id,
                        "UPDATE attachments SET quarantined = 1, purge_state = 'pending' WHERE id = ?1",
                    );
                }
            }
        });
        fixture.b.sync_now(&remote).unwrap();
        drop(remote);

        for (revision_id, _) in &fixture.historical {
            assert!(
                !fixture.payload_directory(revision_id).exists(),
                "{case}: {revision_id}"
            );
        }
        assert!(
            !fixture
                .b_root
                .join(format!("revision-{id}-{new_payload}"))
                .exists(),
            "{case}"
        );
        assert!(staged_uploads(&fixture.b_root).is_empty(), "{case}");
        let local = Workspace::open(&fixture.b_path).unwrap();
        let file = local.attachment(&id).unwrap();
        match change {
            LocalChange::Quarantined => assert!(file.quarantined, "{case}"),
            LocalChange::Purged => assert_eq!(
                file.purge_state,
                ticketd_core::AttachmentPurgeState::Pending,
                "{case}"
            ),
            LocalChange::Obsolete | LocalChange::Expired => {
                assert!(!file.quarantined, "{case}");
                let revisions = local.attachment_history(&id).unwrap();
                assert_eq!(revisions.len(), 4, "{case}");
                if matches!(change, LocalChange::Expired) {
                    assert_eq!(
                        revisions.iter().filter(|r| r.expired_at.is_some()).count(),
                        3,
                        "{case}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_paused_historical_download_never_overwrites_a_valid_local_payload() {
    let mut fixture = history_fixture();
    let ids: Vec<String> = fixture.historical.iter().map(|(r, _)| r.clone()).collect();
    let a_root = fixture.a_root.clone();
    let b_root = fixture.b_root.clone();
    let id = fixture.id.clone();
    let installed = std::sync::Mutex::new(Vec::new());
    let remote = fixture.hook(false, || {
        // A valid copy of every historical payload appears while the transfer is paused.
        for revision_id in &ids {
            let name = if revision_id == &id {
                id.clone()
            } else {
                format!("revision-{id}-{revision_id}")
            };
            let target = b_root.join(&name);
            std::fs::create_dir_all(target.join("bytes")).unwrap();
            for entry in std::fs::read_dir(a_root.join(&name).join("bytes")).unwrap() {
                let entry = entry.unwrap();
                let copy = target.join("bytes").join(entry.file_name());
                std::fs::copy(entry.path(), &copy).unwrap();
                let modified = std::fs::metadata(&copy).unwrap().modified().unwrap();
                installed.lock().unwrap().push((copy, modified));
            }
        }
    });
    let status = fixture.b.sync_now(&remote).unwrap();
    assert_eq!(status.recovery, None);
    drop(remote);
    // A clean skip leaves no notice; a failed install attempt would.
    assert_eq!(unreadable(&fixture.b), [] as [&str; 0]);
    assert!(staged_uploads(&fixture.b_root).is_empty());
    let installed = installed.into_inner().unwrap();
    assert_eq!(installed.len(), 3);
    for (copy, modified) in installed {
        assert_eq!(
            std::fs::metadata(copy).unwrap().modified().unwrap(),
            modified
        );
    }
    fixture.assert_all_payloads_intact("valid local copy");
}

#[test]
fn corrupt_remote_bytes_fail_the_integrity_check_without_installing_a_payload() {
    let mut fixture = history_fixture();
    let remote = fixture.hook(true, || {});
    fixture.b.sync_now(&remote).unwrap();
    drop(remote);
    for (revision_id, _) in &fixture.historical {
        assert!(
            !fixture.payload_directory(revision_id).exists(),
            "{revision_id}"
        );
    }
    assert!(staged_uploads(&fixture.b_root).is_empty());
    let reasons = unreadable_reasons(&fixture.b);
    assert_eq!(reasons.len(), 3);
    for reason in &reasons {
        assert!(
            reason.contains("The retrieved file revision failed its integrity check."),
            "{reason}"
        );
    }
    let reopened = Workspace::open(&fixture.b_path).unwrap();
    let current = reopened
        .attachment_revision_path(&fixture.id, &fixture.current_payload_id)
        .unwrap();
    assert_eq!(std::fs::read(current).unwrap(), HISTORY_VERSIONS[2]);
}

/// Copies every historical payload of A to B as valid local bytes, returning each copy with its
/// modified time and digest.
fn install_valid_local_payloads(
    a_root: &std::path::Path,
    b_root: &std::path::Path,
    id: &str,
    revision_ids: &[String],
) -> Vec<(PathBuf, std::time::SystemTime, String)> {
    {
        let mut installed = Vec::new();
        for revision_id in revision_ids {
            let name = if revision_id == id {
                id.to_owned()
            } else {
                format!("revision-{id}-{revision_id}")
            };
            let target = b_root.join(&name);
            std::fs::create_dir_all(target.join("bytes")).unwrap();
            for entry in std::fs::read_dir(a_root.join(&name).join("bytes")).unwrap() {
                let entry = entry.unwrap();
                let copy = target.join("bytes").join(entry.file_name());
                std::fs::copy(entry.path(), &copy).unwrap();
                let modified = std::fs::metadata(&copy).unwrap().modified().unwrap();
                installed.push((
                    copy.clone(),
                    modified,
                    sha256_hex(&std::fs::read(&copy).unwrap()),
                ));
            }
        }
        assert_eq!(installed.len(), 3);
        installed
    }
}

fn assert_installed_untouched(
    installed: Vec<(PathBuf, std::time::SystemTime, String)>,
    case: &str,
) {
    for (copy, modified, digest) in installed {
        assert_eq!(
            std::fs::metadata(&copy).unwrap().modified().unwrap(),
            modified,
            "{case}"
        );
        assert_eq!(sha256_hex(&std::fs::read(&copy).unwrap()), digest, "{case}");
    }
}

#[test]
fn corrupt_remote_bytes_never_replace_a_valid_local_payload() {
    // Present before the sync: the install path may skip the download entirely.
    // Appearing while the download is paused: the integrity check must still not replace it.
    for during_pause in [false, true] {
        let case = format!("during_pause={during_pause}");
        let mut fixture = history_fixture();
        let installed = std::sync::Mutex::new(Vec::new());
        let ids: Vec<String> = fixture.historical.iter().map(|(r, _)| r.clone()).collect();
        let (a_root, b_root, id) = (
            fixture.a_root.clone(),
            fixture.b_root.clone(),
            fixture.id.clone(),
        );
        let early =
            (!during_pause).then(|| install_valid_local_payloads(&a_root, &b_root, &id, &ids));
        let remote = fixture.hook(true, || {
            if during_pause {
                *installed.lock().unwrap() =
                    install_valid_local_payloads(&a_root, &b_root, &id, &ids);
            }
        });
        let status = fixture.b.sync_now(&remote).unwrap();
        assert_eq!(status.recovery, None, "{case}");
        let downloads = remote
            .historical_seen
            .load(std::sync::atomic::Ordering::SeqCst);
        drop(remote);
        let installed = early.unwrap_or_else(|| installed.into_inner().unwrap());
        assert!(staged_uploads(&fixture.b_root).is_empty(), "{case}");
        assert_installed_untouched(installed, &case);
        if during_pause {
            // The first fetch is corrupt. The valid copies it appeared beside make later fetches skip.
            assert_eq!(downloads, 1, "{case}");
            let reasons = unreadable_reasons(&fixture.b);
            assert_eq!(reasons.len(), 1, "{case}: {reasons:?}");
            for reason in &reasons {
                assert!(
                    reason.contains("The retrieved file revision failed its integrity check."),
                    "{case}: {reason}"
                );
            }
        } else {
            // The retained bytes are already valid, so nothing is fetched and nothing is reported.
            assert_eq!(downloads, 0, "{case}");
            assert_eq!(unreadable(&fixture.b), [] as [&str; 0], "{case}");
        }
        fixture.assert_all_payloads_intact(&case);
    }
}

fn revision_digests(workspace: &Workspace, id: &str) -> Vec<(String, u64, String)> {
    workspace
        .attachment_history(id)
        .unwrap()
        .into_iter()
        .map(|revision| {
            let bytes = std::fs::read(
                workspace
                    .attachment_revision_path(id, &revision.id)
                    .unwrap(),
            )
            .unwrap();
            (revision.id, bytes.len() as u64, sha256_hex(&bytes))
        })
        .collect()
}

#[test]
fn backup_and_restore_keep_a_file_with_history_that_arrived_through_sync() {
    let mut fixture = history_fixture();
    // Desk A links the File to a Plan too; the Ticket link comes from the fixture.
    let mut a = Workspace::open(fixture.desks.directory.path().join("Desk A")).unwrap();
    let reference = a.list_tickets().unwrap()[0].reference.clone();
    let plan = a.create_plan("Launch").unwrap();
    a.set_plan_attachment(&plan.id, &fixture.id, true).unwrap();
    a.sync_now(&fixture.desks.remote).unwrap();
    drop(a);

    let remote = fixture.hook(false, || {});
    fixture.b.sync_now(&remote).unwrap();
    drop(remote);
    fixture.assert_all_payloads_intact("after sync");
    let history_before = revision_digests(&fixture.b, &fixture.id);
    assert_eq!(history_before.len(), 4);
    assert_eq!(history_before[0].0, fixture.current_payload_id);
    let ticket_files = |w: &Workspace| -> Vec<String> {
        w.ticket_attachments(&reference)
            .unwrap()
            .into_iter()
            .map(|f| f.id)
            .collect()
    };
    let plan_files = |w: &Workspace| -> Vec<String> {
        w.plan_attachments(&plan.id)
            .unwrap()
            .into_iter()
            .map(|f| f.id)
            .collect()
    };
    assert_eq!(ticket_files(&fixture.b), [fixture.id.clone()]);
    assert_eq!(plan_files(&fixture.b), [fixture.id.clone()]);

    let backup = fixture.desks.directory.path().join("desk-b.backup");
    fixture.b.backup(&backup).unwrap();
    let fresh = tempfile::tempdir().unwrap();
    let target = fresh.path().join("restored");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();

    assert_eq!(revision_digests(&restored, &fixture.id), history_before);
    assert_eq!(ticket_files(&restored), [fixture.id.clone()]);
    assert_eq!(plan_files(&restored), [fixture.id.clone()]);
    assert_eq!(
        restored.attachment(&fixture.id).unwrap().locator,
        fixture.b.attachment(&fixture.id).unwrap().locator
    );
    let current = std::fs::read(restored.attachment_open_path(&fixture.id).unwrap()).unwrap();
    assert_eq!(current, HISTORY_VERSIONS[2]);
}

#[test]
fn a_recovered_file_linked_to_a_plan_and_ticket_syncs_to_another_desktop() {
    let desks = desks();
    let (mut a, reference, _) = desks.uploaded("Desk A");
    let plan = a.create_plan("Launch").unwrap();
    a.sync_now(&desks.remote).unwrap();
    let a_path = desks.directory.path().join("Desk A");
    let a_root = PathBuf::from(format!("{}.attachments", a_path.display()));

    // The upload is interrupted after publication and before registration.
    let id = publish_concurrent_interrupted_upload(&a_path, &a_root, false);
    let observer = |path: &std::path::Path, sql: &str, id: &str| -> i64 {
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap()
            .query_row(sql, [id], |row| row.get(0))
            .unwrap()
    };
    let registered = |path: &std::path::Path, id: &str| {
        (
            observer(path, "SELECT COUNT(*) FROM attachments WHERE id = ?1", id),
            observer(
                path,
                "SELECT COUNT(*) FROM record_origins WHERE kind = 'attachment' AND record_id = ?1",
                id,
            ),
        )
    };
    assert_eq!(registered(&a_path, &id), (0, 0));

    // An eligible outer read recovers it, and registration alone links nothing.
    assert_eq!(a.attachment_history(&id).unwrap().len(), 1);
    assert_eq!(registered(&a_path, &id), (1, 1));
    assert!(a.plan_attachments(&plan.id).unwrap().is_empty());
    assert!(
        a.ticket_attachments(&reference)
            .unwrap()
            .iter()
            .all(|file| file.id != id)
    );
    a.set_plan_attachment(&plan.id, &id, true).unwrap();
    a.set_ticket_attachment(&reference, &id, true).unwrap();
    a.sync_now(&desks.remote).unwrap();
    assert_eq!(registered(&a_path, &id), (1, 1));

    let mut b = fresh_automatic_reader(&desks, "Desk B");
    b.sync_now(&desks.remote).unwrap();
    let b_path = desks.directory.path().join("Desk B");
    assert_eq!(registered(&b_path, &id).0, 1);

    let b_files = b.attachments(50, 0).unwrap();
    assert_eq!(b_files.iter().filter(|file| file.id == id).count(), 1);
    let on_a = a.attachment(&id).unwrap();
    let on_b = b.attachment(&id).unwrap();
    assert_eq!(on_b.original_filename, on_a.original_filename);
    assert_eq!(on_b.size_bytes, on_a.size_bytes);
    assert_eq!(on_b.added_at, on_a.added_at);
    assert_eq!(on_b.uploaded_copy, on_a.uploaded_copy);
    let bytes = |w: &Workspace| std::fs::read(w.attachment_open_path(&id).unwrap()).unwrap();
    assert_eq!(bytes(&b), b"concurrent payload");
    assert_eq!(sha256_hex(&bytes(&b)), sha256_hex(&bytes(&a)));
    assert_eq!(revision_digests(&b, &id), revision_digests(&a, &id));

    let plan_ids: Vec<String> = b
        .plan_attachments(&plan.id)
        .unwrap()
        .into_iter()
        .map(|file| file.id)
        .collect();
    assert_eq!(plan_ids, std::slice::from_ref(&id));
    let ticket_file = b
        .ticket_files(&reference)
        .unwrap()
        .into_iter()
        .find(|file| file.attachment.id == id)
        .unwrap();
    let a_ticket_file = a
        .ticket_files(&reference)
        .unwrap()
        .into_iter()
        .find(|file| file.attachment.id == id)
        .unwrap();
    assert_eq!(ticket_file.origin, a_ticket_file.origin);
}

/// What an idle run must leave alone: the version rows, the download bookkeeping and
/// the change token that every open screen reloads on.
fn version_state(path: &std::path::Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(path).unwrap();
    let mut rows = Vec::new();
    for query in [
        "SELECT json_array(attachment_id, id, payload_id, saved_at, label, replaced_at, expired_at) FROM attachment_revisions ORDER BY 1",
        "SELECT json_array(id, sha256, version, state, progress, attempts, failed) FROM sync_attachments ORDER BY 1",
        "SELECT json_array(id, locator) FROM attachments ORDER BY 1",
    ] {
        let mut statement = connection.prepare(query).unwrap();
        rows.extend(
            statement
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .map(Result::unwrap),
        );
    }
    rows
}

#[test]
fn an_idle_run_rewrites_no_version_and_leaves_the_change_token_alone() {
    let desks = desks();
    let (mut a, _, old) = desks.uploaded("Desk A");
    let path = desks.directory.path().join("Desk A");
    let import = |a: &mut Workspace, name: &str| {
        a.import_attachment_bytes(name, name, name.as_bytes(), |_, _| true)
            .unwrap()
            .id
    };
    let replace = |a: &mut Workspace, id: &str, bytes: &[u8], at: &str| {
        let source = desks.directory.path().join("replacement.txt");
        std::fs::write(&source, bytes).unwrap();
        let at = chrono::DateTime::parse_from_rfc3339(at).unwrap().to_utc();
        a.update_attachment_content_at(id, &source, None, at)
            .unwrap();
    };
    // Every file that existed before versions has this one `v1` row.
    let plain = import(&mut a, "plain.txt");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO attachment_revisions (attachment_id, id, payload_id, filename, size_bytes, first_saved_at, saved_at, author, label)
             SELECT id, id, id, original_filename, size_bytes, added_at, added_at, NULL, 'v1' FROM attachments WHERE id = ?1",
            [&plain],
        )
        .unwrap();
    let kept = import(&mut a, "kept.txt");
    a.keep_attachment_version(&kept, None, "Reviewed", None, None)
        .unwrap();
    replace(
        &mut a,
        &kept,
        b"kept, then replaced",
        "2099-01-01T00:00:00Z",
    );
    let aged = import(&mut a, "aged.txt");
    replace(&mut a, &aged, b"aged first", "2099-01-01T00:00:00Z");
    replace(&mut a, &aged, b"aged current", "2099-01-11T00:00:00Z");
    a.upkeep(Some("2099-02-20T00:00:00Z")).unwrap();
    let target = import(&mut a, "target.txt");
    a.merge_attachment(&old, &target, None).unwrap();
    assert!(
        a.attachment_history(&aged)
            .unwrap()
            .iter()
            .any(|version| version.expired_at.is_some())
    );

    a.sync_now(&desks.remote).unwrap();
    a.sync_now(&desks.remote).unwrap();
    let (token, versions) = (a.change_token().unwrap(), version_state(&path));
    a.sync_now(&desks.remote).unwrap();

    assert_eq!(a.change_token().unwrap(), token);
    assert_eq!(version_state(&path), versions);
}

#[test]
fn an_idle_run_keeps_a_downloaded_file_downloaded_when_its_bytes_go_missing() {
    let desks = desks();
    let (mut a, _, id) = desks.uploaded("Desk A");
    let source = desks.directory.path().join("replacement.txt");
    std::fs::write(&source, b"new bytes").unwrap();
    a.update_attachment_content(&id, &source, None).unwrap();
    a.sync_now(&desks.remote).unwrap();
    a.sync_now(&desks.remote).unwrap();
    let path = desks.directory.path().join("Desk A");
    let before = version_state(&path);
    assert!(before.iter().any(|row| row.contains("\"downloaded\"")));

    // The check that would call this file not downloaded must not run, or change the row.
    std::fs::remove_file(a.attachment_open_path(&id).unwrap()).unwrap();
    a.sync_now(&desks.remote).unwrap();

    assert_eq!(version_state(&path), before);
}

#[test]
fn advertising_the_reader_on_an_existing_sync_rewrites_only_the_device_list() {
    let desks = desks();
    let (mut workspace, reference, _) = desks.uploaded("Desk A");
    let ticket = workspace.show_ticket(&reference).unwrap();
    let key = RemoteKey::new(RemoteKind::Ticket, ticket.id);
    let before = desks.file(&key);
    let registry_key = RemoteKey::new(RemoteKind::Devices, "devices");
    let (old_version, _) = desks.file(&registry_key);
    let mut registry = registered(&desks);
    for device in registry["devices"].as_object_mut().unwrap().values_mut() {
        let device = device.as_object_mut().unwrap();
        device.remove("reads");
        device.insert(
            "future_metadata".into(),
            serde_json::json!({"preserve": true}),
        );
    }
    desks
        .remote
        .write(
            &desks.folder(),
            &registry_key,
            "devices.json",
            Some(&old_version),
            &mut Cursor::new(serde_json::to_vec(&registry).unwrap()),
        )
        .unwrap();

    workspace.sync_now(&desks.remote).unwrap();
    assert_eq!(desks.file(&key), before);
    let updated = registered(&desks);
    let device = updated["devices"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(device["reads"], 25);
    assert_eq!(
        device["future_metadata"],
        serde_json::json!({"preserve": true})
    );
    let advertised_version = desks.file(&registry_key).0;
    workspace.sync_now(&desks.remote).unwrap();
    assert_eq!(desks.file(&registry_key).0, advertised_version);
}
