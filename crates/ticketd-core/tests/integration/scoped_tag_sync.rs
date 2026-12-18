//! Collection-specific group choices across Workspaces.
#![allow(clippy::unwrap_used)]

use ticketd_core::{
    Error, SyncKind, SyncValue, TagCollection, TicketTagMove, TicketTagMoveDestination, Workspace,
    WriteRequest,
    sync::{SyncChoice, SyncResolution},
};

use crate::support::sync_desks;
use crate::support::sync_desks::Devices;

use crate::support::old_workspace;

fn scope(workspace: &mut Workspace, group: &str, collections: &[TagCollection]) {
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.to_owned(),
            scope: collections.iter().copied().collect(),
        },
        tags: Vec::new(),
    };
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    assert!(preview.conflicts.is_empty());
    workspace
        .write(
            Some(&uuid::Uuid::new_v4().to_string()),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
}

#[test]
fn document_group_clear_and_replacement_require_review_while_independent_tags_combine() {
    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let group = studio
        .create_ticket_tag_group("Phase", &["idea".into(), "started".into()])
        .unwrap();
    let other = studio
        .create_ticket_tag_group("State", &["kept".into()])
        .unwrap();
    for group in [&group, &other] {
        scope(
            studio,
            &group.id,
            &[TagCollection::Tickets, TagCollection::Documents],
        );
    }
    let document = studio
        .create_document(Some("Reference"), "Shared body")
        .unwrap();
    studio.set_document_tag(&document.id, "idea", true).unwrap();
    devices.sync(0);
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    assert_eq!(
        laptop.ticket_tag_vocabulary().unwrap().groups[0].scope,
        [TagCollection::Tickets, TagCollection::Documents]
            .into_iter()
            .collect()
    );
    assert_eq!(laptop.document_tags(&document.id).unwrap(), ["idea"]);
    laptop
        .set_document_tag(&document.id, "idea", false)
        .unwrap();
    laptop
        .set_document_tag(&document.id, "laptop", true)
        .unwrap();
    let studio = &mut devices.workspaces[0];
    studio
        .set_document_tag(&document.id, "started", true)
        .unwrap();
    studio
        .set_document_tag(&document.id, "studio", true)
        .unwrap();
    studio.set_document_tag(&document.id, "kept", true).unwrap();
    devices.sync(0);
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    let conflict = laptop
        .sync_conflict(SyncKind::Document, &document.id)
        .unwrap();
    assert_eq!(conflict.fields.len(), 1);
    let field = &conflict.fields[0];
    assert_eq!(field.field, format!("tag_group_{}", group.id));
    assert_eq!(field.local, None);
    assert_eq!(field.remote, Some(SyncValue::Text("started".into())));
    assert_eq!(
        laptop.document_tags(&document.id).unwrap(),
        ["kept", "laptop", "studio"]
    );
    let resolve = SyncResolution {
        field: field.field.clone(),
        detected_at: field.detected_at.clone(),
        choice: SyncChoice::Remote,
    };
    laptop
        .resolve_sync_conflict(
            SyncKind::Document,
            &document.id,
            std::slice::from_ref(&resolve),
        )
        .unwrap();
    assert!(matches!(
        laptop.resolve_sync_conflict(SyncKind::Document, &document.id, &[resolve]),
        Err(Error::SyncReviewChanged)
    ));
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.document_tags(&document.id).unwrap(),
            ["kept", "laptop", "started", "studio"]
        );
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
    assert_eq!(devices.sync(1).uploaded, 0);
}

#[test]
fn a_file_choice_made_before_its_waiting_tags_apply_requires_review() {
    use ticketd_core::sync::{
        AttachmentDownload, SyncRecovery,
        remote::{RemoteError, RemoteKey, RemoteKind, RemoteOp},
    };

    let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop"]);
    devices.workspaces[1]
        .set_sync_settings("Laptop", 60, AttachmentDownload::OnOpen)
        .unwrap();
    let studio = &mut devices.workspaces[0];
    let group = studio
        .create_ticket_tag_group("Phase", &["idea".into(), "started".into()])
        .unwrap();
    scope(studio, &group.id, &[TagCollection::Files]);
    let file = studio
        .import_attachment_bytes("file", "Notes.txt", b"file bytes", |_, _| true)
        .unwrap();
    studio.set_attachment_tag(&file.id, "idea", true).unwrap();
    studio.set_attachment_tag(&file.id, "shared", true).unwrap();
    let unrelated = studio.create_document(None, "Unrelated").unwrap();
    devices.sync(0);
    devices.remote.omit_from_next_listing(&[
        RemoteKey::new(RemoteKind::Devices, "attachments"),
        RemoteKey::new(RemoteKind::Document, &unrelated.id),
    ]);
    devices.sync(1);
    assert!(devices.workspaces[1].attachment_tags(&file.id).is_err());

    // The manifest is the first download. The unrelated Document fails
    // before the engine can retry the sidecar that waited for the manifest.
    devices
        .remote
        .fail(RemoteOp::Download, 2, RemoteError::Offline);
    assert_eq!(
        devices.try_sync(1).status.recovery,
        Some(SyncRecovery::Offline)
    );
    let laptop = &mut devices.workspaces[1];
    assert!(laptop.attachment_tags(&file.id).unwrap().is_empty());
    laptop
        .set_attachment_tag(&file.id, "started", true)
        .unwrap();
    devices.workspaces[1] = devices.desks.launched_again("Laptop");

    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    assert_eq!(
        laptop.attachment_tags(&file.id).unwrap(),
        ["shared", "started"]
    );
    let conflict = laptop
        .sync_conflict(SyncKind::AttachmentTags, &file.id)
        .unwrap();
    assert_eq!(conflict.fields.len(), 1);
    let field = &conflict.fields[0];
    assert_eq!(field.field, format!("tag_group_{}", group.id));
    assert_eq!(field.base, None);
    assert_eq!(field.local, Some(SyncValue::Text("started".into())));
    assert_eq!(field.remote, Some(SyncValue::Text("idea".into())));
    laptop
        .resolve_sync_conflict(
            SyncKind::AttachmentTags,
            &file.id,
            &[SyncResolution {
                field: field.field.clone(),
                detected_at: field.detected_at.clone(),
                choice: SyncChoice::Remote,
            }],
        )
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.attachment_tags(&file.id).unwrap(),
            ["idea", "shared"]
        );
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
}

#[test]
fn managed_file_choices_recover_a_write_displaced_by_drive() {
    managed_file_choices_arrive_before_identity_and_bytes(false);
}

#[test]
fn managed_file_choices_retry_a_refused_conditional_write() {
    managed_file_choices_arrive_before_identity_and_bytes(true);
}

fn managed_file_choices_arrive_before_identity_and_bytes(conditional_writes: bool) {
    use std::io::Cursor;
    use ticketd_core::sync::{
        AttachmentAvailabilityState, AttachmentDownload,
        remote::{RemoteCapabilities, RemoteKey, RemoteKind, RemoteStorage},
    };

    let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop"]);
    devices.workspaces[1]
        .set_sync_settings("Laptop", 60, AttachmentDownload::OnOpen)
        .unwrap();
    let studio = &mut devices.workspaces[0];
    let group = studio
        .create_ticket_tag_group("Phase", &["idea".into(), "started".into(), "done".into()])
        .unwrap();
    scope(studio, &group.id, &[TagCollection::Files]);
    let file = studio
        .import_attachment_bytes("file", "Notes.txt", b"file bytes", |_, _| true)
        .unwrap();
    studio.set_attachment_tag(&file.id, "idea", true).unwrap();
    devices.sync(0);
    let sidecar = RemoteKey::new(RemoteKind::AttachmentTags, &file.id);
    assert!(devices.versions().contains_key(&sidecar));
    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    devices.remote.omit_from_next_listing(&[
        RemoteKey::new(RemoteKind::Devices, "attachments"),
        layout.clone(),
    ]);
    devices.sync(1);
    assert!(devices.workspaces[1].attachment_tags(&file.id).is_err());
    devices.workspaces[1] = devices.desks.launched_again("Laptop");
    devices
        .remote
        .omit_from_next_listing(std::slice::from_ref(&layout));
    devices.sync(1);
    assert_eq!(
        devices.workspaces[1].attachment_tags(&file.id).unwrap(),
        ["idea"]
    );
    assert!(
        devices.workspaces[1]
            .ticket_tag_vocabulary()
            .unwrap()
            .groups
            .is_empty()
    );
    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    assert_eq!(laptop.attachment_tags(&file.id).unwrap(), ["idea"]);
    assert_eq!(
        laptop
            .attachment_availability(std::slice::from_ref(&file.id))
            .unwrap()[0]
            .state,
        AttachmentAvailabilityState::NotDownloaded
    );

    laptop
        .set_attachment_tag(&file.id, "started", true)
        .unwrap();
    laptop
        .set_attachment_tag(&file.id, "personal", true)
        .unwrap();
    devices.workspaces[0]
        .set_attachment_tag(&file.id, "done", true)
        .unwrap();
    let during_upload = devices.workspaces[0]
        .export_sync_record(SyncKind::AttachmentTags, &file.id)
        .unwrap()
        .to_markdown();
    if conditional_writes {
        devices.remote.set_capabilities(RemoteCapabilities {
            conditional_writes: true,
            keeps_revisions: true,
        });
        let (expected, _) = devices.desks.file(&sidecar);
        let status = devices.workspaces[1]
            .sync_now_with_upload_progress(&devices.remote, &mut |progress| {
                if progress.is_some_and(|progress| progress.done == 0) {
                    devices
                        .remote
                        .write(
                            &devices.folder,
                            &sidecar,
                            "Attachment tags.md",
                            Some(&expected),
                            &mut Cursor::new(during_upload.as_bytes()),
                        )
                        .unwrap();
                }
            })
            .unwrap();
        assert_eq!(status.recovery, None);
        assert_eq!(status.pending_total, 1);
    } else {
        devices
            .remote
            .write_unseen_before_next_update(&sidecar, during_upload.as_bytes());
        devices.sync(1);
    }
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    let conflict = laptop
        .sync_conflicts()
        .unwrap()
        .into_iter()
        .find(|conflict| conflict.id == file.id)
        .unwrap();
    assert_eq!(conflict.title, "Notes.txt");
    assert_eq!(conflict.fields.len(), 1);
    let field = &conflict.fields[0];
    assert_eq!(field.local, Some(SyncValue::Text("started".into())));
    assert_eq!(field.remote, Some(SyncValue::Text("done".into())));
    laptop
        .resolve_sync_conflict(
            conflict.kind,
            &file.id,
            &[SyncResolution {
                field: field.field.clone(),
                detected_at: field.detected_at.clone(),
                choice: SyncChoice::Remote,
            }],
        )
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.attachment_tags(&file.id).unwrap(),
            ["done", "personal"]
        );
    }
    assert_eq!(
        devices.workspaces[1]
            .attachment_availability(std::slice::from_ref(&file.id))
            .unwrap()[0]
            .state,
        AttachmentAvailabilityState::NotDownloaded
    );
    assert_eq!(devices.sync(1).uploaded, 0);
}

#[test]
fn losing_ticket_scope_protects_affected_records_and_keeps_unaffected_tickets_at_format_seven() {
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let phase = studio
        .create_ticket_tag_group("Phase", &["ideation".into(), "started".into()])
        .unwrap();
    studio
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let affected = studio.create_ticket("Affected ticket").unwrap();
    let unaffected = studio.create_ticket("Unchanged ticket").unwrap();
    studio.add_tag(&affected.reference, "ideation").unwrap();
    studio.add_tag(&unaffected.reference, "bug").unwrap();
    devices.sync(0);
    devices.sync(1);
    let format = |devices: &Devices, id: &str, format| {
        let (_, bytes) = devices.desks.file(&RemoteKey::new(RemoteKind::Ticket, id));
        assert!(
            std::str::from_utf8(&bytes)
                .unwrap()
                .contains(&format!("format: {format}\n"))
        );
    };
    format(&devices, &affected.id, 7);
    format(&devices, &unaffected.id, 7);

    let studio = &mut devices.workspaces[0];
    scope(studio, &phase.id, &[TagCollection::Documents]);
    studio.add_tag(&affected.reference, "started").unwrap();
    devices.sync(0);
    devices.sync(1);
    format(&devices, &affected.id, 8);
    format(&devices, &unaffected.id, 7);
    let laptop = &mut devices.workspaces[1];
    assert_eq!(
        laptop.show_ticket(&affected.reference).unwrap().tags,
        ["ideation", "started"]
    );
    laptop.remove_tag(&affected.reference, "started").unwrap();
    laptop.remove_tag(&affected.reference, "ideation").unwrap();
    devices.sync(1);
    format(&devices, &affected.id, 8);
    devices.sync(0);
    assert!(
        devices.workspaces[0]
            .show_ticket(&affected.reference)
            .unwrap()
            .tags
            .is_empty()
    );
    assert_eq!(devices.sync(1).uploaded, 0);
}

#[test]
fn a_scoped_layout_keeps_format_eight_when_its_scope_or_groups_are_removed() {
    use ticketd_core::SyncRecord;

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let layout = "93833a4b-73e3-4fb3-833c-7a3363538cab";
    let studio = &mut devices.workspaces[0];
    let group = studio.create_ticket_tag_group("Phase", &[]).unwrap();
    scope(studio, &group.id, &[TagCollection::Files]);
    devices.sync(0);
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    scope(laptop, &group.id, &[TagCollection::Tickets]);
    let tickets_only = laptop
        .export_sync_record(SyncKind::TicketTagLayout, layout)
        .unwrap()
        .to_markdown();
    assert!(tickets_only.contains("format: 8\n"));

    laptop.remove_ticket_tag_group(&group.id).unwrap();
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        let empty = workspace
            .export_sync_record(SyncKind::TicketTagLayout, layout)
            .unwrap();
        let text = empty.to_markdown();
        assert!(text.contains("format: 8\n"));
        assert!(text.contains("\"scopes\": {}"));
        assert_eq!(SyncRecord::parse(&text).unwrap(), empty);
    }
}

#[test]
fn applying_a_legacy_layout_republishes_the_retained_file_scope() {
    use std::io::Cursor;
    use ticketd_core::{
        SyncRecord,
        sync::{
            AttachmentDownload,
            remote::{RemoteKind, RemoteStorage},
        },
    };

    let mut devices = Devices::with_rollback_journal(&["Studio"]);
    let studio = &mut devices.workspaces[0];
    let group = studio.create_ticket_tag_group("Phase", &[]).unwrap();
    scope(studio, &group.id, &[TagCollection::Files]);
    devices.sync(0);
    let key = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    let (version, bytes) = devices.desks.file(&key);
    let mut legacy = SyncRecord::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let Some(SyncValue::Text(body)) = legacy.fields.get_mut("body") else {
        unreachable!("layout has a body");
    };
    let mut layout: serde_json::Value = serde_json::from_str(body).unwrap();
    layout.as_object_mut().unwrap().remove("scopes");
    layout["groups"][0]["name"] = "Stage".into();
    *body = serde_json::to_string_pretty(&layout).unwrap();
    let legacy = legacy.to_markdown();
    assert!(legacy.contains("format: 1\n"));
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Ticket tag groups.md",
            Some(&version),
            &mut Cursor::new(legacy),
        )
        .unwrap();

    devices.sync(0);
    let (_, published) = devices.desks.file(&key);
    assert!(
        std::str::from_utf8(&published)
            .unwrap()
            .contains("format: 8\n")
    );
    let mut laptop = devices
        .desks
        .joined("Laptop", AttachmentDownload::Automatic);
    laptop.sync_now(&devices.remote).unwrap();
    let groups = laptop.ticket_tag_vocabulary().unwrap().groups;
    assert_eq!(groups[0].name, "Stage");
    assert_eq!(
        groups[0].scope,
        [TagCollection::Files].into_iter().collect()
    );
    assert_eq!(devices.sync(0).uploaded, 0);
}

#[test]
fn sync_publishes_file_tags_saved_before_sidecar_capture() {
    use ticketd_core::sync::{AttachmentDownload, RecordKind};

    let desks = sync_desks::desks();
    let path = desks.directory.path().join("Studio");
    let id = old_workspace::workspace_with_attachment(&path, 117, "review.txt", b"review");
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute("INSERT INTO tags (name) VALUES ('review')", [])
        .unwrap();
    old.execute(
        "INSERT INTO attachment_tags (attachment_id, tag_name) VALUES (?1, 'review')",
        [&id],
    )
    .unwrap();
    drop(old);

    let mut studio = desks.desk("Studio");
    assert!(
        !studio
            .dirty_records()
            .unwrap()
            .iter()
            .any(|record| record.kind == RecordKind::AttachmentTags)
    );
    studio.sync_upload_workspace(&desks.remote, "Test").unwrap();
    studio.sync_now(&desks.remote).unwrap();
    let mut laptop = desks.joined("Laptop", AttachmentDownload::OnOpen);
    laptop.sync_now(&desks.remote).unwrap();
    assert_eq!(laptop.attachment_tags(&id).unwrap(), ["review"]);
}

#[test]
fn layout_format_requires_the_matching_scope_map() {
    use ticketd_core::SyncRecord;

    let layout = |format: u8, groups: &str, scopes: &str| {
        format!(
            "---\nkind: ticket_tag_layout\nformat: {format}\nid: 93833a4b-73e3-4fb3-833c-7a3363538cab\n---\n{{\"groups\": {groups}, \"membership\": {{}}, \"other_look\": \"dot\"{scopes}}}\n"
        )
    };
    assert!(SyncRecord::parse(&layout(1, "[]", "")).is_ok());
    assert!(SyncRecord::parse(&layout(8, "[]", r#", "scopes": {}"#)).is_ok());
    assert!(SyncRecord::parse(&layout(8, "[]", "")).is_err());
    assert!(SyncRecord::parse(&layout(8, "[]", r#", "scopes": null"#)).is_err());
    assert!(SyncRecord::parse(&layout(1, "[]", r#", "scopes": {}"#)).is_err());
    for scopes in [r#", "scopes": {"#, r#", "scopes": []"#] {
        let error = SyncRecord::parse(&layout(8, "[]", scopes)).unwrap_err();
        assert!(
            error.to_string().contains("invalid ticket tag layout"),
            "{error}"
        );
    }
    assert!(
        SyncRecord::parse(&layout(
            8,
            r#"[{"id":"430a9921-62e2-44e2-9ec7-b71f088fd2c0","name":"Phase","look":"dot"}]"#,
            r#", "scopes": {}"#,
        ))
        .is_err()
    );
}

#[test]
fn attachment_backup_restores_scoped_document_and_file_tags_and_exports_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("source.sqlite3")).unwrap();
    let group = workspace
        .create_ticket_tag_group("Stage", &["draft".into(), "published".into()])
        .unwrap();
    scope(
        &mut workspace,
        &group.id,
        &[TagCollection::Documents, TagCollection::Files],
    );
    let document = workspace
        .create_document(Some("Draft plan"), "Draft content")
        .unwrap();
    let file = workspace
        .import_attachment_bytes("attach", "plan.txt", b"managed bytes", |_, _| true)
        .unwrap();
    workspace
        .set_document_tag(&document.id, "draft", true)
        .unwrap();
    workspace
        .set_attachment_tag(&file.id, "published", true)
        .unwrap();

    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(target).unwrap();
    assert_eq!(restored.document_tags(&document.id).unwrap(), ["draft"]);
    assert_eq!(restored.attachment_tags(&file.id).unwrap(), ["published"]);
    let exported_file = dir.path().join("restored.txt");
    restored
        .export_attachment(&file.id, &exported_file)
        .unwrap();
    assert_eq!(std::fs::read(exported_file).unwrap(), b"managed bytes");
    assert_eq!(
        restored.ticket_tag_vocabulary().unwrap().groups[0].scope,
        [TagCollection::Documents, TagCollection::Files]
            .into_iter()
            .collect(),
    );
    let json = restored.export().unwrap();
    assert_eq!(
        json["document_tags"],
        serde_json::json!([{"document_id": document.id, "tag_name": "draft"}])
    );
    assert_eq!(
        json["attachment_tags"],
        serde_json::json!([{"attachment_id": file.id, "tag_name": "published"}])
    );
    assert_eq!(json["ticket_tag_groups"][0]["scope"], 6);
    assert!(json.get("document_tag_sync_format").is_none());
}

#[test]
fn a_layout_expansion_waits_for_the_reviewed_document_assignment() {
    use ticketd_core::{
        TicketTagMoveChoice,
        sync::{
            SyncNoticeKind,
            remote::{RemoteKey, RemoteKind},
        },
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let group = studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let document = studio
        .create_document(Some("An older Document"), "Reference")
        .unwrap();
    studio.set_document_tag(&document.id, "bug", true).unwrap();
    studio
        .set_document_tag(&document.id, "design", true)
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    assert_eq!(
        devices.workspaces[1].document_tags(&document.id).unwrap(),
        ["bug", "design"]
    );

    let studio = &mut devices.workspaces[0];
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: [TagCollection::Tickets, TagCollection::Documents]
                .into_iter()
                .collect(),
        },
        tags: Vec::new(),
    };
    let preview = studio.preview_ticket_tag_move(&change).unwrap();
    let [item] = preview.conflicts.as_slice() else {
        unreachable!("the existing Document has an overlap");
    };
    let keep = item
        .candidates
        .iter()
        .find(|tag| tag.name == "design")
        .unwrap();
    studio
        .write(
            Some("reviewed scope expansion"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![TicketTagMoveChoice {
                    reference: item.reference.clone(),
                    tag_id: keep.id.clone(),
                }],
            },
        )
        .unwrap();
    devices.sync(0);

    devices
        .remote
        .omit_from_next_listing(&[RemoteKey::new(RemoteKind::Document, &document.id)]);
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(
        laptop.document_tags(&document.id).unwrap(),
        ["bug", "design"]
    );
    assert!(
        !laptop.ticket_tag_vocabulary().unwrap().groups[0].applies_to(TagCollection::Documents)
    );
    assert!(laptop.sync_notices().unwrap().iter().any(|notice| matches!(
        &notice.notice,
        SyncNoticeKind::TagAssignmentsWaiting { record_kind: SyncKind::Document, record_id, .. }
            if *record_id == document.id
    )));

    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(laptop.document_tags(&document.id).unwrap(), ["design"]);
    assert!(laptop.ticket_tag_vocabulary().unwrap().groups[0].applies_to(TagCollection::Documents));
    assert!(laptop.sync_notices().unwrap().is_empty());
    assert_eq!(devices.sync(1).uploaded, 0);
}
