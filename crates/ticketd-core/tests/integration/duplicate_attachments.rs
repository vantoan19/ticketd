use ticketd_core::{Attachment, Workspace};

#[allow(clippy::expect_used)] // Fixture setup must fail the test when an attachment cannot be created.
fn file(workspace: &mut Workspace, display: &str, filename: &str, bytes: &[u8]) -> Attachment {
    let request = uuid::Uuid::new_v4().to_string();
    let attachment = workspace
        .import_attachment_bytes(&request, filename, bytes, |_, _| true)
        .expect("import duplicate fixture");
    workspace
        .rename_attachment(&attachment.id, display)
        .expect("name duplicate fixture")
}

#[test]
fn duplicate_suggestions_use_original_names_and_a_shared_ticket_or_plan() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("API rate limits").unwrap();
    let member = workspace.create_ticket("Plan member").unwrap();
    let outside = workspace.create_ticket("Other work").unwrap();
    workspace
        .set_plan(&member.reference, Some(&plan.id), None)
        .unwrap();
    let direct = file(
        &mut workspace,
        "Released artwork",
        "Retry banner.png",
        b"plan bytes",
    );
    let candidate = file(
        &mut workspace,
        "Earlier draft",
        "Retry banner (v23).PNG",
        b"member bytes",
    );
    let unrelated = file(
        &mut workspace,
        "Retry banner.png",
        "Retry banner.png",
        b"other scope",
    );
    let misleading = file(
        &mut workspace,
        "Retry banner.png",
        "Retry banner dark.png",
        b"other filename",
    );
    let other_format = file(
        &mut workspace,
        "Retry banner.png",
        "Retry banner (v3).jpg",
        b"other format",
    );
    let markdown_only = file(
        &mut workspace,
        "Retry banner.png",
        "Retry banner (v4).png",
        b"embedded only",
    );
    workspace
        .set_plan_attachment(&plan.id, &direct.id, true)
        .unwrap();
    for attachment in [&candidate, &misleading, &other_format] {
        workspace
            .set_ticket_attachment(&member.reference, &attachment.id, true)
            .unwrap();
    }
    workspace
        .set_ticket_attachment(&outside.reference, &unrelated.id, true)
        .unwrap();
    let uri = workspace.attachment_uri(&markdown_only.id).unwrap();
    workspace
        .add_activity(&member.reference, &format!("[Earlier]({uri})"), None)
        .unwrap();
    for attachment in [&unrelated, &misleading, &markdown_only] {
        workspace
            .set_attachment_tag(&attachment.id, "superseded", true)
            .unwrap();
    }

    let groups = workspace.duplicate_attachment_groups().unwrap();
    assert_eq!(groups.len(), 1);
    let group = &groups[0];
    assert_eq!(group.filename, "Retry banner.PNG");
    assert_eq!(group.ticket_count, 1);
    assert_eq!(group.plan_count, 1);
    assert_eq!(group.files.len(), 2);
    assert_eq!(group.files[0].attachment.id, candidate.id);
    assert_eq!(group.files[0].owner_label, member.reference);
    assert_eq!(group.files[1].attachment.id, direct.id);
    assert_eq!(group.files[1].owner_label, "API rate limits");

    let relocated = workspace.create_ticket("New member owner").unwrap();
    workspace
        .set_plan(&relocated.reference, Some(&plan.id), None)
        .unwrap();
    workspace
        .set_ticket_attachment(&member.reference, &candidate.id, false)
        .unwrap();
    workspace
        .set_ticket_attachment(&relocated.reference, &candidate.id, true)
        .unwrap();
    let changed = workspace.duplicate_attachment_groups().unwrap().remove(0);
    assert_eq!(changed.key, group.key);
    assert_eq!(changed.files[0].owner_label, relocated.reference);
    let request = uuid::Uuid::new_v4().to_string();
    assert!(
        workspace
            .merge_duplicate_attachment_group(&group.snapshot, &direct.id, &request)
            .is_err()
    );
    assert_ne!(changed.snapshot, group.snapshot);
}

#[test]
fn group_confirmation_rejects_stale_members_then_preserves_old_links_and_replays() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Banner review").unwrap();
    let target = file(&mut workspace, "Current", "banner.png", b"target current");
    let older = file(
        &mut workspace,
        "First review",
        "banner (v1).png",
        b"old pinned bytes",
    );
    let newest = file(
        &mut workspace,
        "Second review",
        "banner (v2).png",
        b"second review bytes",
    );
    for attachment in [&target, &older, &newest] {
        workspace
            .set_ticket_attachment(&ticket.reference, &attachment.id, true)
            .unwrap();
    }
    workspace
        .set_attachment_tag(&target.id, "approved", true)
        .unwrap();
    workspace
        .set_attachment_tag(&older.id, "review", true)
        .unwrap();
    let older_uri = workspace.attachment_uri(&older.id).unwrap();
    let newest_uri = workspace.attachment_uri(&newest.id).unwrap();
    let pin = workspace
        .keep_attachment_version(&older.id, None, "Review pin", None, None)
        .unwrap();
    let older_pin = workspace
        .attachment_version_uri(&older.id, &pin.id)
        .unwrap();
    let activity = workspace
        .add_activity(
            &ticket.reference,
            &format!("[First]({older_uri}) · [Review pin]({older_pin}) · [Second]({newest_uri})"),
            None,
        )
        .unwrap();
    let initial = workspace.duplicate_attachment_groups().unwrap().remove(0);
    let request = uuid::Uuid::new_v4().to_string();
    let replace = directory.path().join("banner (v1).png");
    std::fs::write(&replace, b"latest earlier bytes").unwrap();
    workspace
        .update_attachment_content(&older.id, &replace, None)
        .unwrap();
    assert!(
        workspace
            .merge_duplicate_attachment_group(&initial.snapshot, &target.id, &request)
            .is_err()
    );
    assert_eq!(workspace.attachment_history(&target.id).unwrap().len(), 1);
    assert_eq!(workspace.attachment_tags(&older.id).unwrap(), ["review"]);

    let after_replace = workspace.duplicate_attachment_groups().unwrap().remove(0);
    workspace
        .set_ticket_attachment(&ticket.reference, &newest.id, false)
        .unwrap();
    assert!(
        workspace
            .merge_duplicate_attachment_group(&after_replace.snapshot, &target.id, &request)
            .is_err()
    );
    assert_eq!(workspace.attachment_history(&target.id).unwrap().len(), 1);
    workspace
        .set_ticket_attachment(&ticket.reference, &newest.id, true)
        .unwrap();

    let fresh = workspace.duplicate_attachment_groups().unwrap().remove(0);
    assert_eq!(fresh.key, initial.key);
    assert_ne!(fresh.snapshot, initial.snapshot);
    let result = workspace
        .merge_duplicate_attachment_group(&fresh.snapshot, &target.id, &request)
        .unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(
        workspace
            .merge_duplicate_attachment_group(&fresh.snapshot, &target.id, &request)
            .unwrap(),
        result
    );
    assert!(
        workspace
            .merge_duplicate_attachment_group(&fresh.snapshot, &older.id, &request)
            .is_err()
    );
    assert!(workspace.duplicate_attachment_groups().unwrap().is_empty());
    assert_eq!(
        workspace
            .ticket_attachments(&ticket.reference)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(workspace.attachment_tags(&target.id).unwrap(), ["approved"]);
    let read = |uri: &str| std::fs::read(workspace.attachment_open_path(uri).unwrap()).unwrap();
    assert_eq!(read(&target.id), b"target current");
    assert_eq!(read(&older_uri), b"latest earlier bytes");
    assert_eq!(read(&older_pin), b"old pinned bytes");
    assert_eq!(read(&newest_uri), b"second review bytes");
    assert!(
        workspace
            .embedded_attachment_uris(&activity.id)
            .unwrap()
            .contains(&older_uri)
    );
    let kept = workspace.attachment_history(&target.id).unwrap();
    assert!(kept.iter().any(|entry| {
        entry
            .merged_source
            .as_ref()
            .is_some_and(|source| source.id == older.id && source.tags == ["review"])
    }));

    let kept_pins: Vec<_> = result
        .iter()
        .map(|merge| {
            let pin = workspace
                .attachment_version_uri(&target.id, &merge.revision_id)
                .unwrap();
            let bytes = read(&pin);
            (pin, bytes)
        })
        .collect();
    for merge in &result {
        workspace.undo_attachment_merge(merge).unwrap();
    }
    assert_eq!(
        workspace
            .merge_duplicate_attachment_group(&fresh.snapshot, &target.id, &request)
            .unwrap(),
        result
    );
    let after_undo = workspace.duplicate_attachment_groups().unwrap().remove(0);
    let new_request = uuid::Uuid::new_v4().to_string();
    let remerged = workspace
        .merge_duplicate_attachment_group(&after_undo.snapshot, &target.id, &new_request)
        .unwrap();
    assert!(
        remerged
            .iter()
            .all(|new| result.iter().all(|old| old.revision_id != new.revision_id))
    );
    for (pin, bytes) in kept_pins {
        assert_eq!(
            std::fs::read(workspace.attachment_open_path(&pin).unwrap()).unwrap(),
            bytes
        );
    }
}

#[test]
fn duplicate_groups_do_not_bridge_plans_and_a_late_failure_rolls_back_the_group() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let left = workspace.create_plan("Left").unwrap();
    let right = workspace.create_plan("Right").unwrap();
    let fail = file(
        &mut workspace,
        "Left older",
        "banner (v2).png",
        b"left older",
    );
    let first = file(
        &mut workspace,
        "Left newer",
        "banner (v3).png",
        b"left newer",
    );
    let shared = file(&mut workspace, "Shared", "banner.png", b"shared");
    let unrelated = file(&mut workspace, "Right", "banner (v4).png", b"right");
    for attachment in [&fail, &first, &shared] {
        workspace
            .set_plan_attachment(&left.id, &attachment.id, true)
            .unwrap();
    }
    for attachment in [&shared, &unrelated] {
        workspace
            .set_plan_attachment(&right.id, &attachment.id, true)
            .unwrap();
    }
    let groups = workspace.duplicate_attachment_groups().unwrap();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|group| {
        !group
            .files
            .iter()
            .any(|item| item.attachment.id == unrelated.id)
            || group
                .files
                .iter()
                .all(|item| item.attachment.id != first.id)
    }));
    let group = groups.iter().find(|group| group.files.len() == 3).unwrap();
    assert_eq!(group.files.last().unwrap().attachment.id, fail.id);

    // Fail the later merge after the earlier merge has published payloads.
    let fault = rusqlite::Connection::open(&db).unwrap();
    fault
        .execute_batch(&format!(
            "CREATE TRIGGER fail_later_merge BEFORE INSERT ON attachment_merges
         WHEN new.source_id = '{}' BEGIN SELECT RAISE(ABORT, 'test late failure'); END;",
            fail.id
        ))
        .unwrap();
    let folder = directory.path().join("workspace.sqlite3.attachments");
    let names = || -> std::collections::BTreeSet<_> {
        std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect()
    };
    let before = names();
    let request = uuid::Uuid::new_v4().to_string();
    let error = workspace
        .merge_duplicate_attachment_group(&group.snapshot, &shared.id, &request)
        .unwrap_err();
    assert!(error.to_string().contains("test late failure"));
    assert_eq!(names(), before);
    assert_eq!(workspace.attachment_history(&shared.id).unwrap().len(), 1);
    assert!(
        workspace
            .duplicate_attachment_groups()
            .unwrap()
            .iter()
            .any(|current| current.snapshot == group.snapshot)
    );

    fault
        .execute_batch("DROP TRIGGER fail_later_merge")
        .unwrap();
    assert_eq!(
        workspace
            .merge_duplicate_attachment_group(&group.snapshot, &shared.id, &request)
            .unwrap()
            .len(),
        2
    );
    let remaining = workspace.duplicate_attachment_groups().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].files.len(), 2);
}

#[test]
fn duplicate_review_refuses_to_merge_into_an_unavailable_target() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let ticket = workspace.create_ticket("Review").unwrap();
    let source = file(&mut workspace, "Previous", "banner (v2).png", b"earlier");
    let target = file(&mut workspace, "Current", "banner.png", b"current");
    for attachment in [&source, &target] {
        workspace
            .set_ticket_attachment(&ticket.reference, &attachment.id, true)
            .unwrap();
    }
    let metadata = rusqlite::Connection::open(&db).unwrap();
    metadata
        .execute(
            "UPDATE attachments SET locator=?2 WHERE id=?1",
            rusqlite::params![target.id, "invalid-locator"],
        )
        .unwrap();

    let group = workspace.duplicate_attachment_groups().unwrap().remove(0);
    let requested = group
        .files
        .iter()
        .find(|file| file.attachment.id == target.id)
        .unwrap();
    assert!(!requested.available);
    let request = uuid::Uuid::new_v4().to_string();
    assert!(
        workspace
            .merge_duplicate_attachment_group(&group.snapshot, &target.id, &request)
            .is_err()
    );
    assert_eq!(
        workspace
            .ticket_attachments(&ticket.reference)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(workspace.attachment_history(&target.id).unwrap().len(), 1);
    let source_bytes = std::fs::read(workspace.attachment_open_path(&source.id).unwrap()).unwrap();
    assert_eq!(source_bytes, b"earlier");
}
