//! Two persistent Workspaces sharing the same storage.
#![allow(clippy::unwrap_used)]

use ticketd_core::{TicketTagColor, TicketTagGlyph, TicketTagIcon, TicketTagLook, Workspace};

#[path = "support/sync_desks.rs"]
mod sync_desks;
use sync_desks::Devices;

#[test]
fn two_desktops_can_customize_the_same_ordinary_tag_for_the_first_time() {
    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let ticket = studio.create_ticket("Fix Settings").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let tag = studio.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let icon = TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::Bug,
    };
    devices.sync(0);
    devices.sync(1);

    devices.workspaces[0]
        .update_ticket_tag_color(&tag.id, TicketTagColor::Red)
        .unwrap();
    devices.workspaces[1]
        .update_ticket_tag_icon(&tag.id, Some(&icon))
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    devices.sync(0);

    for workspace in &devices.workspaces {
        assert!(workspace.sync_conflicts().unwrap().is_empty());
        let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
        assert_eq!(tag.color, TicketTagColor::Red);
        assert_eq!(tag.icon.as_ref(), Some(&icon));
    }
}

#[test]
fn rewriting_a_flat_ticket_with_the_same_competing_value_keeps_group_review() {
    use std::io::Cursor;
    use ticketd_core::{
        SyncKind, SyncValue,
        sync::{
            SyncRecovery,
            remote::{RemoteError, RemoteKey, RemoteKind, RemoteOp, RemoteStorage},
        },
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let group = studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let ticket = studio.create_ticket("A legacy classification").unwrap();
    devices.sync(0);
    devices.sync(1);

    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let (version, bytes) = devices.desks.file(&key);
    let original = String::from_utf8(bytes).unwrap();
    assert!(original.contains("format: 1\n"));
    let flat = original.replacen("trashed: false", "tags: [bug]\ntrashed: false", 1);
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Ticket.md",
            Some(&version),
            &mut Cursor::new(flat),
        )
        .unwrap();
    devices.workspaces[1]
        .add_tag(&ticket.reference, "design")
        .unwrap();
    // The conflict is recorded on download. Stop before the upload can replace
    // the flat file with this desktop's value.
    devices
        .remote
        .fail(RemoteOp::Write, 1, RemoteError::Offline);
    assert_eq!(
        devices.try_sync(1).status.recovery,
        Some(SyncRecovery::Offline)
    );
    let conflict = devices.workspaces[1]
        .sync_conflict(SyncKind::Ticket, &ticket.id)
        .unwrap();
    assert_eq!(
        conflict.fields[0].remote,
        Some(SyncValue::Text("bug".into()))
    );
    let (version, bytes) = devices.desks.file(&key);
    assert!(String::from_utf8(bytes).unwrap().contains("tags: [bug]"));

    let grouped = original
        .replace("format: 1\n", "format: 6\n")
        .replace("A legacy classification", "Renamed elsewhere")
        .replacen(
            "trashed: false",
            &format!("group_values: [\"{} bug\"]\ntrashed: false", group.id),
            1,
        );
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Ticket.md",
            Some(&version),
            &mut Cursor::new(grouped),
        )
        .unwrap();
    devices.sync(1);

    let laptop = &devices.workspaces[1];
    let saved = laptop.show_ticket(&ticket.reference).unwrap();
    assert_eq!(saved.title, "Renamed elsewhere");
    assert_eq!(saved.tags, ["design"]);
    let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(review.fields.len(), 1);
    assert_eq!(review.fields[0].remote, Some(SyncValue::Text("bug".into())));
}

#[test]
fn another_workspace_receives_group_order_membership_and_appearance() {
    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let area = studio
        .create_ticket_tag_group("Area", &["editor".into()])
        .unwrap();
    let kind = studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    studio
        .move_ticket_tag_group(&kind.id, &area.id, &[area.id.clone(), kind.id.clone()])
        .unwrap();
    studio
        .update_ticket_tag_look(Some(&kind.id), TicketTagLook::Solid)
        .unwrap();
    studio
        .update_ticket_tag_look(None, TicketTagLook::Outline)
        .unwrap();
    let bug = studio
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    studio
        .update_ticket_tag_color(&bug.id, TicketTagColor::Red)
        .unwrap();
    studio
        .update_ticket_tag_description(&bug.id, Some("A broken behavior"))
        .unwrap();
    let icon = TicketTagIcon::Image {
        png: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8CVAsIADqUC2zXyb1QAAAAASUVORK5CYII=".into(),
    };
    studio.update_ticket_tag_icon(&bug.id, Some(&icon)).unwrap();
    let ticket = studio.create_ticket("Fix Settings").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let expected = studio.ticket_tag_vocabulary().unwrap();

    devices.sync(0);
    devices.sync(1);

    assert_eq!(
        devices.workspaces[1].ticket_tag_vocabulary().unwrap(),
        expected
    );
    assert_eq!(devices.sync(1).uploaded, 0);

    let files = tempfile::tempdir().unwrap();
    let backup = files.path().join("workspace.backup");
    let restored = files.path().join("restored.sqlite3");
    devices.workspaces[1].backup(&backup).unwrap();
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(restored.ticket_tag_vocabulary().unwrap(), expected);
    assert_eq!(
        restored.show_ticket(&ticket.reference).unwrap().tags,
        ["bug"]
    );
}

#[test]
fn different_groups_merge_and_a_competing_clear_stays_in_review_until_chosen() {
    use ticketd_core::{
        SyncKind, SyncValue,
        sync::{SyncChoice, SyncResolution},
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    studio
        .create_ticket_tag_group("Area", &["editor".into()])
        .unwrap();
    let ticket = studio
        .create_ticket("Settings without a scrollbar")
        .unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let document = studio.create_document(Some("Release notes"), "").unwrap();
    devices.sync(0);
    devices.sync(1);

    devices.workspaces[0]
        .add_tag(&ticket.reference, "design")
        .unwrap();
    devices.workspaces[0]
        .add_tag(&ticket.reference, "important")
        .unwrap();
    devices.workspaces[1]
        .add_tag(&ticket.reference, "editor")
        .unwrap();
    devices.workspaces[1]
        .remove_tag(&ticket.reference, "bug")
        .unwrap();
    devices.workspaces[1]
        .add_tag(&ticket.reference, "regression")
        .unwrap();
    devices.workspaces[0]
        .set_document_tag(&document.id, "bug", true)
        .unwrap();
    devices.workspaces[1]
        .set_document_tag(&document.id, "design", true)
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["editor", "important", "regression"]
    );
    let conflict = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(conflict.fields.len(), 1);
    let field = &conflict.fields[0];
    assert_eq!(field.local, None);
    assert_eq!(field.remote, Some(SyncValue::Text("design".into())));
    laptop
        .resolve_sync_conflict(
            SyncKind::Ticket,
            &ticket.id,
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
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            ["design", "editor", "important", "regression"]
        );
        assert_eq!(
            workspace.document_tags(&document.id).unwrap(),
            ["bug", "design"]
        );
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
}

#[test]
fn a_reviewed_move_waits_for_its_ticket_file_then_undo_restores_both_assignments() {
    use ticketd_core::{
        TicketTagMove, TicketTagMoveChoice, TicketTagMoveDestination, TicketTagMoveTag,
        WriteRequest,
        sync::{SyncRecovery, remote::RemoteError},
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let kind = studio
        .create_ticket_tag_group("Type", &["design".into()])
        .unwrap();
    let ticket = studio.create_ticket("Add a keyboard shortcut").unwrap();
    studio.add_tag(&ticket.reference, "design").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let bug = studio
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group {
            id: kind.id.clone(),
        },
        tags: vec![TicketTagMoveTag {
            id: bug.id.clone(),
            group_id: None,
        }],
    };
    devices.sync(0);
    devices.sync(1);
    let studio = &mut devices.workspaces[0];
    let preview = studio.preview_ticket_tag_move(&change).unwrap();
    studio
        .write(
            Some("move-bug"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![TicketTagMoveChoice {
                    reference: ticket.reference.clone(),
                    tag_id: bug.id.clone(),
                }],
            },
        )
        .unwrap();
    devices.remote.drop_write(1, RemoteError::Offline);
    assert_eq!(
        devices.try_sync(0).status.recovery,
        Some(SyncRecovery::Offline)
    );
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["bug", "design"]
    );
    assert_eq!(
        laptop.ticket_tag_vocabulary().unwrap().tags[0].group_id,
        None
    );
    devices.workspaces[1] = devices.desks.launched_again("Laptop");
    devices.sync(0);
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(laptop.show_ticket(&ticket.reference).unwrap().tags, ["bug"]);
    assert_eq!(
        laptop.ticket_tag_vocabulary().unwrap().tags[0]
            .group_id
            .as_deref(),
        Some(kind.id.as_str())
    );

    devices.workspaces[0]
        .write(
            Some("undo-bug"),
            WriteRequest::UndoTicketTagMove {
                move_request_id: "move-bug".into(),
            },
        )
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["bug", "design"]
    );
    assert_eq!(laptop.ticket_tag_vocabulary().unwrap().tags[0].id, bug.id);
    assert_eq!(
        laptop.ticket_tag_vocabulary().unwrap().tags[0].group_id,
        None
    );
}

#[test]
fn a_ticket_arriving_before_its_layout_retains_its_value_and_stays_protected_after_clear() {
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let ordinary = studio.create_ticket("An ordinary ticket").unwrap();
    studio.add_tag(&ordinary.reference, "urgent").unwrap();
    devices.sync(0);
    let ordinary_key = RemoteKey::new(RemoteKind::Ticket, &ordinary.id);
    let ordinary_file = devices.desks.file(&ordinary_key);
    assert!(String::from_utf8_lossy(&ordinary_file.1).contains("format: 1\n"));

    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let classified = studio.create_ticket("A classified ticket").unwrap();
    studio.add_tag(&classified.reference, "bug").unwrap();
    devices.sync(0);
    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    devices.remote.omit_from_next_listing(&[layout]);
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert!(laptop.ticket_tag_vocabulary().unwrap().groups.is_empty());
    assert_eq!(
        laptop.show_ticket(&classified.reference).unwrap().tags,
        ["bug"]
    );

    devices.sync(1);
    assert_eq!(
        devices.workspaces[1]
            .ticket_tag_vocabulary()
            .unwrap()
            .groups[0]
            .name,
        "Type"
    );
    devices.workspaces[1]
        .remove_tag(&classified.reference, "bug")
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    assert!(
        devices.workspaces[0]
            .show_ticket(&classified.reference)
            .unwrap()
            .tags
            .is_empty()
    );

    let (_, bytes) = devices
        .desks
        .file(&RemoteKey::new(RemoteKind::Ticket, &classified.id));
    let file = String::from_utf8(bytes).unwrap();
    assert!(file.contains("format: 6\n"));
    assert!(file.contains("group_values: []\n"));
    assert_eq!(devices.desks.file(&ordinary_key), ordinary_file);
}

#[test]
fn an_older_writer_with_two_candidates_waits_for_an_explicit_group_value() {
    use std::io::Cursor;
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteStorage};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let group = studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let ticket = studio.create_ticket("A legacy classification").unwrap();
    devices.sync(0);
    devices.sync(1);
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let (version, bytes) = devices.desks.file(&key);
    let original = String::from_utf8(bytes).unwrap();
    assert!(original.contains("format: 1\n"));
    let flat = original.replacen("trashed: false", "tags: [bug, design]\ntrashed: false", 1);
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "A legacy classification.md",
            Some(&version),
            &mut Cursor::new(flat.as_bytes()),
        )
        .unwrap();

    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    assert!(
        laptop
            .show_ticket(&ticket.reference)
            .unwrap()
            .tags
            .is_empty()
    );
    assert!(matches!(
        laptop.sync_notices().unwrap()[0].notice,
        ticketd_core::sync::SyncNoticeKind::TagAssignmentsWaiting { .. }
    ));
    let design = laptop
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "design")
        .unwrap();
    laptop
        .set_ticket_tag_group_value(&ticket.reference, &group.id, None, Some(&design.id))
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            ["design"]
        );
        assert!(workspace.sync_notices().unwrap().is_empty());
    }
}

#[test]
fn removing_an_ambiguous_legacy_candidate_clears_the_group() {
    use std::io::Cursor;
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteStorage};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into(), "docs".into()])
        .unwrap();
    let ticket = studio.create_ticket("A legacy classification").unwrap();
    devices.sync(0);
    devices.sync(1);
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let (version, bytes) = devices.desks.file(&key);
    let flat = String::from_utf8(bytes).unwrap().replacen(
        "trashed: false",
        "tags: [bug, design, urgent]\ntrashed: false",
        1,
    );
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Ticket.md",
            Some(&version),
            &mut Cursor::new(flat),
        )
        .unwrap();
    devices.sync(1);
    assert_eq!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .unwrap()
            .tags,
        ["urgent"]
    );

    devices.workspaces[1]
        .remove_tag(&ticket.reference, "docs")
        .unwrap();
    devices.sync(1);
    assert!(!devices.workspaces[1].sync_notices().unwrap().is_empty());

    devices.workspaces[1]
        .remove_tag(&ticket.reference, "bug")
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            ["urgent"]
        );
        assert!(workspace.sync_notices().unwrap().is_empty());
    }
}
