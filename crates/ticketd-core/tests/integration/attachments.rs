use crate::support::old_workspace;

use ticketd_core::Workspace;

#[test]
fn merging_keeps_old_links_and_undo_allows_a_new_merge_without_retargeting_pins() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let old = workspace
        .import_attachment_bytes("old", "banner (v2).txt", b"old pinned", |_, _| true)
        .unwrap();
    let new = workspace
        .import_attachment_bytes("new", "banner.txt", b"target current", |_, _| true)
        .unwrap();
    workspace
        .set_attachment_tag(&old.id, "source", true)
        .unwrap();
    workspace
        .set_attachment_tag(&new.id, "target", true)
        .unwrap();
    let old_pin = workspace
        .keep_attachment_version(&old.id, None, "Review round 1", None, None)
        .unwrap();
    let old_pin = workspace
        .attachment_version_uri(&old.id, &old_pin.id)
        .unwrap();
    let old_uri = workspace.attachment_uri(&old.id).unwrap();
    let new_uri = workspace.attachment_uri(&new.id).unwrap();
    let replacement = dir.path().join("changed.txt");
    std::fs::write(&replacement, b"old current at merge").unwrap();
    workspace
        .update_attachment_content(&old.id, &replacement, Some("codex"))
        .unwrap();
    let old_only = workspace.create_ticket("Only earlier file").unwrap();
    let both = workspace.create_ticket("Both files").unwrap();
    let plan = workspace.create_plan("Review").unwrap();
    workspace
        .set_ticket_attachment(&old_only.reference, &old.id, true)
        .unwrap();
    workspace
        .set_ticket_attachment(&both.reference, &old.id, true)
        .unwrap();
    workspace
        .set_ticket_attachment(&both.reference, &new.id, true)
        .unwrap();
    workspace
        .set_plan_attachment(&plan.id, &old.id, true)
        .unwrap();

    let activity = workspace
        .add_activity(
            &old_only.reference,
            &format!("[Earlier file]({old_uri}) · [Review]({old_pin})"),
            None,
        )
        .unwrap();
    let request = uuid::Uuid::new_v4().to_string();
    let merged = workspace
        .merge_attachment_with_request(&old.id, &new.id, &request, Some("codex"))
        .unwrap();
    assert_eq!(
        workspace
            .merge_attachment_with_request(&old.id, &new.id, &request, None)
            .unwrap(),
        merged
    );
    let another_request = uuid::Uuid::new_v4().to_string();
    assert!(
        workspace
            .merge_attachment_with_request(&old.id, &new.id, &another_request, None)
            .is_err()
    );
    let version = workspace
        .attachment_history(&new.id)
        .unwrap()
        .into_iter()
        .find(|version| version.id == merged.revision_id)
        .unwrap();
    assert_eq!(version.merged_source.as_ref().unwrap().id, old.id);
    assert_eq!(version.saved_at, old.added_at);
    assert_eq!(version.merged_source.as_ref().unwrap().tags, ["source"]);
    assert!(workspace.attachment_tags(&old.id).unwrap().is_empty());
    assert_eq!(workspace.attachment_tags(&new.id).unwrap(), ["target"]);
    assert_eq!(
        workspace.ticket_attachments(&old_only.reference).unwrap()[0].id,
        old.id
    );
    let both = workspace.ticket_attachments(&both.reference).unwrap();
    assert_eq!(both.len(), 1);
    assert_eq!(both[0].id, new.id);
    assert_eq!(workspace.plan_attachments(&plan.id).unwrap()[0].id, old.id);
    let merged_pin = workspace
        .attachment_version_uri(&new.id, &merged.revision_id)
        .unwrap();
    let bytes = |workspace: &Workspace, reference: &str| {
        std::fs::read(workspace.attachment_open_path(reference).unwrap()).unwrap()
    };
    assert_eq!(bytes(&workspace, &old_uri), b"old current at merge");
    assert_eq!(bytes(&workspace, &old_pin), b"old pinned");
    assert_eq!(bytes(&workspace, &new_uri), b"target current");
    assert_eq!(bytes(&workspace, &merged_pin), b"old current at merge");
    assert!(
        workspace
            .update_attachment_content(&old.id, &replacement, None)
            .is_err()
    );

    workspace.undo_attachment_merge(&merged).unwrap();
    assert_eq!(
        workspace
            .merge_attachment_with_request(&old.id, &new.id, &request, None)
            .unwrap(),
        merged
    );
    assert!(
        workspace
            .attachment_history(&new.id)
            .unwrap()
            .iter()
            .all(|entry| entry.id != merged.revision_id)
    );
    assert_eq!(workspace.attachment_tags(&old.id).unwrap(), ["source"]);
    assert_eq!(bytes(&workspace, &merged_pin), b"old current at merge");
    std::fs::write(&replacement, b"next merge").unwrap();
    workspace
        .update_attachment_content(&old.id, &replacement, None)
        .unwrap();
    let next = workspace
        .merge_attachment(&old.id, &new.id, Some("codex"))
        .unwrap();
    assert_ne!(next.revision_id, merged.revision_id);
    assert_eq!(bytes(&workspace, &merged_pin), b"old current at merge");

    let archive = dir.path().join("portable.sqlite3");
    workspace.backup(&archive).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &archive).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(bytes(&restored, &old_uri), b"next merge");
    assert_eq!(bytes(&restored, &old_pin), b"old pinned");
    assert_eq!(bytes(&restored, &merged_pin), b"old current at merge");
    assert_eq!(bytes(&restored, &new_uri), b"target current");
    let links = restored.embedded_attachment_uris(&activity.id).unwrap();
    assert!(links.contains(&old_pin));
    assert!(links.contains(&old_uri));
}

#[test]
fn kept_attachment_links_pin_exact_bytes_including_after_backup_restore() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("initial", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let current_link = workspace.attachment_uri(&file.id).unwrap();
    let source = dir.path().join("edit.txt");
    std::fs::write(&source, b"review this").unwrap();
    workspace
        .update_attachment_content(&file.id, &source, Some("codex"))
        .unwrap();
    let automatic = workspace.attachment_history(&file.id).unwrap()[0].clone();
    assert!(
        workspace
            .attachment_version_uri(&file.id, &automatic.id)
            .is_err()
    );
    let kept = workspace
        .keep_attachment_version(&file.id, None, "For review", None, Some("codex"))
        .unwrap();
    let pin = workspace
        .attachment_version_uri(&file.id, &kept.id)
        .unwrap();
    assert_ne!(automatic.id, kept.id);
    assert_eq!(
        workspace
            .attachment_history(&file.id)
            .unwrap()
            .iter()
            .filter(|version| version.current)
            .count(),
        1
    );
    std::fs::write(&source, b"edit again").unwrap();
    workspace
        .update_attachment_content(&file.id, &source, Some("codex"))
        .unwrap();
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&current_link).unwrap()).unwrap(),
        b"edit again"
    );
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&pin).unwrap()).unwrap(),
        b"review this"
    );
    let portable = dir.path().join("portable.sqlite3");
    workspace.backup(&portable).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &portable).unwrap();
    let restored = Workspace::open(restored).unwrap();
    assert_eq!(
        std::fs::read(restored.attachment_open_path(&pin).unwrap()).unwrap(),
        b"review this"
    );
}

#[test]
fn undo_reinstates_the_start_of_quick_saves_without_overwriting_later_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("initial", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let path = dir.path().join("edit.txt");
    std::fs::write(&path, b"first").unwrap();
    let (_, first_undo) = workspace
        .update_attachment_content_with_undo(&file.id, &path, Some("codex"), None)
        .unwrap();
    let first = workspace.attachment_history(&file.id).unwrap()[0]
        .id
        .clone();
    std::fs::write(&path, b"quick save").unwrap();
    let (_, undo) = workspace
        .update_attachment_content_with_undo(&file.id, &path, Some("codex"), first_undo.as_ref())
        .unwrap();
    assert_eq!(workspace.attachment_history(&file.id).unwrap()[0].id, first);
    workspace.undo_attachment_content(&undo.unwrap()).unwrap();
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&file.id).unwrap()).unwrap(),
        b"original"
    );

    let (_, undo) = workspace
        .update_attachment_content_with_undo(&file.id, &path, Some("codex"), None)
        .unwrap();
    std::fs::write(&path, b"later edit").unwrap();
    workspace
        .update_attachment_content(&file.id, &path, Some("codex"))
        .unwrap();
    assert!(workspace.undo_attachment_content(&undo.unwrap()).is_err());
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&file.id).unwrap()).unwrap(),
        b"later edit"
    );
}

#[test]
fn expired_bytes_cannot_be_kept_or_restored_before_physical_reclaim() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&live).unwrap();
    let file = workspace
        .import_attachment_bytes("original", "original.txt", b"first", |_, _| true)
        .unwrap();
    let edit = dir.path().join("edit.txt");
    std::fs::write(&edit, b"automatic").unwrap();
    workspace
        .update_attachment_content(&file.id, &edit, Some("one"))
        .unwrap();
    let automatic = workspace.attachment_history(&file.id).unwrap()[0].clone();
    let kept = workspace
        .keep_attachment_version(&file.id, Some(&automatic.id), "Reviewed", None, None)
        .unwrap();
    std::fs::write(&edit, b"current").unwrap();
    workspace
        .update_attachment_content(&file.id, &edit, Some("two"))
        .unwrap();
    let old_bytes = workspace
        .attachment_revision_path(&file.id, &automatic.id)
        .unwrap();
    let database = rusqlite::Connection::open(&live).unwrap();
    database
        .execute(
            "UPDATE attachment_revisions SET expired_at = '2026-12-10T00:00:00Z' WHERE id = ?1",
            [&automatic.id],
        )
        .unwrap();
    assert!(old_bytes.exists());
    let keep =
        workspace.keep_attachment_version(&file.id, Some(&automatic.id), "Expired", None, None);
    assert!(keep.unwrap_err().to_string().contains("expired"));
    let restore = workspace.restore_attachment_version(&file.id, &automatic.id, None, None);
    assert!(matches!(restore, Err(error) if error.to_string().contains("expired")));
    let pin = workspace
        .attachment_version_uri(&file.id, &kept.id)
        .unwrap();
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&pin).unwrap()).unwrap(),
        b"automatic"
    );
}

#[test]
fn native_open_uses_disposable_named_copies_of_current_and_pinned_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("original", "original.txt", b"first", |_, _| true)
        .unwrap();
    let kept = workspace
        .keep_attachment_version(&file.id, None, "Reviewed", None, None)
        .unwrap();
    let pin = workspace
        .attachment_version_uri(&file.id, &kept.id)
        .unwrap();
    let later = dir.path().join("later.txt");
    std::fs::write(&later, b"later").unwrap();
    workspace
        .update_attachment_content(&file.id, &later, None)
        .unwrap();

    let cache = dir.path().join("cache");
    for (target, name, expected) in [
        (file.id.as_str(), "later.txt", b"later"),
        (pin.as_str(), "original.txt", b"first"),
    ] {
        let ticketd_core::AttachmentOpenTarget::LocalPath(opened) =
            workspace.prepare_attachment_open(target, &cache).unwrap()
        else {
            panic!("expected a local copy");
        };
        assert!(opened.starts_with(&cache));
        assert_eq!(opened.file_name().unwrap(), name);
        let managed = workspace.attachment_open_path(target).unwrap();
        assert_ne!(opened, managed);
        assert_eq!(std::fs::read(&opened).unwrap(), expected);
        std::fs::write(opened, b"saved").unwrap();
        assert_eq!(std::fs::read(managed).unwrap(), expected);
    }
}

#[test]
fn a_restored_workspace_rejects_undo_even_when_the_file_generation_matches() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&live).unwrap();
    let file = workspace
        .import_attachment_bytes("initial", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let path = dir.path().join("edit.txt");
    std::fs::write(&path, b"saved in backup").unwrap();
    let (replace, undo) = workspace
        .update_attachment_content_with_undo(&file.id, &path, None, None)
        .unwrap();
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    drop(workspace);
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();

    let mut restored = Workspace::open(&restored_path).unwrap();
    assert_eq!(
        restored.attachment(&file.id).unwrap().locator,
        replace.attachment.locator
    );
    let error = restored
        .undo_attachment_content(&undo.unwrap())
        .unwrap_err();
    assert!(error.to_string().contains("workspace has been replaced"));
    assert_eq!(
        std::fs::read(restored.attachment_open_path(&file.id).unwrap()).unwrap(),
        b"saved in backup"
    );
}

#[test]
fn replacement_uses_the_first_save_for_a_same_author_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("initial", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let path = dir.path().join("proof.txt");
    let first = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    let mut save = |minutes, bytes: &[u8], author| {
        std::fs::write(&path, bytes).unwrap();
        workspace
            .update_attachment_content_at(
                &file.id,
                &path,
                Some(author),
                first + chrono::Duration::minutes(minutes),
            )
            .unwrap()
            .changed
    };
    assert!(save(0, b"first", "codex"));
    assert!(save(9, b"second", "codex"));
    assert!(!save(10, b"second", "codex"));
    assert!(save(10, b"third", "codex"));
    assert!(save(11, b"fourth", "claude-code"));

    let history = workspace.attachment_history(&file.id).unwrap();
    assert_eq!(history.len(), 4);
    assert_eq!(history[0].author.as_deref(), Some("claude-code"));
    assert_eq!(
        history[2].first_saved_at.as_deref(),
        Some("2099-01-01T00:00:00.000Z")
    );
    assert_eq!(
        history[2].saved_at.as_deref(),
        Some("2099-01-01T00:09:00.000Z")
    );
    assert_eq!(
        std::fs::read(
            workspace
                .attachment_revision_path(&file.id, &history[2].id)
                .unwrap()
        )
        .unwrap(),
        b"second"
    );
}

#[test]
fn a_restore_after_a_future_head_uses_the_local_coalescing_and_retention_clock() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("first", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let path = dir.path().join("proof.txt");
    std::fs::write(&path, b"future head").unwrap();
    workspace
        .update_attachment_content_at(
            &file.id,
            &path,
            Some("codex"),
            chrono::Utc::now() + chrono::Duration::days(45),
        )
        .unwrap();
    let head = workspace.attachment_history(&file.id).unwrap()[0].clone();
    let head_path = workspace
        .attachment_revision_path(&file.id, &head.id)
        .unwrap();

    let before = chrono::Utc::now().timestamp_millis();
    workspace
        .restore_attachment_version(&file.id, &file.id, None, Some("codex"))
        .unwrap();
    let after = chrono::Utc::now().timestamp_millis();
    let history = workspace.attachment_history(&file.id).unwrap();
    let restored = &history[0];
    let first_saved_at =
        chrono::DateTime::parse_from_rfc3339(restored.first_saved_at.as_deref().unwrap())
            .unwrap()
            .to_utc();
    assert!((before..=after).contains(&first_saved_at.timestamp_millis()));
    assert!(restored.saved_at > head.saved_at);
    assert_eq!(history[1].replaced_at, restored.first_saved_at);
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&file.id).unwrap()).unwrap(),
        b"original"
    );

    std::fs::write(&path, b"first adjustment after restore").unwrap();
    workspace
        .update_attachment_content_at(
            &file.id,
            &path,
            Some("codex"),
            first_saved_at + chrono::Duration::minutes(9),
        )
        .unwrap();
    let current = &workspace.attachment_history(&file.id).unwrap()[0];
    assert_eq!(current.id, restored.id);
    assert_eq!(current.first_saved_at, restored.first_saved_at);

    let expiry = first_saved_at + chrono::Duration::days(30);
    workspace
        .upkeep(Some(&(expiry - chrono::Duration::seconds(1)).to_rfc3339()))
        .unwrap();
    assert_eq!(std::fs::read(&head_path).unwrap(), b"future head");
    workspace.upkeep(Some(&expiry.to_rfc3339())).unwrap();
    assert!(!head_path.exists());
}

#[test]
fn history_expires_at_thirty_days_after_replacement_and_keeps_its_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let id = old_workspace::workspace_with_attachment(&path, 131, "proof.txt", b"original");
    let mut workspace = Workspace::open(&path).unwrap();
    let source = dir.path().join("proof.txt");
    let saved_at = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    let replacement = saved_at + chrono::Duration::days(8);
    for (at, bytes) in [
        (saved_at, b"first".as_slice()),
        (replacement, b"second".as_slice()),
        (
            replacement + chrono::Duration::minutes(9),
            b"coalesced".as_slice(),
        ),
    ] {
        std::fs::write(&source, bytes).unwrap();
        workspace
            .update_attachment_content_at(&id, &source, Some("codex"), at)
            .unwrap();
    }
    let history = workspace.attachment_history(&id).unwrap();
    let earlier = history[1].clone();
    let stored = workspace
        .attachment_revision_path(&id, &earlier.id)
        .unwrap();
    assert_eq!(
        workspace
            .attachment_usage(&id)
            .unwrap()
            .retained_revision_bytes,
        13
    );
    let boundary = replacement + chrono::Duration::days(30);
    workspace
        .upkeep(Some(
            &(boundary - chrono::Duration::seconds(1)).to_rfc3339(),
        ))
        .unwrap();
    assert_eq!(std::fs::read(&stored).unwrap(), b"first");

    workspace.upkeep(Some(&boundary.to_rfc3339())).unwrap();
    assert!(!stored.exists());
    assert!(
        workspace
            .attachment_revision_path(&id, &earlier.id)
            .is_err()
    );
    let history = workspace.attachment_history(&id).unwrap();
    assert_eq!(history[1].id, earlier.id);
    assert!(history[1].expired_at.is_some());
    assert_eq!(history[1].saved_at, earlier.saved_at);
    assert_eq!(history[1].author, earlier.author);
    assert_eq!(history[2].label.as_deref(), Some("v1"));
    assert!(history[2].expired_at.is_none());
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&id).unwrap()).unwrap(),
        b"coalesced"
    );
    assert_eq!(
        workspace
            .attachment_cleanup_review(&id)
            .unwrap()
            .usage
            .retained_revision_bytes,
        8
    );
    let backup = dir.path().join("portable.sqlite3");
    workspace.backup(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(restored.attachment_history(&id).unwrap(), history);
    assert!(
        restored
            .export_attachment(
                &format!("{id}~{}", earlier.id),
                dir.path().join("expired.txt")
            )
            .is_err()
    );
    assert_eq!(
        std::fs::read(
            restored
                .attachment_revision_path(&id, &history[2].id)
                .unwrap()
        )
        .unwrap(),
        b"original"
    );
}

#[test]
fn overdue_revisions_are_unavailable_before_housekeeping_reclaims_the_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes("initial", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let original_path = workspace.attachment_open_path(&file.id).unwrap();
    let kept = workspace
        .keep_attachment_version(&file.id, None, "Review", None, None)
        .unwrap();
    let source = dir.path().join("proof.txt");
    std::fs::write(&source, b"replacement").unwrap();
    let replacement = chrono::Utc::now() - chrono::Duration::days(31);
    workspace
        .update_attachment_content_at(&file.id, &source, Some("codex"), replacement)
        .unwrap();

    let history = workspace.attachment_history(&file.id).unwrap();
    let original = history.iter().find(|row| row.id == file.id).unwrap();
    assert!(original.expired_at.is_some());
    assert!(history[0].current);
    assert!(history[0].expired_at.is_none());
    assert!(
        history
            .iter()
            .find(|row| row.id == kept.id)
            .unwrap()
            .expired_at
            .is_none()
    );
    for error in [
        workspace
            .attachment_revision_path(&file.id, &file.id)
            .unwrap_err(),
        workspace
            .keep_attachment_version(&file.id, Some(&file.id), "Late", None, None)
            .unwrap_err(),
        workspace
            .restore_attachment_version(&file.id, &file.id, None, None)
            .unwrap_err(),
    ] {
        assert!(error.to_string().contains("This file revision has expired"));
    }
    assert_eq!(
        workspace
            .attachment_usage(&file.id)
            .unwrap()
            .retained_revision_bytes,
        16
    );
    assert_eq!(std::fs::read(&original_path).unwrap(), b"original");

    workspace.upkeep(None).unwrap();
    assert!(!original_path.exists());
    assert_eq!(
        workspace
            .attachment_usage(&file.id)
            .unwrap()
            .retained_revision_bytes,
        8
    );
    assert_eq!(
        std::fs::read(
            workspace
                .attachment_revision_path(&file.id, &kept.id)
                .unwrap()
        )
        .unwrap(),
        b"original"
    );
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&file.id).unwrap()).unwrap(),
        b"replacement"
    );
}

#[test]
fn the_cap_exempts_current_and_kept_files_and_preserves_expired_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let id = old_workspace::workspace_with_attachment(&path, 131, "proof.txt", b"original");
    let mut workspace = Workspace::open(&path).unwrap();
    let source = dir.path().join("proof.txt");
    let first = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    for revision in 0_u8..102 {
        std::fs::write(&source, [revision]).unwrap();
        workspace
            .update_attachment_content_at(
                &id,
                &source,
                Some("codex"),
                first + chrono::Duration::minutes(i64::from(revision) * 11),
            )
            .unwrap();
    }
    let rows = workspace.attachment_history(&id).unwrap();
    assert_eq!(rows.len(), 103);
    assert!(rows[0].current);
    assert_eq!(
        rows.iter().filter(|row| row.expired_at.is_some()).count(),
        1
    );
    assert!(rows[101].expired_at.is_some());
    assert_eq!(rows[102].label.as_deref(), Some("v1"));
    assert_eq!(
        workspace
            .attachment_usage(&id)
            .unwrap()
            .retained_revision_bytes,
        108
    );
}

#[test]
fn expiry_leaves_the_bytes_when_a_kept_version_references_the_same_payload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let original = workspace
        .import_attachment_bytes("initial", "proof.txt", b"original", |_, _| true)
        .unwrap();
    let source = dir.path().join("proof.txt");
    std::fs::write(&source, b"replacement").unwrap();
    let replacement = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    workspace
        .update_attachment_content_at(&original.id, &source, Some("codex"), replacement)
        .unwrap();
    let kept = uuid::Uuid::new_v4().to_string();
    // The public update workflow assigns independent payloads. This fixture models
    // a kept reference sharing the automatic revision's physical bytes.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO attachment_revisions
                (attachment_id, id, payload_id, filename, size_bytes, first_saved_at, saved_at, label, replaced_at)
             SELECT attachment_id, ?2, payload_id, filename, size_bytes, first_saved_at, saved_at, 'Review', replaced_at
             FROM attachment_revisions WHERE attachment_id = ?1 AND id = ?1",
            rusqlite::params![original.id, kept],
        )
        .unwrap();
    workspace
        .upkeep(Some(
            &(replacement + chrono::Duration::days(30)).to_rfc3339(),
        ))
        .unwrap();

    assert!(
        workspace
            .attachment_revision_path(&original.id, &original.id)
            .is_err()
    );
    assert_eq!(
        std::fs::read(
            workspace
                .attachment_revision_path(&original.id, &kept)
                .unwrap()
        )
        .unwrap(),
        b"original"
    );
    assert_eq!(
        workspace
            .attachment_usage(&original.id)
            .unwrap()
            .retained_revision_bytes,
        8
    );
}

#[test]
fn backfill_ignores_a_kept_copy_when_identifying_the_replacement_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let id = old_workspace::workspace_with_attachment(&path, 132, "proof.txt", b"original");
    let start = chrono::DateTime::parse_from_rfc3339("2099-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    let earlier = uuid::Uuid::new_v4().to_string();
    let copied = uuid::Uuid::new_v4().to_string();
    let current = uuid::Uuid::new_v4().to_string();
    let attachment_dir = path.with_extension("sqlite3.attachments");
    let fixture = rusqlite::Connection::open(&path).unwrap();
    fixture
        .execute(
            "INSERT INTO attachment_revisions
                (attachment_id, id, payload_id, filename, size_bytes, first_saved_at, saved_at, label)
             SELECT id, id, id, original_filename, size_bytes, added_at, added_at, 'v1'
             FROM attachments WHERE id = ?1",
            [&id],
        )
        .unwrap();
    for (revision, days, bytes, label) in [
        (&earlier, 0, b"revision".as_slice(), None),
        (&copied, 5, b"original".as_slice(), Some("Independent copy")),
        (&current, 10, b"current".as_slice(), None),
    ] {
        let payload = attachment_dir.join(format!("revision-{id}-{revision}/bytes"));
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join("proof.txt"), bytes).unwrap();
        fixture
            .execute(
                "INSERT INTO attachment_revisions
                    (attachment_id, id, payload_id, filename, size_bytes, first_saved_at, saved_at, label)
                 VALUES (?1, ?2, ?2, 'proof.txt', ?3, ?4, ?4, ?5)",
                rusqlite::params![
                    id,
                    revision,
                    bytes.len(),
                    (start + chrono::Duration::days(days)).to_rfc3339(),
                    label,
                ],
            )
            .unwrap();
    }
    fixture
        .execute(
            "UPDATE attachments SET locator = ?2, size_bytes = 7 WHERE id = ?1",
            [&id, &format!("revision-{id}-{current}/bytes/proof.txt")],
        )
        .unwrap();
    drop(fixture);
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .upkeep(Some(&(start + chrono::Duration::days(35)).to_rfc3339()))
        .unwrap();
    assert_eq!(
        std::fs::read(workspace.attachment_revision_path(&id, &earlier).unwrap()).unwrap(),
        b"revision"
    );
    workspace
        .upkeep(Some(&(start + chrono::Duration::days(40)).to_rfc3339()))
        .unwrap();
    assert!(workspace.attachment_revision_path(&id, &earlier).is_err());
}

#[test]
fn replacing_a_legacy_snapshot_preserves_its_identity_and_hardlinked_bytes() {
    for format in [130, 131] {
        verify_legacy_snapshot_replacement(format);
    }
}

#[allow(clippy::unwrap_used)] // Setup or assertion failures fail the calling test.
fn verify_legacy_snapshot_replacement(format: i64) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let id = old_workspace::workspace_with_attachment(&path, format, "existing.txt", b"original");
    let original = path
        .with_extension("sqlite3.attachments")
        .join(&id)
        .join("bytes")
        .join("existing.txt");
    let backup = dir.path().join("hardlinked-backup.txt");
    std::fs::hard_link(original, &backup).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let uri = workspace.attachment_uri(&id).unwrap();
    let plan = workspace.create_plan("Review").unwrap();
    workspace.set_plan_attachment(&plan.id, &id, true).unwrap();
    let source = dir.path().join("updated.txt");
    std::fs::write(&source, b"replacement bytes").unwrap();

    let saved = workspace
        .update_attachment_content(&id, &source, Some("codex"))
        .unwrap();

    assert!(saved.changed);
    assert_eq!(workspace.resolve_attachment_uri(&uri).unwrap().id, id);
    assert_eq!(workspace.attachments(20, 0).unwrap().len(), 1);
    assert_eq!(
        workspace.plan_attachments(&plan.id).unwrap(),
        [saved.attachment]
    );
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&id).unwrap()).unwrap(),
        b"replacement bytes"
    );
    assert_eq!(std::fs::read(backup).unwrap(), b"original");
    let history = workspace.attachment_history(&id).unwrap();
    assert_eq!(history.len(), 2);
    assert!(history[0].current);
    assert_eq!(history[0].author.as_deref(), Some("codex"));
    assert_eq!(history[1].label.as_deref(), Some("v1"));
    assert_eq!(
        std::fs::read(
            workspace
                .attachment_revision_path(&id, &history[1].id)
                .unwrap()
        )
        .unwrap(),
        b"original"
    );
    let portable = dir.path().join("portable.sqlite3");
    workspace.backup(&portable).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &portable).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(restored.resolve_attachment_uri(&uri).unwrap().id, id);
    assert_eq!(
        std::fs::read(
            restored
                .attachment_revision_path(&id, &history[1].id)
                .unwrap()
        )
        .unwrap(),
        b"original"
    );
}

#[test]
fn upload_limit_is_workspace_configuration_and_applies_to_actual_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.attachment_upload_limit().unwrap(), 104_857_600);
    assert!(workspace.set_attachment_upload_limit(0).is_err());
    workspace.set_attachment_upload_limit(8).unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.attachment_upload_limit().unwrap(), 8);
    let source = dir.path().join("growing.bin");
    std::fs::write(&source, b"1234").unwrap();
    let error = workspace
        .import_attachment_with_progress("growing", &source, None, |copied, _| {
            if copied == 0 {
                std::fs::write(&source, b"123456789").unwrap();
            }
            true
        })
        .unwrap_err();
    assert!(error.to_string().contains("8 bytes"));
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
    std::fs::write(&source, b"12345678").unwrap();
    let stored = workspace
        .import_attachment("growing", &source, None)
        .unwrap();
    assert_eq!(stored.size_bytes, Some(8));
    workspace.set_attachment_upload_limit(1).unwrap();
    std::fs::remove_file(&source).unwrap();
    assert_eq!(
        workspace
            .import_attachment("growing", &source, None)
            .unwrap(),
        stored
    );
}

#[test]
fn screenshot_capture_cancels_independently_and_replays_completed_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let bytes = vec![42; 131_073];
    let mut progress = Vec::new();
    assert!(
        workspace
            .import_attachment_bytes("capture", "screenshot.png", &bytes, |copied, total| {
                progress.push((copied, total));
                copied < 65_536
            })
            .unwrap_err()
            .to_string()
            .contains("canceled")
    );
    assert_eq!(progress, [(0, 131_073), (65_536, 131_073)]);
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
    let stored = workspace
        .import_attachment_bytes("capture", "screenshot.png", &bytes, |_, _| true)
        .unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace
            .import_attachment_bytes("capture", "screenshot.png", &bytes, |_, _| false)
            .unwrap(),
        stored
    );
    assert!(matches!(
        workspace.import_attachment_bytes("capture", "screenshot.png", b"other", |_, _| true),
        Err(ticketd_core::Error::RequestConflict(_))
    ));
    assert!(
        workspace
            .import_attachment_bytes("bad-name", "../escape.png", b"bytes", |_, _| true)
            .is_err()
    );
    let exported = dir.path().join("export.png");
    workspace.export_attachment(&stored.id, &exported).unwrap();
    assert_eq!(std::fs::read(exported).unwrap(), bytes);
    workspace.set_attachment_upload_limit(2).unwrap();
    assert!(
        workspace
            .import_attachment_bytes("too-large", "large.png", b"123", |_, _| true)
            .is_err()
    );
    assert_eq!(workspace.attachments(50, 0).unwrap(), [stored]);
}

#[test]
fn upload_configuration_upgrade_and_backup_preserve_existing_snapshots_and_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    // Format 48 had local snapshots but no upload configuration.
    let id = old_workspace::workspace_with_attachment(&path, 48, "existing.txt", b"preserve");
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.attachment_upload_limit().unwrap(), 104857600);
    let uri = workspace.attachment_uri(&id).unwrap();
    let file = workspace.resolve_attachment_uri(&uri).unwrap();
    assert_eq!(file.id, id);
    workspace.set_attachment_upload_limit(17).unwrap();
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    drop(workspace);
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let workspace = Workspace::open(&restored).unwrap();
    assert_eq!(workspace.attachment_upload_limit().unwrap(), 17);
    let file = ticketd_core::Attachment {
        added_at: None,
        ..file
    };
    assert_eq!(workspace.resolve_attachment_uri(&uri).unwrap(), file);
    let export = dir.path().join("export.txt");
    workspace.export_attachment(&file.id, &export).unwrap();
    assert_eq!(std::fs::read(export).unwrap(), b"preserve");
}

#[test]
fn snapshots_survive_source_deletion_reopen_and_detaching_one_ticket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let source = dir.path().join("trace.bin");
    std::fs::write(&source, [0, 255, 13, 10, 42]).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let first = workspace.create_ticket("Investigate").unwrap();
    let second = workspace.create_ticket("Verify").unwrap();
    let file = workspace
        .import_attachment("upload-1", &source, Some("Diagnostic trace"))
        .unwrap();
    workspace
        .set_ticket_attachment(&first.reference, &file.id, true)
        .unwrap();
    workspace
        .set_ticket_attachment(&second.reference, &file.id, true)
        .unwrap();
    std::fs::remove_file(&source).unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.attachment(&file.id).unwrap(), file);
    assert_eq!(file.original_filename, "trace.bin");
    assert_eq!(file.size_bytes, Some(5));
    assert_eq!(
        workspace
            .import_attachment("upload-1", &source, Some("Diagnostic trace"))
            .unwrap(),
        file
    );
    workspace
        .set_ticket_attachment(&first.reference, &file.id, false)
        .unwrap();
    assert!(
        workspace
            .ticket_attachments(&first.reference)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace.ticket_attachments(&second.reference).unwrap(),
        std::slice::from_ref(&file)
    );
    assert_eq!(
        workspace.attachments(50, 0).unwrap(),
        std::slice::from_ref(&file)
    );
    let exported = dir.path().join("export.bin");
    workspace.export_attachment(&file.id, &exported).unwrap();
    assert_eq!(std::fs::read(&exported).unwrap(), [0, 255, 13, 10, 42]);
    assert!(workspace.export_attachment(&file.id, &exported).is_err());
}

#[test]
fn completed_bytes_and_identity_survive_a_failed_database_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let source = dir.path().join(".ticketd-upload.json");
    std::fs::write(&source, b"original valid bytes").unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let previous = workspace
        .read_after_attachment_discovery(|w| w.attachment_browse_counts(false))
        .unwrap();
    assert_eq!(previous.all, 0);
    let faults = rusqlite::Connection::open(&path).unwrap();
    faults.execute_batch("PRAGMA foreign_keys=ON;
        CREATE TABLE commit_failure (id TEXT REFERENCES tickets(id) DEFERRABLE INITIALLY DEFERRED);
        CREATE TRIGGER fail_upload_commit AFTER INSERT ON attachments BEGIN INSERT INTO commit_failure VALUES ('missing-ticket'); END;").unwrap();
    assert!(
        workspace
            .import_attachment("recover-upload", &source, None)
            .is_err()
    );
    std::fs::remove_file(&source).unwrap();
    faults
        .execute_batch("DROP TRIGGER fail_upload_commit; DROP TABLE commit_failure;")
        .unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    let read_page = |workspace: &Workspace, quarantined| {
        workspace.read_after_attachment_discovery(|w| {
            Ok((
                w.browse_attachments(
                    ticketd_core::AttachmentBrowseType::All,
                    ticketd_core::AttachmentBrowseSort::Added,
                    quarantined,
                    50,
                    0,
                )?,
                w.attachment_browse_counts(quarantined)?,
            ))
        })
    };
    let (recovered, totals) = read_page(&workspace, false).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(totals.all, 1);
    let retried = workspace
        .import_attachment("recover-upload", &source, None)
        .unwrap();
    assert_eq!(retried, recovered[0].attachment);
    let export = dir.path().join("recovered.json");
    workspace.export_attachment(&retried.id, &export).unwrap();
    assert_eq!(std::fs::read(export).unwrap(), b"original valid bytes");

    workspace.quarantine_attachment(&retried.id).unwrap();
    let (quarantined, totals) = read_page(&workspace, true).unwrap();
    assert_eq!(totals.quarantined, 1);
    assert_eq!(totals.all, 1);
    assert_eq!(quarantined.len(), 1);
    assert_eq!(quarantined[0].attachment.id, retried.id);
}

#[test]
fn a_completed_upload_keeps_its_retry_id_reserved_after_database_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let source = dir.path().join("trace.log");
    std::fs::write(&source, b"keep these bytes").unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let faults = rusqlite::Connection::open(&path).unwrap();
    faults.execute_batch("CREATE TRIGGER fail_upload BEFORE INSERT ON attachments BEGIN SELECT RAISE(ABORT, 'failed metadata save'); END;").unwrap();
    assert!(
        workspace
            .import_attachment("reserved", &source, None)
            .is_err()
    );
    faults.execute_batch("DROP TRIGGER fail_upload;").unwrap();
    let other = ticketd_core::WriteRequest::CreateTicket {
        title: "Different operation".into(),
        project_id: None,
    };
    assert!(matches!(
        workspace.write(Some("reserved"), other),
        Err(ticketd_core::Error::RequestConflict(_))
    ));
    let file = workspace
        .import_attachment("reserved", &source, None)
        .unwrap();
    let export = dir.path().join("export.log");
    workspace.export_attachment(&file.id, &export).unwrap();
    assert_eq!(std::fs::read(export).unwrap(), b"keep these bytes");
}

#[test]
fn backup_restore_and_safety_copy_preserve_retained_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Keep my file").unwrap();
    let old = dir.path().join("before.sqlite3");
    workspace.backup(&old).unwrap();
    let source = dir.path().join("trace.log");
    std::fs::write(&source, b"retained").unwrap();
    let file = workspace
        .import_attachment("backup-file", &source, None)
        .unwrap();
    workspace
        .set_ticket_attachment(&ticket.reference, &file.id, true)
        .unwrap();
    let complete = dir.path().join("complete.sqlite3");
    workspace.backup(&complete).unwrap();
    drop(workspace);
    let safety = Workspace::restore(&path, &old).unwrap().unwrap();
    let workspace = Workspace::open(&path).unwrap();
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
    drop(workspace);
    Workspace::restore(&path, &safety).unwrap();
    let workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.ticket_attachments(&ticket.reference).unwrap(),
        std::slice::from_ref(&file)
    );
    let exported = dir.path().join("restored.log");
    workspace.export_attachment(&file.id, &exported).unwrap();
    assert_eq!(std::fs::read(exported).unwrap(), b"retained");
    drop(workspace);
    let elsewhere = dir.path().join("elsewhere.sqlite3");
    Workspace::restore(&elsewhere, &complete).unwrap();
    let workspace = Workspace::open(&elsewhere).unwrap();
    let exported = dir.path().join("elsewhere.log");
    workspace.export_attachment(&file.id, &exported).unwrap();
    assert_eq!(std::fs::read(exported).unwrap(), b"retained");
}

#[test]
fn revised_uploads_create_new_identities_and_retry_ids_cannot_change_content() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let source = dir.path().join("report.txt");
    std::fs::write(&source, b"version one").unwrap();
    let original = workspace
        .import_attachment("original", &source, None)
        .unwrap();
    std::fs::write(&source, b"version two").unwrap();
    let revision = workspace
        .import_attachment("revision", &source, None)
        .unwrap();
    assert_ne!(original.id, revision.id);
    assert_eq!(
        workspace
            .import_attachment("original", &source, None)
            .unwrap(),
        original
    );
    assert!(matches!(
        workspace.import_attachment("original", &source, Some("Changed")),
        Err(ticketd_core::Error::RequestConflict(_))
    ));
    workspace
        .write(
            Some("already-used"),
            ticketd_core::WriteRequest::CreateTicket {
                title: "Other operation".into(),
                project_id: None,
            },
        )
        .unwrap();
    assert!(matches!(
        workspace.import_attachment("already-used", &source, None),
        Err(ticketd_core::Error::RequestConflict(_))
    ));
    for (file, expected) in [(original, b"version one"), (revision, b"version two")] {
        let export = dir.path().join(&file.id);
        workspace.export_attachment(&file.id, &export).unwrap();
        assert_eq!(std::fs::read(export).unwrap(), expected);
    }
}

#[test]
fn failed_association_keeps_the_snapshot_reusable_and_retry_changes_only_one_reference() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Investigate").unwrap();
    let source = dir.path().join("trace.log");
    std::fs::write(&source, b"valid bytes").unwrap();
    let file = workspace
        .import_attachment("stored", &source, None)
        .unwrap();
    let faults = rusqlite::Connection::open(&path).unwrap();
    faults.execute_batch("CREATE TRIGGER fail_association BEFORE INSERT ON ticket_attachments BEGIN SELECT RAISE(ABORT, 'simulated failed association'); END;").unwrap();
    let link = || ticketd_core::WriteRequest::SetTicketAttachment {
        reference: ticket.reference.clone(),
        attachment_id: file.id.clone(),
        present: true,
    };
    assert!(workspace.write(Some("association"), link()).is_err());
    assert!(
        workspace
            .ticket_attachments(&ticket.reference)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace.attachments(50, 0).unwrap(),
        std::slice::from_ref(&file)
    );
    faults
        .execute_batch("DROP TRIGGER fail_association;")
        .unwrap();
    std::fs::remove_file(source).unwrap();
    let result = workspace.write(Some("association"), link()).unwrap();
    assert_eq!(
        workspace.write(Some("association"), link()).unwrap(),
        result
    );
    assert_eq!(
        workspace.ticket_attachments(&ticket.reference).unwrap(),
        std::slice::from_ref(&file)
    );
    let export = dir.path().join("export.log");
    workspace.export_attachment(&file.id, &export).unwrap();
    assert_eq!(std::fs::read(export).unwrap(), b"valid bytes");
}

#[test]
fn invalid_or_oversized_files_and_filesystem_failure_never_create_valid_attachments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let source = dir.path().join("trace.bin");
    let file = std::fs::File::create(&source).unwrap();
    file.set_len(ticketd_core::DEFAULT_ATTACHMENT_LIMIT + 1)
        .unwrap();
    drop(file);
    assert!(
        workspace
            .import_attachment("size", &source, None)
            .unwrap_err()
            .to_string()
            .contains("100 MiB")
    );
    assert!(
        workspace
            .import_attachment("directory", dir.path(), None)
            .is_err()
    );
    assert!(
        workspace
            .import_attachment("missing", dir.path().join("absent"), None)
            .is_err()
    );
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
    std::fs::write(&source, b"valid source").unwrap();
    let root = dir.path().join("workspace.sqlite3.attachments");
    std::fs::remove_file(root.join(".uploads.lock")).unwrap();
    std::fs::remove_dir(&root).unwrap();
    std::fs::write(&root, b"existing valid file").unwrap();
    assert!(
        workspace
            .import_attachment("file-retry", &source, None)
            .is_err()
    );
    assert_eq!(std::fs::read(&root).unwrap(), b"existing valid file");
    assert_eq!(std::fs::read(&source).unwrap(), b"valid source");
    std::fs::remove_file(root).unwrap();
    let file = workspace
        .import_attachment("file-retry", &source, None)
        .unwrap();
    assert_eq!(workspace.attachments(50, 0).unwrap(), [file]);
}

#[test]
fn concurrent_workspace_instances_retry_one_upload_without_duplicating_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let source = dir.path().join("concurrent.txt");
    std::fs::write(&source, b"concurrent bytes").unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let path = path.clone();
            let source = source.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut workspace = Workspace::open(path).unwrap();
                barrier.wait();
                workspace
                    .import_attachment("same-upload", source, None)
                    .unwrap()
            })
        })
        .collect();
    let files: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert!(files.iter().all(|file| file == &files[0]));
    let workspace = Workspace::open(path).unwrap();
    assert_eq!(workspace.attachments(50, 0).unwrap(), [files[0].clone()]);
}

#[test]
fn missing_bytes_retain_identity_and_references_but_cannot_be_exported_or_newly_linked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let source = dir.path().join("program.exe");
    std::fs::write(&source, b"arbitrary file").unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Keep reference").unwrap();
    let file = workspace
        .import_attachment("arbitrary", &source, None)
        .unwrap();
    workspace
        .set_ticket_attachment(&ticket.reference, &file.id, true)
        .unwrap();
    assert!(
        workspace
            .attachment_open_path(&file.id)
            .unwrap_err()
            .to_string()
            .contains("export")
    );
    std::fs::remove_file(
        dir.path()
            .join("workspace.sqlite3.attachments")
            .join(&file.locator),
    )
    .unwrap();
    assert_eq!(
        workspace.ticket_attachments(&ticket.reference).unwrap(),
        std::slice::from_ref(&file)
    );
    assert_eq!(workspace.attachment(&file.id).unwrap(), file);
    let export = dir.path().join("export.exe");
    assert!(workspace.export_attachment(&file.id, &export).is_err());
    assert!(!export.exists());
    let other = workspace.create_ticket("Another ticket").unwrap();
    assert!(
        workspace
            .set_ticket_attachment(&other.reference, &file.id, true)
            .is_err()
    );
    assert!(
        workspace
            .ticket_attachments(&other.reference)
            .unwrap()
            .is_empty()
    );
    workspace
        .set_ticket_attachment(&ticket.reference, &file.id, false)
        .unwrap();
}

fn attachments_root(workspace_path: &std::path::Path) -> std::path::PathBuf {
    let mut root = workspace_path.as_os_str().to_os_string();
    root.push(".attachments");
    std::path::PathBuf::from(root)
}

#[allow(clippy::unwrap_used)] // Setup failures fail the calling test.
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

#[allow(clippy::unwrap_used)] // Setup failures fail the calling test.
fn publish_interrupted_upload(
    workspace: &mut Workspace,
    workspace_path: &std::path::Path,
    request_id: &str,
    filename: &str,
    bytes: &[u8],
) -> String {
    let root = attachments_root(workspace_path);
    let before = uuid_directories(&root);
    let faults = rusqlite::Connection::open(workspace_path).unwrap();
    faults
        .execute_batch(
            "CREATE TRIGGER fail_upload BEFORE INSERT ON attachments
             BEGIN SELECT RAISE(ABORT, 'failed metadata save'); END;",
        )
        .unwrap();
    assert!(
        workspace
            .import_attachment_bytes(request_id, filename, bytes, |_, _| true)
            .is_err()
    );
    faults.execute_batch("DROP TRIGGER fail_upload;").unwrap();
    let after = uuid_directories(&root);
    let mut added = after.difference(&before);
    let id = added.next().unwrap().clone();
    assert!(added.next().is_none());
    id
}

#[test]
fn attachment_history_recovers_interrupted_upload_and_preserves_retry_identity() {
    for reopen in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let bytes = b"published before registration";
        let mut workspace = Workspace::open(&path).unwrap();
        let id =
            publish_interrupted_upload(&mut workspace, &path, "history-retry", "notes.txt", bytes);
        if reopen {
            drop(workspace);
            workspace = Workspace::open(&path).unwrap();
        }

        let history = workspace.attachment_history(&id).unwrap();
        assert_eq!(history.len(), 1, "reopen={reopen}");
        assert_eq!(history[0].id, id);
        assert_eq!(history[0].filename, "notes.txt");
        assert_eq!(history[0].size_bytes, bytes.len() as u64);
        assert!(history[0].current);

        let retried = workspace
            .import_attachment_bytes("history-retry", "notes.txt", bytes, |_, _| true)
            .unwrap();
        assert_eq!(retried.id, id);
        let export = dir.path().join("exported.txt");
        workspace.export_attachment(&retried.id, &export).unwrap();
        assert_eq!(std::fs::read(export).unwrap(), bytes);
    }
}

#[test]
fn attachment_revision_path_and_version_export_recover_interrupted_upload() {
    for (reopen, use_version_export) in [(false, false), (true, false), (false, true), (true, true)]
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let bytes = b"kept revision bytes before db commit";
        let mut workspace = Workspace::open(&path).unwrap();
        let id =
            publish_interrupted_upload(&mut workspace, &path, "revision-retry", "draft.bin", bytes);
        if reopen {
            drop(workspace);
            workspace = Workspace::open(&path).unwrap();
        }

        if use_version_export {
            let export = dir.path().join("exported.bin");
            workspace
                .export_attachment(&format!("{id}~{id}"), &export)
                .unwrap();
            assert_eq!(std::fs::read(export).unwrap(), bytes);
        } else {
            let resolved = workspace.attachment_revision_path(&id, &id).unwrap();
            assert_eq!(std::fs::read(resolved).unwrap(), bytes);
        }

        let retried = workspace
            .import_attachment_bytes("revision-retry", "draft.bin", bytes, |_, _| true)
            .unwrap();
        assert_eq!(retried.id, id);
    }
}

#[test]
fn damaged_or_mismatched_manifest_errors_for_missing_id_without_disrupting_recorded_files() {
    for mismatch in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let recorded = workspace
            .import_attachment_bytes("recorded", "recorded.txt", b"recorded bytes", |_, _| true)
            .unwrap();
        let kept = workspace
            .keep_attachment_version(&recorded.id, None, "Baseline", None, None)
            .unwrap();

        let broken_id = publish_interrupted_upload(
            &mut workspace,
            &path,
            "broken-retry",
            "broken.txt",
            b"preserve broken bytes",
        );
        let root = attachments_root(&path);
        let unrecognized_dir = root.join("unrecognized-staging");
        std::fs::create_dir_all(&unrecognized_dir).unwrap();
        let unrecognized_file = unrecognized_dir.join("notes.bin");
        std::fs::write(&unrecognized_file, b"unrecognized bytes").unwrap();

        let manifest = root.join(&broken_id).join(".ticketd-upload.json");
        if mismatch {
            let mut parsed: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
            parsed["attachment"]["id"] =
                serde_json::Value::String(uuid::Uuid::new_v4().to_string());
            std::fs::write(&manifest, serde_json::to_vec(&parsed).unwrap()).unwrap();
        } else {
            std::fs::write(&manifest, b"{not valid json").unwrap();
        }

        // Already-recorded files skip folder scans and stay readable despite unrelated broken folders.
        let recorded_history = workspace.attachment_history(&recorded.id).unwrap();
        assert_eq!(recorded_history.len(), 2);
        assert_eq!(
            std::fs::read(
                workspace
                    .attachment_revision_path(&recorded.id, &kept.id)
                    .unwrap()
            )
            .unwrap(),
            b"recorded bytes"
        );

        let history_err = workspace.attachment_history(&broken_id).unwrap_err();
        assert!(
            history_err.to_string().contains(&broken_id),
            "{history_err}"
        );
        assert!(
            workspace
                .attachment_revision_path(&broken_id, &broken_id)
                .is_err()
        );
        assert!(workspace.attachments(50, 0).is_err());
        assert!(
            workspace
                .import_attachment_bytes("blocked-upload", "other.txt", b"other", |_, _| true)
                .is_err()
        );
        assert!(workspace.backup(dir.path().join("backup.sqlite3")).is_err());
        assert_eq!(
            std::fs::read(root.join(&broken_id).join("bytes/broken.txt")).unwrap(),
            b"preserve broken bytes"
        );
        assert_eq!(
            std::fs::read(&unrecognized_file).unwrap(),
            b"unrecognized bytes"
        );
    }
}

#[test]
fn read_scope_keeps_unrecorded_history_recovery_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let recorded = workspace
        .import_attachment_bytes("recorded", "recorded.txt", b"recorded bytes", |_, _| true)
        .unwrap();
    let unrecorded = publish_interrupted_upload(
        &mut workspace,
        &path,
        "query-only-check",
        "pending.txt",
        b"pending",
    );

    assert_eq!(
        workspace
            .read(|w| w.attachment_history(&recorded.id))
            .unwrap()
            .len(),
        1
    );
    let readonly_err = workspace
        .read(|w| w.attachment_history(&unrecorded))
        .unwrap_err()
        .to_string()
        .to_lowercase();
    assert!(readonly_err.contains("readonly"), "{readonly_err}");

    // Recovering outside read_scope still succeeds afterwards.
    assert_eq!(workspace.attachment_history(&unrecorded).unwrap().len(), 1);
}

#[test]
fn history_reads_preserve_quarantine_and_locator_checks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let file = workspace
        .import_attachment_bytes("checked", "checked.txt", b"initial bytes", |_, _| true)
        .unwrap();
    let kept = workspace
        .keep_attachment_version(&file.id, None, "Snapshot", None, None)
        .unwrap();
    let replacement = dir.path().join("next.txt");
    std::fs::write(&replacement, b"newer bytes").unwrap();
    workspace
        .update_attachment_content(&file.id, &replacement, None)
        .unwrap();

    workspace.quarantine_attachment(&file.id).unwrap();
    assert_eq!(
        std::fs::read(
            workspace
                .attachment_revision_path(&file.id, &kept.id)
                .unwrap()
        )
        .unwrap(),
        b"initial bytes"
    );
    workspace.purge_attachment(&file.id).unwrap();
    assert!(
        workspace
            .attachment_revision_path(&file.id, &kept.id)
            .is_err()
    );

    let bad_locator = workspace
        .import_attachment_bytes("bad-locator", "safe.txt", b"safe bytes", |_, _| true)
        .unwrap();
    let bad_kept = workspace
        .keep_attachment_version(&bad_locator.id, None, "Kept", None, None)
        .unwrap();
    let db =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .unwrap();
    db.execute(
        "UPDATE attachments SET locator = '../escape/safe.txt' WHERE id = ?1",
        [&bad_locator.id],
    )
    .unwrap();
    db.execute(
        "UPDATE attachment_revisions SET filename = '../escape.txt' WHERE attachment_id = ?1 AND id = ?2",
        rusqlite::params![&bad_locator.id, &bad_kept.id],
    )
    .unwrap();
    drop(db);
    let current_err = workspace
        .export_attachment(&bad_locator.id, dir.path().join("out-current.txt"))
        .unwrap_err()
        .to_string();
    assert!(
        current_err.contains("Invalid managed snapshot locator"),
        "{current_err}"
    );
    let err = workspace
        .attachment_revision_path(&bad_locator.id, &bad_kept.id)
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid managed snapshot locator"), "{err}");
    assert!(
        workspace
            .export_attachment(
                &format!("{}~{}", bad_locator.id, bad_kept.id),
                dir.path().join("out.txt")
            )
            .is_err()
    );
}

/// Registration state seen by a separate read-only connection, so the check cannot
/// itself trigger recovery.
#[derive(Debug, PartialEq, Eq)]
struct Registration {
    attachments: i64,
    outcomes: i64,
    origins: i64,
    ticket_links: i64,
    plan_links: i64,
}

#[allow(clippy::unwrap_used)] // Setup failures fail the calling test.
fn observe_registration(path: &std::path::Path, id: &str, request_id: &str) -> Registration {
    let observer =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let count =
        |sql: &str, key: &str| -> i64 { observer.query_row(sql, [key], |r| r.get(0)).unwrap() };
    Registration {
        attachments: count("SELECT COUNT(*) FROM attachments WHERE id=?1", id),
        outcomes: count(
            "SELECT COUNT(*) FROM request_outcomes WHERE id=?1",
            request_id,
        ),
        origins: count(
            "SELECT COUNT(*) FROM record_origins WHERE kind='attachment' AND record_id=?1",
            id,
        ),
        ticket_links: count(
            "SELECT COUNT(*) FROM ticket_attachments WHERE attachment_id=?1",
            id,
        ),
        plan_links: count(
            "SELECT COUNT(*) FROM plan_attachments WHERE attachment_id=?1",
            id,
        ),
    }
}

const NOT_REGISTERED: Registration = Registration {
    attachments: 0,
    outcomes: 0,
    origins: 0,
    ticket_links: 0,
    plan_links: 0,
};
const REGISTERED_UNLINKED: Registration = Registration {
    attachments: 1,
    outcomes: 1,
    origins: 1,
    ticket_links: 0,
    plan_links: 0,
};

#[test]
fn library_search_is_the_first_read_to_recover_an_interrupted_upload() {
    for reopen in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let bytes = b"found by library search";
        let mut workspace = Workspace::open(&path).unwrap();
        let recorded = workspace
            .import_attachment_bytes("recorded", "unrelated.txt", b"unrelated", |_, _| true)
            .unwrap();
        let id =
            publish_interrupted_upload(&mut workspace, &path, "search-1", "quarterly.txt", bytes);
        assert_eq!(observe_registration(&path, &id, "search-1"), NOT_REGISTERED);
        if reopen {
            drop(workspace);
            workspace = Workspace::open(&path).unwrap();
        }
        // Incomplete staging stays invisible to the scan.
        let staging = attachments_root(&path).join(".upload-half-done");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("partial.bin"), b"partial").unwrap();

        let query = |search: &str, limit: u32, offset: u32| ticketd_core::AttachmentQuery {
            search: search.into(),
            limit,
            offset,
            ..Default::default()
        };
        let found = workspace
            .search_attachments(&query("quarterly", 50, 0))
            .unwrap();
        assert_eq!(found.len(), 1, "reopen={reopen}");
        assert_eq!(found[0].attachment.id, id);
        // Registered by the very first read, before any other Workspace operation.
        assert_eq!(
            observe_registration(&path, &id, "search-1"),
            REGISTERED_UNLINKED
        );

        // Other filters and pages expose neither unrelated Files nor duplicates.
        let miss = workspace
            .search_attachments(&query("nomatch", 50, 0))
            .unwrap();
        assert!(miss.is_empty());
        let all = workspace.search_attachments(&query("", 50, 0)).unwrap();
        let mut ids: Vec<_> = all.iter().map(|r| r.attachment.id.clone()).collect();
        ids.sort();
        let mut expected = vec![id.clone(), recorded.id.clone()];
        expected.sort();
        assert_eq!(ids, expected);
        let first = workspace.search_attachments(&query("", 1, 0)).unwrap();
        let second = workspace.search_attachments(&query("", 1, 1)).unwrap();
        let third = workspace.search_attachments(&query("", 1, 2)).unwrap();
        assert_eq!((first.len(), second.len(), third.len()), (1, 1, 0));
        assert_ne!(first[0].attachment.id, second[0].attachment.id);

        // Repeat discovery, retry the original request and reopen: one registration.
        let retried = workspace
            .import_attachment_bytes("search-1", "quarterly.txt", bytes, |_, _| true)
            .unwrap();
        assert_eq!(retried.id, id);
        drop(workspace);
        let workspace = Workspace::open(&path).unwrap();
        assert_eq!(
            workspace
                .search_attachments(&query("quarterly", 50, 0))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            observe_registration(&path, &id, "search-1"),
            REGISTERED_UNLINKED
        );
        let export = dir.path().join("out.txt");
        workspace.export_attachment(&id, &export).unwrap();
        assert_eq!(std::fs::read(export).unwrap(), bytes);
        assert!(staging.join("partial.bin").exists());
    }
}

#[test]
fn plan_file_listing_is_the_first_read_to_recover_and_never_links_the_file() {
    for reopen in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let bytes = b"found by plan listing";
        let mut workspace = Workspace::open(&path).unwrap();
        let plan = workspace.create_plan("Launch").unwrap();
        let ticket = workspace.create_ticket("Member").unwrap();
        workspace
            .change_ticket(
                &ticket.reference,
                ticketd_core::TicketPatch {
                    plan_id: Some(Some(plan.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        let id = publish_interrupted_upload(&mut workspace, &path, "plan-1", "plan.txt", bytes);
        assert_eq!(observe_registration(&path, &id, "plan-1"), NOT_REGISTERED);
        if reopen {
            drop(workspace);
            workspace = Workspace::open(&path).unwrap();
        }

        assert!(workspace.plan_attachments(&plan.id).unwrap().is_empty());
        assert_eq!(
            observe_registration(&path, &id, "plan-1"),
            REGISTERED_UNLINKED
        );

        // A member Ticket link alone does not add it to the Plan's own Files.
        workspace
            .set_ticket_attachment(&ticket.reference, &id, true)
            .unwrap();
        assert!(workspace.plan_attachments(&plan.id).unwrap().is_empty());
        let earlier = workspace
            .import_attachment_bytes("later", "later.txt", b"later", |_, _| true)
            .unwrap();
        workspace
            .set_plan_attachment(&plan.id, &earlier.id, true)
            .unwrap();
        workspace.set_plan_attachment(&plan.id, &id, true).unwrap();
        let listed: Vec<_> = workspace
            .plan_attachments(&plan.id)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        // Registration order: the recovered upload was registered before "later".
        assert_eq!(
            listed,
            vec![id.clone(), earlier.id.clone()],
            "reopen={reopen}"
        );

        // Retry the original upload, reopen: same File, independent links, one registration.
        let retried = workspace
            .import_attachment_bytes("plan-1", "plan.txt", bytes, |_, _| true)
            .unwrap();
        assert_eq!(retried.id, id);
        drop(workspace);
        let workspace = Workspace::open(&path).unwrap();
        assert_eq!(workspace.plan_attachments(&plan.id).unwrap().len(), 2);
        assert_eq!(
            workspace
                .ticket_attachments(&ticket.reference)
                .unwrap()
                .len(),
            1
        );
        let registration = observe_registration(&path, &id, "plan-1");
        assert_eq!(
            registration,
            Registration {
                ticket_links: 1,
                plan_links: 1,
                ..REGISTERED_UNLINKED
            }
        );
    }
}

#[test]
fn discovery_uses_the_published_folder_name_verbatim_and_retries_after_repair() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let saved = workspace
        .import_attachment_bytes("saved", "first.txt", b"first", |_, _| true)
        .unwrap();
    let pending = publish_interrupted_upload(&mut workspace, &path, "pending", "next.txt", b"next");
    let root = attachments_root(&path);
    let simple = uuid::Uuid::parse_str(&pending)
        .unwrap()
        .simple()
        .to_string();
    std::fs::rename(root.join(&pending), root.join(&simple)).unwrap();

    // The UUID parses, but the manifest names the original hyphenated folder.
    let error = workspace.attachment_browse_counts(false).unwrap_err();
    assert!(matches!(error, ticketd_core::Error::DamagedUpload { id, .. } if id == simple));
    assert_eq!(
        observe_registration(&path, &pending, "pending"),
        NOT_REGISTERED
    );
    assert_eq!(
        std::fs::read(root.join(&simple).join("bytes/next.txt")).unwrap(),
        b"next"
    );
    assert_eq!(workspace.attachment(&saved.id).unwrap(), saved);

    std::fs::rename(root.join(&simple), root.join(&pending)).unwrap();
    assert_eq!(workspace.attachment_browse_counts(false).unwrap().all, 2);
    assert_eq!(
        observe_registration(&path, &pending, "pending"),
        REGISTERED_UNLINKED
    );
    let replay = workspace
        .import_attachment_bytes("pending", "next.txt", b"next", |_, _| true)
        .unwrap();
    assert_eq!(replay.id, pending);
    assert_eq!(workspace.attachment_browse_counts(false).unwrap().all, 2);
}

#[test]
fn discovery_keeps_bytes_on_invalid_manifest_and_never_registers_inside_a_read_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let plan = workspace.create_plan("Launch").unwrap();
    let good = publish_interrupted_upload(&mut workspace, &path, "good", "good.txt", b"good");

    // Inside a read snapshot both operations succeed read-only and register nothing.
    let query = ticketd_core::AttachmentQuery::default();
    let in_read = workspace.read(|w| {
        assert!(w.search_attachments(&query)?.is_empty());
        assert!(w.plan_attachments(&plan.id)?.is_empty());
        Ok(())
    });
    in_read.unwrap();
    assert_eq!(observe_registration(&path, &good, "good"), NOT_REGISTERED);
    // A later outer read still recovers it.
    assert_eq!(workspace.search_attachments(&query).unwrap().len(), 1);
    assert_eq!(
        observe_registration(&path, &good, "good"),
        REGISTERED_UNLINKED
    );

    // An invalid manifest reports an error and preserves its bytes and unrelated bytes.
    let broken = publish_interrupted_upload(
        &mut workspace,
        &path,
        "broken",
        "broken.txt",
        b"broken bytes",
    );
    let root = attachments_root(&path);
    std::fs::write(
        root.join(&broken).join(".ticketd-upload.json"),
        b"{not valid json",
    )
    .unwrap();
    assert!(workspace.search_attachments(&query).is_err());
    assert!(workspace.plan_attachments(&plan.id).is_err());
    assert_eq!(
        std::fs::read(root.join(&broken).join("bytes/broken.txt")).unwrap(),
        b"broken bytes"
    );
    assert_eq!(
        std::fs::read(root.join(&good).join("bytes/good.txt")).unwrap(),
        b"good"
    );
    assert_eq!(
        observe_registration(&path, &broken, "broken"),
        NOT_REGISTERED
    );
}

#[test]
fn saves_and_file_reads_do_not_wait_for_the_upload_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Before").unwrap();
    publish_interrupted_upload(&mut workspace, &path, "late", "late.txt", b"late");
    let lock = std::fs::File::options()
        .write(true)
        .open(attachments_root(&path).join(".uploads.lock"))
        .unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();
    // Holds the lock as a restore point does. A call that waits is let go in the end, and told.
    let (finish, finished) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let waited = finished.recv_timeout(std::time::Duration::from_secs(10));
        drop(lock);
        waited
    });

    workspace
        .write(
            Some("rename"),
            ticketd_core::WriteRequest::ChangeTicket {
                reference: ticket.reference,
                patch: ticketd_core::TicketPatch {
                    title: Some("During".into()),
                    ..Default::default()
                },
            },
        )
        .unwrap();
    let query = ticketd_core::AttachmentQuery::default();
    assert!(workspace.search_attachments(&query).unwrap().is_empty());
    let _ = finish.send(());
    assert_eq!(
        holder.join().unwrap(),
        Ok(()),
        "a save or a read waited for the upload lock"
    );
    // What was left unregistered meanwhile is not lost.
    assert_eq!(workspace.search_attachments(&query).unwrap().len(), 1);
}

#[allow(clippy::unwrap_used)] // Test observers fail the calling test.
fn observer(path: &std::path::Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

#[allow(clippy::unwrap_used)] // Test observers fail the calling test.
fn registered_count(path: &std::path::Path, id: &str) -> (i64, i64) {
    let db = observer(path);
    let files = db
        .query_row("SELECT COUNT(*) FROM attachments WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .unwrap();
    let outcomes = db
        .query_row("SELECT COUNT(*) FROM request_outcomes", [], |r| r.get(0))
        .unwrap();
    (files, outcomes)
}

#[allow(clippy::unwrap_used)] // Setup failures fail the calling test.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[allow(clippy::unwrap_used)] // Setup failures fail the calling test.
fn damage_manifest(root: &std::path::Path, id: &str, mismatch: bool) {
    let manifest = root.join(id).join(".ticketd-upload.json");
    if mismatch {
        let mut parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        parsed["attachment"]["id"] = serde_json::Value::String(uuid::Uuid::new_v4().to_string());
        std::fs::write(&manifest, serde_json::to_vec(&parsed).unwrap()).unwrap();
    } else {
        std::fs::write(&manifest, b"{not valid json").unwrap();
    }
}

#[test]
fn a_damaged_upload_error_names_the_upload_and_keeps_its_bytes() {
    for mismatch in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let broken = publish_interrupted_upload(
            &mut workspace,
            &path,
            "damaged-error",
            "broken.txt",
            b"keep these bytes",
        );
        let root = attachments_root(&path);
        damage_manifest(&root, &broken, mismatch);
        let manifest = root.join(&broken).join(".ticketd-upload.json");
        let manifest_before = std::fs::read(&manifest).unwrap();

        for error in [
            workspace.attachment_history(&broken).unwrap_err(),
            workspace.attachments(50, 0).unwrap_err(),
            workspace
                .read_after_attachment_discovery(|w| w.attachment_browse_counts(false))
                .unwrap_err(),
        ] {
            assert!(
                matches!(&error, ticketd_core::Error::DamagedUpload { id, .. } if *id == broken),
                "{error:?}"
            );
            assert_eq!(error.kind().code(), "damaged_upload");
            assert_eq!(error.bridge_code(), "damaged_upload");
            let message = error.to_string();
            assert!(message.contains(&broken), "{message}");
            assert!(message.contains("files were kept"), "{message}");
            assert!(message.contains("repair or remove"), "{message}");
        }
        assert_eq!(registered_count(&path, &broken).0, 0);
        assert_eq!(std::fs::read(&manifest).unwrap(), manifest_before);
        assert_eq!(
            std::fs::read(root.join(&broken).join("bytes/broken.txt")).unwrap(),
            b"keep these bytes"
        );
    }
}

#[test]
fn known_file_reads_ignore_an_unrelated_damaged_upload() {
    use sha2::{Digest, Sha256};
    for mismatch in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let recorded = workspace
            .import_attachment_bytes("recorded", "recorded.txt", b"saved bytes", |_, _| true)
            .unwrap();
        let kept = workspace
            .keep_attachment_version(&recorded.id, None, "Baseline", None, None)
            .unwrap();
        let healthy = publish_interrupted_upload(
            &mut workspace,
            &path,
            "healthy-pending",
            "healthy.txt",
            b"healthy pending",
        );
        // A second interrupted publish would first recover the healthy one, so clone its
        // directory under a new ID to stage the damaged upload.
        let root = attachments_root(&path);
        let broken = uuid::Uuid::new_v4().to_string();
        copy_dir(&root.join(&healthy), &root.join(&broken));
        let manifest = root.join(&broken).join(".ticketd-upload.json");
        let mut parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        parsed["attachment"]["id"] = broken.clone().into();
        parsed["attachment"]["locator"] = format!("{broken}/bytes/healthy.txt").into();
        std::fs::write(&manifest, serde_json::to_vec(&parsed).unwrap()).unwrap();
        std::fs::write(root.join(&broken).join("bytes/healthy.txt"), b"keep me").unwrap();
        damage_manifest(&root, &broken, mismatch);

        // Registered: no scan, so the damage is not reached through any entry point.
        assert_eq!(workspace.attachment(&recorded.id).unwrap(), recorded);
        assert_eq!(workspace.attachment_history(&recorded.id).unwrap().len(), 2);
        let revision = workspace
            .attachment_revision_path(&recorded.id, &kept.id)
            .unwrap();
        assert_eq!(std::fs::read(revision).unwrap(), b"saved bytes");

        // Unregistered but healthy: only its own directory is recovered.
        let history = workspace.attachment_history(&healthy).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(registered_count(&path, &healthy).0, 1);
        assert_eq!(registered_count(&path, &broken).0, 0);
        assert_eq!(
            Sha256::digest(
                std::fs::read(
                    workspace
                        .attachment_revision_path(&healthy, &healthy)
                        .unwrap()
                )
                .unwrap()
            )[..],
            Sha256::digest(b"healthy pending")[..]
        );

        // The damaged one reports an error through every known-ID entry and keeps its bytes.
        assert!(workspace.attachment(&broken).is_err());
        assert!(workspace.attachment_history(&broken).is_err());
        assert!(
            workspace
                .attachment_revision_path(&broken, &broken)
                .is_err()
        );
        assert_eq!(registered_count(&path, &broken).0, 0);
        assert_eq!(
            std::fs::read(root.join(&broken).join("bytes/healthy.txt")).unwrap(),
            b"keep me"
        );
    }
}

#[test]
fn each_first_known_file_read_recovers_exactly_one_registration() {
    use sha2::{Digest, Sha256};
    for first in ["history", "revision", "attachment"] {
        for reopen in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("workspace.sqlite3");
            let bytes = b"interrupted before registration";
            let mut workspace = Workspace::open(&path).unwrap();
            let id =
                publish_interrupted_upload(&mut workspace, &path, "first-read", "a.bin", bytes);
            assert_eq!(registered_count(&path, &id), (0, 0));
            if reopen {
                drop(workspace);
                workspace = Workspace::open(&path).unwrap();
                assert_eq!(registered_count(&path, &id), (0, 0));
            }
            match first {
                "history" => {
                    let history = workspace.attachment_history(&id).unwrap();
                    assert_eq!(history.len(), 1);
                    assert_eq!(history[0].id, id);
                    assert_eq!(history[0].size_bytes, bytes.len() as u64);
                }
                "revision" => {
                    let revision = workspace.attachment_revision_path(&id, &id).unwrap();
                    assert_eq!(
                        Sha256::digest(std::fs::read(revision).unwrap())[..],
                        Sha256::digest(bytes)[..]
                    );
                }
                _ => assert_eq!(workspace.attachment(&id).unwrap().id, id),
            }
            assert_eq!(registered_count(&path, &id), (1, 1), "{first} {reopen}");

            let retried = workspace
                .import_attachment_bytes("first-read", "a.bin", bytes, |_, _| true)
                .unwrap();
            assert_eq!(retried.id, id);
            assert_eq!(registered_count(&path, &id), (1, 1));
            assert_eq!(workspace.attachment_history(&id).unwrap().len(), 1);

            // The same File survives a restart and a backup restore.
            drop(workspace);
            let mut workspace = Workspace::open(&path).unwrap();
            assert_eq!(
                workspace.attachment(&id).unwrap().size_bytes,
                Some(bytes.len() as u64)
            );
            let backup = dir.path().join("backup.sqlite3");
            workspace.backup(&backup).unwrap();
            drop(workspace);
            let target = dir.path().join("restored.sqlite3");
            Workspace::restore(&target, &backup).unwrap();
            let restored = Workspace::open(&target).unwrap();
            let output = dir.path().join("out.bin");
            restored.export_attachment(&id, &output).unwrap();
            assert_eq!(std::fs::read(output).unwrap(), bytes);
        }
    }
}

#[test]
fn nested_read_never_locks_or_writes_for_an_unregistered_file() {
    use fs2::FileExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let recorded = workspace
        .import_attachment_bytes("recorded", "recorded.txt", b"recorded", |_, _| true)
        .unwrap();
    let pending = publish_interrupted_upload(&mut workspace, &path, "pending", "p.txt", b"pending");
    let root = attachments_root(&path);

    // Another handle owns the upload lock; a nested read that tried to take it would hang.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".uploads.lock"))
        .unwrap();
    held.lock_exclusive().unwrap();

    let (sender, receiver) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let recorded_ok = workspace
            .read(|w| {
                Ok((
                    w.attachment(&recorded.id)?.id,
                    w.attachment_history(&recorded.id)?.len(),
                ))
            })
            .is_ok();
        let errors = [
            workspace
                .read(|w| w.attachment_history(&pending))
                .unwrap_err(),
            workspace.read(|w| w.attachment(&pending)).unwrap_err(),
            workspace
                .read(|w| w.attachment_revision_path(&pending, &pending).map(|_| ()))
                .unwrap_err(),
        ]
        .map(|error| error.to_string());
        sender.send((recorded_ok, errors)).unwrap();
        (workspace, pending)
    });
    let (recorded_ok, errors) = receiver
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("a nested read must not wait for the upload lock");
    assert!(recorded_ok);
    for error in errors {
        assert!(error.contains("readonly snapshot"), "{error}");
    }
    held.unlock().unwrap();
    let (workspace, pending) = worker.join().unwrap();

    // Nothing was written: a separate connection sees no registration or request outcome.
    assert_eq!(registered_count(&path, &pending), (0, 1));
    // A later outer read recovers it.
    assert_eq!(workspace.attachment_history(&pending).unwrap().len(), 1);
    assert_eq!(registered_count(&path, &pending), (1, 2));
}

#[test]
fn saved_ticket_files_return_before_an_unrelated_copy_resumes() {
    use std::{sync::mpsc, thread, time::Duration};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let empty = workspace.create_ticket("Empty Ticket").unwrap();
    let linked = workspace.create_ticket("Ticket with saved links").unwrap();
    let first = workspace
        .import_attachment_bytes("first", "first.txt", b"first", |_, _| true)
        .unwrap();
    let second = workspace
        .import_attachment_bytes("second", "second.txt", b"second", |_, _| true)
        .unwrap();
    workspace
        .set_ticket_attachment(&linked.reference, &second.id, true)
        .unwrap();
    workspace
        .set_ticket_attachment(&linked.reference, &first.id, true)
        .unwrap();
    workspace
        .set_attachment_tag(&first.id, "saved", true)
        .unwrap();

    let timeout = Duration::from_secs(10);
    for complete in [false, true] {
        let mut uploader = Workspace::open(&path).unwrap();
        let (paused_tx, paused_rx) = mpsc::channel();
        let (files_tx, files_rx) = mpsc::channel();
        let result = thread::scope(|scope| {
            let (resume_tx, resume_rx) = mpsc::channel();
            let upload = scope.spawn(move || {
                let upload_bytes = vec![b'x'; 65_537];
                let mut paused = false;
                uploader.import_attachment_bytes(
                    "unrelated",
                    "unrelated.txt",
                    &upload_bytes,
                    |copied, _| {
                        if copied > 0 && !paused {
                            paused = true;
                            paused_tx.send(()).unwrap();
                            return resume_rx.recv().unwrap_or(false);
                        }
                        true
                    },
                )
            });
            paused_rx
                .recv_timeout(timeout)
                .expect("copy reached the barrier");
            let reader = &mut workspace;
            let empty_ref = &empty.reference;
            let linked_ref = &linked.reference;
            scope.spawn(move || {
                let _ = files_tx.send((
                    reader.ticket_files(empty_ref),
                    reader.ticket_files(linked_ref),
                ));
            });
            let before_resume = files_rx.recv_timeout(timeout);
            resume_tx.send(complete).unwrap();
            let uploaded = upload.join().unwrap();
            let (empty_files, saved_files) =
                before_resume.expect("saved Ticket files must return before the copy is released");
            assert!(empty_files.unwrap().is_empty());
            assert_eq!(
                saved_files
                    .unwrap()
                    .into_iter()
                    .map(|file| file.attachment)
                    .collect::<Vec<_>>(),
                [first.clone(), second.clone()]
            );
            uploaded
        });
        assert_eq!(
            workspace.ticket_attachments(&linked.reference).unwrap(),
            [first.clone(), second.clone()]
        );
        assert_eq!(workspace.attachment_tags(&first.id).unwrap(), ["saved"]);
        if complete {
            let uploaded = result.unwrap();
            workspace
                .set_ticket_attachment(&linked.reference, &uploaded.id, true)
                .unwrap();
            assert_eq!(
                workspace.ticket_attachments(&linked.reference).unwrap(),
                [first.clone(), second.clone(), uploaded]
            );
        } else {
            assert!(result.unwrap_err().to_string().contains("canceled"));
        }
    }
}

#[test]
fn ticket_files_leave_interrupted_imports_for_library_and_direct_plan_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Saved links").unwrap();
    let plan = workspace.create_plan("Saved direct Plan files").unwrap();
    let saved = workspace
        .import_attachment_bytes("saved", "saved.txt", b"saved", |_, _| true)
        .unwrap();
    workspace
        .set_plan_attachment(&plan.id, &saved.id, true)
        .unwrap();

    let bytes = b"published before registration";
    let library_id =
        publish_interrupted_upload(&mut workspace, &path, "library", "library.txt", bytes);
    assert!(
        workspace
            .ticket_files(&ticket.reference)
            .unwrap()
            .is_empty()
    );
    assert!(
        workspace
            .attachment_availability(std::slice::from_ref(&library_id))
            .unwrap()
            .is_empty()
    );
    let library_read = workspace.attachments(50, 0).unwrap();
    assert_eq!(library_read.len(), 2);
    assert_eq!(library_read[0].id, library_id);
    assert_eq!(workspace.attachments(50, 0).unwrap(), library_read);
    let retried = workspace
        .import_attachment_bytes("library", "library.txt", bytes, |_, _| true)
        .unwrap();
    assert_eq!(retried, library_read[0]);
    assert_eq!(workspace.attachment_history(&library_id).unwrap().len(), 1);
    assert!(
        workspace
            .ticket_files(&ticket.reference)
            .unwrap()
            .is_empty()
    );

    let plan_id = publish_interrupted_upload(&mut workspace, &path, "plan", "plan.txt", bytes);
    assert!(
        workspace
            .attachment_availability(std::slice::from_ref(&plan_id))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace.plan_attachments(&plan.id).unwrap(),
        std::slice::from_ref(&saved)
    );
    assert_eq!(
        workspace.attachment_availability(&[plan_id]).unwrap().len(),
        1
    );
    assert!(
        workspace
            .ticket_files(&ticket.reference)
            .unwrap()
            .is_empty()
    );
}
