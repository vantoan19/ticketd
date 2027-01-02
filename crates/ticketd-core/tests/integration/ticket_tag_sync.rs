//! Two persistent Workspaces sharing the same storage.
#![allow(clippy::unwrap_used)]

use ticketd_core::{TicketTagColor, TicketTagGlyph, TicketTagIcon, TicketTagLook, Workspace};

use crate::{support::sync_desks::Devices, ticket_type_sync::create_type};

#[test]
fn a_delayed_historical_choice_waits_for_its_layout_without_holding_the_title() {
    reconcile_historical_choice(false);
}

#[test]
fn a_displaced_historical_choice_survives_reopening_before_its_layout_arrives() {
    reconcile_historical_choice(true);
}

fn reconcile_historical_choice(displaced: bool) {
    use std::io::Cursor;
    use ticketd_core::{
        SyncKind, SyncRecord, SyncValue, TicketPatch, TicketTagMove, TicketTagMoveDestination,
        TicketTagMoveTag, TypeEntries, WriteRequest,
        sync::{
            SyncChoice, SyncResolution,
            remote::{RemoteKey, RemoteKind, RemoteStorage},
        },
    };

    for reenter in [false, true] {
        let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop", "Layout Editor"]);
        let studio = &mut devices.workspaces[0];
        let group = studio
            .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
            .unwrap();
        let ticket = studio.create_ticket("Classified").unwrap();
        studio.add_tag(&ticket.reference, "bug").unwrap();
        let incoming_type =
            (displaced && !reenter).then(|| create_type(studio, "Design", TypeEntries::default()));
        devices.sync(0);
        devices.sync(1);
        devices.sync(2);

        let vocabulary_tag = |workspace: &Workspace| {
            workspace
                .ticket_tag_vocabulary()
                .unwrap()
                .tags
                .into_iter()
                .find(|tag| tag.name == "design")
                .unwrap()
        };
        let move_design = |workspace: &mut Workspace, destination, request_id| {
            let tag = vocabulary_tag(workspace);
            let change = TicketTagMove {
                destination,
                tags: vec![TicketTagMoveTag {
                    id: tag.id,
                    group_id: tag.group_id,
                }],
            };
            let preview = workspace.preview_ticket_tag_move(&change).unwrap();
            assert!(preview.conflicts.is_empty());
            workspace
                .write(
                    Some(request_id),
                    WriteRequest::ApplyTicketTagMove {
                        change,
                        basis: preview.basis,
                        choices: vec![],
                    },
                )
                .unwrap();
        };
        let select_design = |studio: &mut Workspace| {
            studio.add_tag(&ticket.reference, "design").unwrap();
            studio
                .change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        title: Some("Updated elsewhere".into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        };
        let layout = devices
            .versions()
            .into_keys()
            .find(|key| key.kind == RemoteKind::TicketTagLayout)
            .unwrap();
        let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
        let export = |workspace: &Workspace, kind, id| {
            let record = workspace.export_sync_record(kind, id).unwrap();
            workspace.sync_file_text(&record).unwrap()
        };
        let mut delayed_ticket = None;
        let mut delayed_layout = None;
        move_design(
            &mut devices.workspaces[2],
            TicketTagMoveDestination::OtherTags,
            "out",
        );
        if reenter {
            devices.sync(2);
            devices.sync(1);
            devices.sync(0);
            move_design(
                &mut devices.workspaces[0],
                TicketTagMoveDestination::Group {
                    id: group.id.clone(),
                },
                "back",
            );
        } else {
            // Studio sends its choice before Layout Editor publishes the move.
            // Both Layout Editor and Laptop miss that choice in their listing.
            select_design(&mut devices.workspaces[0]);
            if displaced {
                devices.workspaces[0]
                    .change_ticket(
                        &ticket.reference,
                        TicketPatch {
                            ticket_type: Some(Some("Design".into())),
                            ..Default::default()
                        },
                    )
                    .unwrap();
                delayed_ticket = Some(export(&devices.workspaces[0], SyncKind::Ticket, &ticket.id));
            } else {
                devices.sync(0);
            }
            devices
                .remote
                .omit_from_next_listing(std::slice::from_ref(&key));
            devices.sync(2);
            devices
                .remote
                .omit_from_next_listing(std::slice::from_ref(&key));
            devices.sync(1);
        }
        let laptop = &mut devices.workspaces[1];
        assert_eq!(laptop.show_ticket(&ticket.reference).unwrap().tags, ["bug"]);
        assert!(vocabulary_tag(laptop).group_id.is_none());
        laptop.remove_tag(&ticket.reference, "bug").unwrap();
        if reenter {
            select_design(&mut devices.workspaces[0]);
            if displaced {
                delayed_ticket = Some(export(&devices.workspaces[0], SyncKind::Ticket, &ticket.id));
                delayed_layout = Some(export(
                    &devices.workspaces[0],
                    SyncKind::TicketTagLayout,
                    &layout.id,
                ));
            } else {
                devices.sync(0);
            }
        }
        let (_, bytes) = devices.desks.file(&key);
        let bytes = delayed_ticket
            .as_ref()
            .map_or(bytes.as_slice(), String::as_bytes);
        let encoded = SyncRecord::parse(std::str::from_utf8(bytes).unwrap()).unwrap();
        let field = format!("tag_group_{}", group.id);
        assert_eq!(
            encoded.fields.get(&field),
            Some(&SyncValue::Text("design".into()))
        );
        assert!(!encoded.fields.contains_key("tags"));

        if let Some(displaced_ticket) = delayed_ticket {
            let (layout_version, _) = devices.desks.file(&layout);
            let status = devices.workspaces[1]
                .sync_now_with_upload_progress(&devices.remote, &mut |progress| {
                    if progress.is_none_or(|progress| progress.done != 0) {
                        return;
                    }
                    if let Some(text) = &delayed_layout {
                        devices
                            .remote
                            .write(
                                &devices.folder,
                                &layout,
                                "Ticket tag groups.md",
                                Some(&layout_version),
                                &mut Cursor::new(text),
                            )
                            .unwrap();
                    }
                    devices
                        .remote
                        .write_unseen_before_next_update(&key, displaced_ticket.as_bytes());
                })
                .unwrap();
            assert_eq!(status.recovery, None);
            let laptop = &devices.workspaces[1];
            let saved = laptop.show_ticket(&ticket.reference).unwrap();
            assert_eq!(saved.title, "Updated elsewhere");
            assert!(saved.tags.is_empty());
            assert!(laptop.sync_conflicts().unwrap().is_empty());
            let (_, current) = devices.desks.file(&key);
            let current = SyncRecord::parse(std::str::from_utf8(&current).unwrap()).unwrap();
            assert!(!current.fields.contains_key(&field));
        }
        let (version, _) = devices.desks.file(&key);
        for reopened in [false, true] {
            if reopened {
                devices.workspaces[1] = devices.desks.launched_again("Laptop");
            }
            devices
                .remote
                .omit_from_next_listing(std::slice::from_ref(&layout));
            devices.sync(1);
            let laptop = &devices.workspaces[1];
            let saved = laptop.show_ticket(&ticket.reference).unwrap();
            assert_eq!(saved.title, "Updated elsewhere");
            assert!(saved.tags.is_empty());
            assert!(vocabulary_tag(laptop).group_id.is_none());
            assert!(laptop.sync_conflicts().unwrap().is_empty());
            assert_eq!(devices.desks.file(&key).0, version);
        }

        devices.sync(1);
        let laptop = &mut devices.workspaces[1];
        if reenter {
            assert_eq!(
                vocabulary_tag(laptop).group_id.as_deref(),
                Some(group.id.as_str())
            );
            assert!(
                laptop
                    .show_ticket(&ticket.reference)
                    .unwrap()
                    .tags
                    .is_empty()
            );
            let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
            assert_eq!(review.fields.len(), 1);
            let choice = &review.fields[0];
            assert_eq!(choice.field, field);
            assert_eq!(choice.local, None);
            assert_eq!(choice.remote, Some(SyncValue::Text("design".into())));
            laptop
                .resolve_sync_conflict(
                    SyncKind::Ticket,
                    &ticket.id,
                    &[SyncResolution {
                        field,
                        detected_at: choice.detected_at.clone(),
                        choice: SyncChoice::Remote,
                    }],
                )
                .unwrap();
        } else {
            assert!(vocabulary_tag(laptop).group_id.is_none());
            assert!(laptop.sync_conflicts().unwrap().is_empty());
            let (_, bytes) = devices.desks.file(&key);
            let stored = SyncRecord::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
            assert!(!stored.fields.contains_key(&field));
            assert_eq!(
                stored.fields["tags"],
                SyncValue::Set(["design".into()].into())
            );
            if let Some(type_id) = incoming_type {
                assert_eq!(stored.fields.get("type"), Some(&SyncValue::Text(type_id)));
            }
        }
        assert_eq!(
            laptop.show_ticket(&ticket.reference).unwrap().tags,
            ["design"]
        );
        if reenter && displaced {
            devices.sync(1);
            let (_, bytes) = devices.desks.file(&key);
            let published = SyncRecord::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
            assert_eq!(
                published.fields.get(&format!("tag_group_{}", group.id)),
                Some(&SyncValue::Text("design".into())),
            );
        }
    }
}

#[test]
fn two_desktops_can_customize_the_same_ordinary_tag_for_the_first_time() {
    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let ticket = studio.create_ticket("Fix Settings").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let tag = studio.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let icon = TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::new("satellite_dish").unwrap(),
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
        .replace("format: 1\n", "format: 7\n")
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
    let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop"]);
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

    let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop"]);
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
    assert!(file.contains("format: 7\n"));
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
    remove_ambiguous_legacy_candidate(None);
}

#[test]
fn removing_a_waiting_candidate_keeps_the_already_selected_value() {
    remove_ambiguous_legacy_candidate(Some("docs"));
}

fn remove_ambiguous_legacy_candidate(saved_value: Option<&str>) {
    use std::io::Cursor;
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteStorage};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group(
            "Type",
            &["bug".into(), "design".into(), "docs".into(), "notes".into()],
        )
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
    if let Some(value) = saved_value {
        devices.workspaces[1]
            .add_tag(&ticket.reference, value)
            .unwrap();
    }
    devices.sync(1);
    let expected = saved_value
        .into_iter()
        .chain(["urgent"])
        .collect::<Vec<_>>();
    assert_eq!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .unwrap()
            .tags,
        expected
    );

    devices.workspaces[1]
        .remove_tag(&ticket.reference, "notes")
        .unwrap();
    devices.sync(1);
    assert!(!devices.workspaces[1].sync_notices().unwrap().is_empty());

    let removed = devices.workspaces[1]
        .remove_tag(&ticket.reference, "bug")
        .unwrap();
    assert_eq!(removed.tags, expected);
    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            expected
        );
        assert!(workspace.sync_notices().unwrap().is_empty());
    }
}

#[test]
fn undoing_a_legacy_choice_before_sync_leaves_the_ticket_unclassified() {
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

    let laptop = &mut devices.workspaces[1];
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
    laptop
        .set_ticket_tag_group_value(&ticket.reference, &group.id, Some(&design.id), None)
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

#[test]
fn a_neutral_grouped_tag_is_exportable_before_its_appearance_file_arrives() {
    use ticketd_core::{
        SyncKind, SyncValue,
        sync::{
            SyncRecovery,
            remote::{RemoteError, RemoteOp},
        },
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    devices.workspaces[0]
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    devices.sync(0);
    // Catch up the device registry before refusing the second record download.
    let records = devices.versions().into_keys().collect::<Vec<_>>();
    devices.remote.omit_from_next_listing(&records);
    devices.sync(1);
    devices
        .remote
        .fail(RemoteOp::Download, 2, RemoteError::Offline);
    assert_eq!(
        devices.try_sync(1).status.recovery,
        Some(SyncRecovery::Offline)
    );

    let laptop = &devices.workspaces[1];
    let ids = laptop
        .sync_record_ids(SyncKind::TicketTagAppearance)
        .unwrap();
    assert_eq!(ids.len(), 1);
    let tag = laptop
        .export_sync_record(SyncKind::TicketTagAppearance, &ids[0])
        .unwrap();
    assert_eq!(tag.fields["name"], SyncValue::Text("bug".into()));
    assert_eq!(tag.fields["color"], SyncValue::Text("neutral".into()));
}

#[test]
fn an_unreadable_layout_holds_tagged_tickets_across_sync_passes() {
    use std::io::Cursor;
    use ticketd_core::{
        TicketPatch,
        sync::remote::{RemoteKey, RemoteKind, RemoteStorage},
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    devices.workspaces[0]
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let tagged = devices.workspaces[0].create_ticket("Known bug").unwrap();
    devices.workspaces[0]
        .add_tag(&tagged.reference, "bug")
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let tagged_key = RemoteKey::new(RemoteKind::Ticket, &tagged.id);
    let tagged_before = devices.versions()[&tagged_key].clone();

    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    let (version, bytes) = devices.desks.file(&layout);
    let too_new = String::from_utf8(bytes)
        .unwrap()
        .replace("format: 1\n", "format: 99\n");
    devices
        .remote
        .write(
            &devices.folder,
            &layout,
            "Ticket tag groups.md",
            Some(&version),
            &mut Cursor::new(too_new),
        )
        .unwrap();
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    laptop
        .change_ticket(
            &tagged.reference,
            TicketPatch {
                title: Some("Renamed bug".into()),
                ..Default::default()
            },
        )
        .unwrap();
    laptop
        .create_ticket_tag_group("Area", &["desktop".into()])
        .unwrap();
    let classified = laptop.create_ticket("Classified locally").unwrap();
    laptop.add_tag(&classified.reference, "desktop").unwrap();
    let ordinary = laptop.create_ticket("Unrelated").unwrap();
    devices.sync(1);

    let versions = devices.versions();
    assert_eq!(versions[&tagged_key], tagged_before);
    assert!(!versions.contains_key(&RemoteKey::new(RemoteKind::Ticket, &classified.id)));
    assert!(versions.contains_key(&RemoteKey::new(RemoteKind::Ticket, &ordinary.id)));
}

#[test]
fn a_refused_layout_upload_holds_only_tickets_affected_by_the_winning_layout() {
    race_a_layout_upload(LayoutWinner::Valid);
}

#[test]
fn an_unreadable_winning_layout_holds_tagged_tickets_but_allows_independent_records() {
    race_a_layout_upload(LayoutWinner::Invalid);
}

#[test]
fn a_rate_limited_layout_download_preserves_the_retry_delay_and_pending_changes() {
    race_a_layout_upload(LayoutWinner::RateLimited);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LayoutWinner {
    Valid,
    Invalid,
    RateLimited,
}

fn race_a_layout_upload(winner: LayoutWinner) {
    use std::{io::Cursor, time::Duration};
    use ticketd_core::{
        SyncKind, TicketTagLook, TicketTagMove, TicketTagMoveDestination, TicketTagMoveTag,
        WriteRequest,
        sync::{
            SyncChoice, SyncRecovery, SyncResolution,
            remote::{
                RemoteCapabilities, RemoteError, RemoteKey, RemoteKind, RemoteOp, RemoteStorage,
            },
        },
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    devices.remote.set_capabilities(RemoteCapabilities {
        conditional_writes: true,
        keeps_revisions: true,
    });
    let studio = &mut devices.workspaces[0];
    let area = studio.create_ticket_tag_group("Area", &[]).unwrap();
    let cleared = studio
        .create_ticket("Existing assignment to clear")
        .unwrap();
    studio.add_tag(&cleared.reference, "design").unwrap();
    devices.sync(0);
    devices.sync(1);

    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    let cleared_key = RemoteKey::new(RemoteKind::Ticket, &cleared.id);
    let (cleared_before, _) = devices.desks.file(&cleared_key);
    let (listed_version, _) = devices.desks.file(&layout);
    let studio = &mut devices.workspaces[0];
    let design = studio.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group { id: area.id },
        tags: vec![TicketTagMoveTag {
            id: design.id,
            group_id: None,
        }],
    };
    let preview = studio.preview_ticket_tag_move(&change).unwrap();
    studio
        .write(
            Some("move-design-after-listing"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    let winner_record = studio
        .export_sync_record(SyncKind::TicketTagLayout, &layout.id)
        .unwrap();
    let winner_bytes = studio.sync_file_text(&winner_record).unwrap();

    let laptop = &mut devices.workspaces[1];
    laptop
        .update_ticket_tag_look(None, TicketTagLook::Outline)
        .unwrap();
    laptop.remove_tag(&cleared.reference, "design").unwrap();
    let dependent = laptop.create_ticket("New design ticket").unwrap();
    laptop.add_tag(&dependent.reference, "design").unwrap();
    let ordinary = laptop.create_ticket("Independent ordinary tag").unwrap();
    laptop.add_tag(&ordinary.reference, "urgent").unwrap();
    let untagged = laptop.create_ticket("Independent untagged ticket").unwrap();
    let document = laptop
        .create_document(Some("Independent Document"), "")
        .unwrap();

    let retry_after = Duration::from_secs(75);
    let mut winner_file = None;
    let status = laptop
        .sync_now_with_upload_progress(&devices.remote, &mut |progress| {
            if progress.is_some_and(|progress| progress.done == 0) {
                let bytes = if winner == LayoutWinner::Invalid {
                    b"\xff"
                } else {
                    winner_bytes.as_bytes()
                };
                winner_file = Some(
                    devices
                        .remote
                        .write(
                            &devices.folder,
                            &layout,
                            "Ticket tag groups.md",
                            Some(&listed_version),
                            &mut Cursor::new(bytes),
                        )
                        .unwrap(),
                );
                if winner == LayoutWinner::RateLimited {
                    devices.remote.fail(
                        RemoteOp::Download,
                        1,
                        RemoteError::RateLimited {
                            retry_after: Some(retry_after),
                        },
                    );
                }
            }
        })
        .unwrap();
    if winner == LayoutWinner::RateLimited {
        assert_eq!(status.recovery, Some(SyncRecovery::RateLimited));
        assert_eq!(status.retry_after, Some(retry_after));
        assert_eq!(laptop.sync_status().unwrap().recovery, status.recovery);
    } else {
        assert_eq!(status.recovery, None);
    }
    let winner_file = winner_file.unwrap();
    let versions = devices.versions();
    assert_eq!(versions[&layout], winner_file.version);
    assert_eq!(versions[&cleared_key], cleared_before);
    let dependent_key = RemoteKey::new(RemoteKind::Ticket, &dependent.id);
    assert!(!versions.contains_key(&dependent_key));
    let ordinary_key = RemoteKey::new(RemoteKind::Ticket, &ordinary.id);
    assert_eq!(
        versions.contains_key(&ordinary_key),
        winner == LayoutWinner::Valid
    );
    let can_upload = winner != LayoutWinner::RateLimited;
    let untagged_key = RemoteKey::new(RemoteKind::Ticket, &untagged.id);
    let document_key = RemoteKey::new(RemoteKind::Document, &document.id);
    assert_eq!(versions.contains_key(&untagged_key), can_upload);
    assert_eq!(versions.contains_key(&document_key), can_upload);

    if winner == LayoutWinner::Invalid {
        devices
            .remote
            .write(
                &devices.folder,
                &layout,
                "Ticket tag groups.md",
                Some(&winner_file.version),
                &mut Cursor::new(winner_bytes),
            )
            .unwrap();
    }
    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    let review = laptop
        .sync_conflict(SyncKind::TicketTagLayout, &layout.id)
        .unwrap();
    let field = &review.fields[0];
    laptop
        .resolve_sync_conflict(
            SyncKind::TicketTagLayout,
            &layout.id,
            &[SyncResolution {
                field: field.field.clone(),
                detected_at: field.detected_at.clone(),
                choice: SyncChoice::Remote,
            }],
        )
        .unwrap();
    devices.sync(1);
    let versions = devices.versions();
    assert!(versions.contains_key(&dependent_key));
    assert!(versions.contains_key(&ordinary_key));
    assert!(versions.contains_key(&untagged_key));
    assert!(versions.contains_key(&document_key));
    assert_ne!(versions[&cleared_key], cleared_before);
}

#[test]
fn a_new_desktop_gets_the_assignment_after_its_tag_moves_between_groups() {
    use ticketd_core::{
        TicketTagMove, TicketTagMoveDestination, TicketTagMoveTag, WriteRequest,
        sync::{
            AttachmentDownload,
            remote::{RemoteKey, RemoteKind},
        },
    };

    let mut devices = Devices::with_rollback_journal(&["Studio"]);
    let studio = &mut devices.workspaces[0];
    let kind = studio
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let area = studio.create_ticket_tag_group("Area", &[]).unwrap();
    let ticket = studio.create_ticket("Classified before the move").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    devices.sync(0);
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let before = devices.desks.file(&key).0;

    let studio = &mut devices.workspaces[0];
    let bug = studio
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group {
            id: area.id.clone(),
        },
        tags: vec![TicketTagMoveTag {
            id: bug.id,
            group_id: Some(kind.id),
        }],
    };
    let preview = studio.preview_ticket_tag_move(&change).unwrap();
    studio
        .write(
            Some("move-bug-to-area"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    devices.sync(0);

    let mut fresh = devices
        .desks
        .joined("Fresh desktop", AttachmentDownload::Automatic);
    fresh.sync_now(&devices.remote).unwrap();
    let saved = fresh
        .list_tickets()
        .unwrap()
        .into_iter()
        .find(|saved| saved.id == ticket.id)
        .unwrap();
    assert_eq!(saved.tags, ["bug"]);
    assert_eq!(
        fresh.ticket_tag_vocabulary().unwrap().tags[0]
            .group_id
            .as_deref(),
        Some(area.id.as_str()),
    );
    assert_ne!(devices.desks.file(&key).0, before);
    assert!(fresh.sync_notices().unwrap().is_empty());
}

#[test]
fn an_oversized_layout_holds_membership_changes_but_uploads_independent_records() {
    use ticketd_core::{
        SyncKind, SyncValue,
        sync::{
            SyncNoticeKind,
            remote::{RemoteKey, RemoteKind},
        },
    };

    let mut devices = Devices::new(&["Studio"]);
    devices.workspaces[0]
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    devices.sync(0);
    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    let before = devices.desks.file(&layout).0;

    let studio = &mut devices.workspaces[0];
    let area = studio
        .create_ticket_tag_group("Area", &["desktop".into()])
        .unwrap();
    let mut record = studio
        .export_sync_record(SyncKind::TicketTagLayout, &layout.id)
        .unwrap();
    let SyncValue::Text(body) = &record.fields["body"] else {
        panic!("tag layout must carry JSON");
    };
    let mut vocabulary: serde_json::Value = serde_json::from_str(body).unwrap();
    // A single legacy name crosses the file limit without creating thousands
    // of appearance records. Previously stored long names remain valid.
    vocabulary["membership"]
        .as_object_mut()
        .unwrap()
        .insert("x".repeat(8 * 1024 * 1024), area.id.into());
    record
        .fields
        .insert("body".into(), SyncValue::Text(vocabulary.to_string()));
    assert!(studio.apply_sync_record(&record).unwrap().is_empty());

    let classified = studio.create_ticket("Waiting for the layout").unwrap();
    studio.add_tag(&classified.reference, "desktop").unwrap();
    let ordinary = studio.create_ticket("Independent ticket").unwrap();
    studio.add_tag(&ordinary.reference, "urgent").unwrap();
    let document = studio
        .create_document(Some("Independent Document"), "")
        .unwrap();
    devices.sync(0);

    let versions = devices.versions();
    assert_eq!(versions[&layout], before);
    assert!(!versions.contains_key(&RemoteKey::new(RemoteKind::Ticket, &classified.id)));
    assert!(versions.contains_key(&RemoteKey::new(RemoteKind::Ticket, &ordinary.id)));
    assert!(versions.contains_key(&RemoteKey::new(RemoteKind::Document, &document.id)));
    assert!(
        devices.workspaces[0]
            .sync_notices()
            .unwrap()
            .iter()
            .any(|item| {
                matches!(&item.notice, SyncNoticeKind::OversizedRecord { path, .. }
            if path.starts_with("ticket_tag_layouts/"))
            })
    );
}

#[test]
fn tagged_tickets_wait_while_the_storage_refuses_the_check_of_their_layout() {
    use ticketd_core::sync::remote::{RemoteError, RemoteKey, RemoteKind, RemoteOp};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    devices.workspaces[0]
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    devices.sync(0);

    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group("Area", &["desktop".into()])
        .unwrap();
    let tagged = studio.create_ticket("Waiting for the layout").unwrap();
    studio.add_tag(&tagged.reference, "desktop").unwrap();
    let ordinary = studio.create_ticket("Independent ticket").unwrap();
    // The new layout is stored. Whether it replaced another one stays unknown for two runs.
    for error in [RemoteError::Offline, RemoteError::Other("refused".into())] {
        devices.remote.fail(RemoteOp::Revisions, 1, error);
        devices.try_sync(0);
    }

    let versions = devices.versions();
    assert!(!versions.contains_key(&RemoteKey::new(RemoteKind::Ticket, &tagged.id)));
    assert!(versions.contains_key(&RemoteKey::new(RemoteKind::Ticket, &ordinary.id)));
    assert_eq!(devices.workspaces[0].sync_notices().unwrap().len(), 1);

    devices.sync(0);
    devices.sync(1);
    let arrived = devices.workspaces[1]
        .show_ticket(&tagged.reference)
        .unwrap();
    assert_eq!(arrived.tags, ["desktop"]);
    assert_eq!(devices.workspaces[0].sync_notices().unwrap(), []);
}

#[test]
fn a_clear_and_a_competing_value_remain_in_review_when_a_new_group_is_delayed() {
    use ticketd_core::{SyncKind, SyncValue, TicketPatch, sync::remote::RemoteKind};

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    devices.workspaces[0]
        .create_ticket_tag_group("Area", &["editor".into()])
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let ticket = studio.create_ticket("Classified").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    devices.sync(0);
    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    devices
        .remote
        .omit_from_next_listing(std::slice::from_ref(&layout));
    devices.sync(1);
    assert_eq!(
        devices.workspaces[1]
            .ticket_tag_vocabulary()
            .unwrap()
            .groups
            .len(),
        1,
    );
    assert_eq!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .unwrap()
            .tags,
        ["bug"]
    );

    devices.workspaces[1]
        .remove_tag(&ticket.reference, "bug")
        .unwrap();
    devices.workspaces[0]
        .add_tag(&ticket.reference, "design")
        .unwrap();
    devices.workspaces[0]
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                title: Some("Updated elsewhere".into()),
                ..Default::default()
            },
        )
        .unwrap();
    devices.sync(0);
    devices.remote.omit_from_next_listing(&[layout]);
    devices.sync(1);
    assert_eq!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .unwrap()
            .title,
        "Updated elsewhere"
    );
    devices.sync(1);

    let laptop = &devices.workspaces[1];
    assert!(
        laptop
            .ticket_tag_vocabulary()
            .unwrap()
            .groups
            .iter()
            .any(|group| group.name == "Type")
    );
    assert!(
        laptop
            .show_ticket(&ticket.reference)
            .unwrap()
            .tags
            .is_empty()
    );
    let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(review.fields.len(), 1);
    assert_eq!(review.fields[0].local, None);
    assert_eq!(
        review.fields[0].remote,
        Some(SyncValue::Text("design".into()))
    );
}

#[test]
fn a_clear_stays_in_review_when_an_existing_groups_new_tags_arrive_late() {
    use ticketd_core::{
        SyncKind, SyncValue, TicketPatch,
        sync::{
            SyncChoice, SyncResolution,
            remote::{RemoteKey, RemoteKind},
        },
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let kind = devices.workspaces[0]
        .create_ticket_tag_group("Type", &[])
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let studio = &mut devices.workspaces[0];
    studio.add_ticket_tag_to_group(&kind.id, "bug").unwrap();
    let design = studio.add_ticket_tag_to_group(&kind.id, "design").unwrap();
    let ticket = studio.create_ticket("Classified").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    devices.sync(0);

    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    let omitted = [
        layout,
        RemoteKey::new(RemoteKind::TicketTagAppearance, &design.id),
    ];
    devices.remote.omit_from_next_listing(&omitted);
    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    let tags = laptop.ticket_tag_vocabulary().unwrap().tags;
    assert!(
        tags.iter()
            .any(|tag| tag.name == "bug" && tag.group_id.is_none())
    );
    assert!(tags.iter().all(|tag| tag.name != "design"));
    assert_eq!(laptop.show_ticket(&ticket.reference).unwrap().tags, ["bug"]);
    laptop.remove_tag(&ticket.reference, "bug").unwrap();

    let studio = &mut devices.workspaces[0];
    studio.add_tag(&ticket.reference, "design").unwrap();
    studio
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                title: Some("Updated in Studio".into()),
                ..Default::default()
            },
        )
        .unwrap();
    devices.sync(0);
    devices.remote.omit_from_next_listing(&omitted);
    devices.sync(1);
    let saved = devices.workspaces[1]
        .show_ticket(&ticket.reference)
        .unwrap();
    assert_eq!(saved.title, "Updated in Studio");
    assert!(saved.tags.is_empty());

    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(review.fields.len(), 1);
    let field = &review.fields[0];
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
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["design"]
    );
}

#[test]
fn a_saved_group_value_stays_in_review_against_a_clear_of_a_pending_value() {
    use ticketd_core::{
        SyncKind, SyncValue,
        sync::{SyncChoice, SyncResolution, remote::RemoteKind},
    };

    let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop"]);
    let kind = devices.workspaces[0]
        .create_ticket_tag_group("Type", &["feature".into()])
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let studio = &mut devices.workspaces[0];
    studio.add_ticket_tag_to_group(&kind.id, "bug").unwrap();
    let ticket = studio.create_ticket("Classified").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    devices.sync(0);
    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    devices
        .remote
        .omit_from_next_listing(std::slice::from_ref(&layout));
    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    assert_eq!(laptop.show_ticket(&ticket.reference).unwrap().tags, ["bug"]);
    laptop.add_tag(&ticket.reference, "feature").unwrap();
    devices.workspaces[0]
        .remove_tag(&ticket.reference, "bug")
        .unwrap();
    devices.sync(0);

    devices.workspaces[1] = devices.desks.launched_again("Laptop");
    devices.remote.omit_from_next_listing(&[layout]);
    devices.sync(1);
    let saved = devices.workspaces[1]
        .show_ticket(&ticket.reference)
        .unwrap();
    assert_eq!(saved.tags, ["feature"]);
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    let vocabulary = laptop.ticket_tag_vocabulary().unwrap();
    let bug = vocabulary
        .tags
        .iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    assert_eq!(bug.group_id.as_deref(), Some(kind.id.as_str()));
    let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(review.fields.len(), 1);
    let field = &review.fields[0];
    assert_eq!(field.local, Some(SyncValue::Text("feature".into())));
    assert_eq!(field.remote, None);
    laptop
        .resolve_sync_conflict(
            SyncKind::Ticket,
            &ticket.id,
            &[SyncResolution {
                field: field.field.clone(),
                detected_at: field.detected_at.clone(),
                choice: SyncChoice::Local,
            }],
        )
        .unwrap();
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["feature"]
    );
    assert!(laptop.sync_conflicts().unwrap().is_empty());
}

#[test]
fn delayed_layout_preserves_an_ordinary_tag_sharing_a_pending_group_slot() {
    sync_tag_move_after_delayed_layout(DesignAssignment::AddAfterMove);
}

#[test]
fn keeping_a_tag_before_its_move_preserves_it_beside_the_new_group_value() {
    sync_tag_move_after_delayed_layout(DesignAssignment::Keep);
}

#[test]
fn clearing_a_tag_before_its_move_does_not_restore_it_as_ordinary() {
    sync_tag_move_after_delayed_layout(DesignAssignment::Clear);
}

#[derive(Clone, Copy)]
enum DesignAssignment {
    AddAfterMove,
    Keep,
    Clear,
}

fn sync_tag_move_after_delayed_layout(design_assignment: DesignAssignment) {
    use ticketd_core::{
        SyncKind, SyncValue, TicketPatch, TicketTagMove, TicketTagMoveDestination,
        TicketTagMoveTag, WriteRequest,
        sync::{SyncChoice, SyncResolution, remote::RemoteKind},
    };

    let mut devices = Devices::with_rollback_journal(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let kind = studio
        .create_ticket_tag_group("Type", &["design".into()])
        .unwrap();
    studio
        .create_ticket_tag_group("Area", &["bug".into()])
        .unwrap();
    let ticket = (!matches!(design_assignment, DesignAssignment::AddAfterMove)).then(|| {
        let ticket = studio.create_ticket("Classified").unwrap();
        studio.add_tag(&ticket.reference, "design").unwrap();
        ticket
    });
    devices.sync(0);
    devices.sync(1);
    let cleared = matches!(design_assignment, DesignAssignment::Clear);
    if cleared {
        devices.workspaces[1]
            .remove_tag(&ticket.as_ref().unwrap().reference, "design")
            .unwrap();
    }

    let studio = &mut devices.workspaces[0];
    let vocabulary = studio.ticket_tag_vocabulary().unwrap();
    for (name, destination) in [
        ("design", TicketTagMoveDestination::OtherTags),
        (
            "bug",
            TicketTagMoveDestination::Group {
                id: kind.id.clone(),
            },
        ),
    ] {
        let tag = vocabulary.tags.iter().find(|tag| tag.name == name).unwrap();
        let change = TicketTagMove {
            destination,
            tags: vec![TicketTagMoveTag {
                id: tag.id.clone(),
                group_id: tag.group_id.clone(),
            }],
        };
        let preview = studio.preview_ticket_tag_move(&change).unwrap();
        studio
            .write(
                Some(&format!("move-{name}")),
                WriteRequest::ApplyTicketTagMove {
                    change,
                    basis: preview.basis,
                    choices: Vec::new(),
                },
            )
            .unwrap();
    }
    let ticket = ticket.unwrap_or_else(|| studio.create_ticket("Classified").unwrap());
    studio.add_tag(&ticket.reference, "bug").unwrap();
    studio.add_tag(&ticket.reference, "design").unwrap();
    studio
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some("Keep the whole ticket".into()),
                ..Default::default()
            },
        )
        .unwrap();
    devices.sync(0);

    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    devices
        .remote
        .omit_from_next_listing(std::slice::from_ref(&layout));
    devices.sync(1);
    let saved = devices.workspaces[1]
        .show_ticket(&ticket.reference)
        .unwrap();
    assert_eq!(saved.body, "Keep the whole ticket");
    let first_tags = saved.tags;

    devices.workspaces[1] = devices.desks.launched_again("Laptop");
    devices.remote.omit_from_next_listing(&[layout]);
    devices.sync(1);
    let retried_tags = devices.workspaces[1]
        .show_ticket(&ticket.reference)
        .unwrap()
        .tags;
    let retried_notices = devices.workspaces[1].sync_notices().unwrap();
    devices.sync(1);
    if cleared {
        let laptop = &mut devices.workspaces[1];
        assert!(
            laptop
                .show_ticket(&ticket.reference)
                .unwrap()
                .tags
                .is_empty()
        );
        let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
        assert_eq!(review.fields.len(), 1);
        let field = &review.fields[0];
        assert_eq!(field.local, None);
        assert_eq!(field.remote, Some(SyncValue::Text("bug".into())));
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
    }
    devices.sync(0);

    let expected: &[&str] = if cleared {
        &["bug"]
    } else {
        &["bug", "design"]
    };
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            expected
        );
        let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
        let bug = vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == "bug")
            .unwrap();
        let design = vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == "design")
            .unwrap();
        assert_eq!(bug.group_id.as_deref(), Some(kind.id.as_str()));
        assert_eq!(design.group_id, None);
        assert!(workspace.sync_notices().unwrap().is_empty());
        assert!(workspace.sync_conflicts().unwrap().is_empty());
    }
    let waiting: &[&str] = if cleared { &[] } else { &["design"] };
    assert_eq!(first_tags, waiting);
    assert_eq!(retried_tags, waiting);
    assert!(retried_notices.is_empty());
}

#[test]
fn a_reencoded_tag_keeps_the_local_choice_until_its_layout_arrives() {
    use ticketd_core::{
        SyncRecord, SyncValue, TicketPatch, TicketTagMove, TicketTagMoveDestination,
        TicketTagMoveTag, WriteRequest,
        sync::remote::{RemoteKey, RemoteKind},
    };

    for cleared in [true, false] {
        let mut devices = Devices::new(&["Studio", "Laptop"]);
        let studio = &mut devices.workspaces[0];
        let kind = studio
            .create_ticket_tag_group("Type", &["bug".into()])
            .unwrap();
        let area = studio.create_ticket_tag_group("Area", &[]).unwrap();
        let ticket = studio.create_ticket("Classified").unwrap();
        studio.add_tag(&ticket.reference, "bug").unwrap();
        devices.sync(0);
        devices.sync(1);

        let studio = &mut devices.workspaces[0];
        let tag = studio.ticket_tag_vocabulary().unwrap().tags.remove(0);
        let change = TicketTagMove {
            destination: TicketTagMoveDestination::Group {
                id: area.id.clone(),
            },
            tags: vec![TicketTagMoveTag {
                id: tag.id,
                group_id: Some(kind.id),
            }],
        };
        let preview = studio.preview_ticket_tag_move(&change).unwrap();
        studio
            .write(
                Some("regroup-bug"),
                WriteRequest::ApplyTicketTagMove {
                    change,
                    basis: preview.basis,
                    choices: Vec::new(),
                },
            )
            .unwrap();
        studio
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    title: Some("Updated in Studio".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        if cleared {
            devices.workspaces[1]
                .remove_tag(&ticket.reference, "bug")
                .unwrap();
        }
        devices.sync(0);

        let layout = devices
            .versions()
            .into_keys()
            .find(|key| key.kind == RemoteKind::TicketTagLayout)
            .unwrap();
        let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
        let (_, bytes) = devices.desks.file(&key);
        let rewritten = SyncRecord::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(
            rewritten.fields.get(&format!("tag_group_{}", area.id)),
            Some(&SyncValue::Text("bug".into())),
        );

        devices.remote.omit_from_next_listing(&[layout]);
        devices.sync(1);
        let expected: &[&str] = if cleared { &[] } else { &["bug"] };
        let waiting = devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .unwrap();
        assert_eq!(waiting.title, "Updated in Studio");
        assert_eq!(waiting.tags, expected, "before layout, cleared={cleared}");
        devices.sync(1);
        devices.sync(0);
        for workspace in &devices.workspaces {
            assert_eq!(
                workspace.show_ticket(&ticket.reference).unwrap().tags,
                expected,
                "after layout, cleared={cleared}",
            );
            assert!(workspace.sync_conflicts().unwrap().is_empty());
        }
    }
}

#[test]
fn a_tag_moved_to_a_delayed_group_does_not_restore_the_old_groups_cleared_value() {
    retain_clear_with_delayed_layout(false);
}

#[test]
fn a_tag_moved_to_a_known_group_with_delayed_membership_keeps_the_clear() {
    retain_clear_with_delayed_layout(true);
}

fn retain_clear_with_delayed_layout(area_exists: bool) {
    use ticketd_core::{
        TicketPatch, TicketTagMove, TicketTagMoveDestination, TicketTagMoveTag, WriteRequest,
        sync::remote::RemoteKind,
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let kind = studio
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let destination = if area_exists {
        let area = studio.create_ticket_tag_group("Area", &[]).unwrap();
        TicketTagMoveDestination::Group { id: area.id }
    } else {
        TicketTagMoveDestination::NewGroup {
            name: "Area".into(),
            new_tags: Vec::new(),
        }
    };
    let ticket = studio.create_ticket("Classified").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    devices.sync(0);
    devices.sync(1);

    let studio = &mut devices.workspaces[0];
    let design = studio
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "design")
        .unwrap();
    let change = TicketTagMove {
        destination,
        tags: vec![TicketTagMoveTag {
            id: design.id,
            group_id: Some(kind.id),
        }],
    };
    let preview = studio.preview_ticket_tag_move(&change).unwrap();
    studio
        .write(
            Some("move-design-to-area"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    studio.add_tag(&ticket.reference, "design").unwrap();
    studio
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                title: Some("Updated in Studio".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        studio.show_ticket(&ticket.reference).unwrap().tags,
        ["bug", "design"]
    );
    devices.workspaces[1]
        .remove_tag(&ticket.reference, "bug")
        .unwrap();
    devices.sync(0);

    let layout = devices
        .versions()
        .into_keys()
        .find(|key| key.kind == RemoteKind::TicketTagLayout)
        .unwrap();
    devices.remote.omit_from_next_listing(&[layout]);
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(
        laptop.ticket_tag_vocabulary().unwrap().groups.len(),
        1 + usize::from(area_exists)
    );
    let saved = laptop.show_ticket(&ticket.reference).unwrap();
    assert_eq!(saved.title, "Updated in Studio");
    assert!(saved.tags.is_empty());
    let deferred_notices = laptop.sync_notices().unwrap();

    devices.sync(1);
    devices.sync(0);
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            ["design"]
        );
        assert!(workspace.sync_conflicts().unwrap().is_empty());
        assert!(workspace.sync_notices().unwrap().is_empty());
    }
    assert!(deferred_notices.is_empty());
}

#[test]
fn moving_a_competing_value_withdraws_only_its_obsolete_group_review() {
    use ticketd_core::{
        SyncKind, SyncValue, TicketTagMove, TicketTagMoveDestination, TicketTagMoveTag,
        WriteRequest,
        sync::{SyncChoice, SyncResolution},
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let kind = studio
        .create_ticket_tag_group("Type", &["design".into(), "bug".into()])
        .unwrap();
    let area = studio.create_ticket_tag_group("Area", &[]).unwrap();
    studio
        .create_ticket_tag_group("Effort", &["small".into(), "large".into()])
        .unwrap();
    let ticket = studio.create_ticket("Classified").unwrap();
    devices.sync(0);
    devices.sync(1);
    for tag in ["bug", "large"] {
        devices.workspaces[0]
            .add_tag(&ticket.reference, tag)
            .unwrap();
    }
    for tag in ["design", "small"] {
        devices.workspaces[1]
            .add_tag(&ticket.reference, tag)
            .unwrap();
    }
    devices.sync(0);
    devices.sync(1);

    let laptop = &mut devices.workspaces[1];
    assert_eq!(
        laptop
            .sync_conflict(SyncKind::Ticket, &ticket.id)
            .unwrap()
            .fields
            .len(),
        2
    );
    let bug = laptop
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group { id: area.id },
        tags: vec![TicketTagMoveTag {
            id: bug.id,
            group_id: Some(kind.id),
        }],
    };
    let preview = laptop.preview_ticket_tag_move(&change).unwrap();
    laptop
        .write(
            Some("move-bug-to-area"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    let conflict = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(conflict.fields.len(), 1);
    assert_eq!(
        conflict.fields[0].remote,
        Some(SyncValue::Text("large".into()))
    );
    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    let review = laptop.sync_conflict(SyncKind::Ticket, &ticket.id).unwrap();
    assert_eq!(review.fields.len(), 1);
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["design", "small"]
    );
    let field = &review.fields[0];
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
    assert_eq!(
        laptop.show_ticket(&ticket.reference).unwrap().tags,
        ["design", "large"]
    );
    assert!(laptop.sync_status().unwrap().needs_review.is_empty());
}

#[test]
fn a_synced_tag_record_with_a_malformed_glyph_is_rejected_and_an_unknown_one_is_kept() {
    use ticketd_core::{
        SyncRecord,
        sync::remote::{RemoteKey, RemoteKind},
    };

    let mut devices = Devices::new(&["Studio"]);
    let studio = &mut devices.workspaces[0];
    let ticket = studio.create_ticket("Fix Settings").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let tag = studio.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let icon = TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::new("bug").unwrap(),
    };
    studio.update_ticket_tag_icon(&tag.id, Some(&icon)).unwrap();
    devices.sync(0);

    let key = RemoteKey::new(RemoteKind::TicketTagAppearance, &tag.id);
    let (_, bytes) = devices.desks.file(&key);
    let file = String::from_utf8(bytes).unwrap();
    let glyph =
        |name: &str| file.replace(r#"\"glyph\":\"bug\""#, &format!(r#"\"glyph\":\"{name}\""#));
    for name in ["Bad-Name", "", &"a".repeat(65)] {
        assert!(
            SyncRecord::parse(&glyph(name)).is_err(),
            "glyph {name:?} must reject the record"
        );
    }
    // A name a newer version added is kept, to be drawn as a plain tag.
    assert!(SyncRecord::parse(&glyph("satellite_dish")).is_ok());
}

#[test]
fn a_glyph_a_released_ticketd_cannot_read_is_written_in_a_format_it_leaves_alone() {
    use ticketd_core::{
        SyncRecord,
        sync::remote::{RemoteKey, RemoteKind},
    };

    let mut devices = Devices::new(&["Studio", "Laptop"]);
    let studio = &mut devices.workspaces[0];
    let ticket = studio.create_ticket("Fix Settings").unwrap();
    studio.add_tag(&ticket.reference, "bug").unwrap();
    let tag = studio.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let key = RemoteKey::new(RemoteKind::TicketTagAppearance, &tag.id);
    let icon = |name: &str| TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::new(name).unwrap(),
    };
    let published = |devices: &Devices| String::from_utf8(devices.desks.file(&key).1).unwrap();

    for legacy in ["bug", "pen_tool", "sparkles", "flask_conical", "wrench"] {
        devices.workspaces[0]
            .update_ticket_tag_icon(&tag.id, Some(&icon(legacy)))
            .unwrap();
        devices.sync(0);
        assert!(published(&devices).contains("format: 1\n"), "{legacy}");
    }

    devices.workspaces[0]
        .update_ticket_tag_icon(&tag.id, Some(&icon("satellite_dish")))
        .unwrap();
    devices.sync(0);
    let file = published(&devices);
    // v0.2.0-rc.5 (the base) reads up to format 8 with only the five glyphs, so a format it
    // reads would let it reject the glyph and replace the file. 9 is the first it leaves alone.
    assert!(file.contains("format: 9\n"));
    devices.sync(1);
    let applied = devices.workspaces[1]
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .remove(0);
    assert_eq!(applied.icon, Some(icon("satellite_dish")));

    // A file a pre-release build wrote at format 1 or 8 is still read.
    for earlier in [1, 8] {
        let earlier = file.replace("format: 9\n", &format!("format: {earlier}\n"));
        assert!(SyncRecord::parse(&earlier).is_ok(), "{earlier}");
    }

    // The format follows the icon, so it is not sticky.
    devices.workspaces[0]
        .update_ticket_tag_icon(&tag.id, Some(&icon("bug")))
        .unwrap();
    devices.sync(0);
    assert!(published(&devices).contains("format: 1\n"));
}

#[test]
fn a_restored_older_color_of_a_tag_goes_to_review_against_a_newer_neutral_one() {
    let mut devices = Devices::with_rollback_journal(&["desk", "laptop"]);
    let desk = &mut devices.workspaces[0];
    let ticket = desk.create_ticket("Fix Settings").unwrap();
    desk.add_tag(&ticket.reference, "bug").unwrap();
    let tag = desk.ticket_tag_vocabulary().unwrap().tags.remove(0);
    desk.update_ticket_tag_color(&tag.id, TicketTagColor::Red)
        .unwrap();
    for device in [0, 1] {
        devices.sync(device);
    }
    let backup = devices.desks.directory.path().join("backup.sqlite3");
    devices.workspaces[0].backup(&backup).unwrap();
    devices.workspaces[0]
        .update_ticket_tag_color(&tag.id, TicketTagColor::Neutral)
        .unwrap();
    for device in [0, 1] {
        devices.sync(device);
    }
    let path = devices.desks.directory.path().join("desk");
    drop(devices.workspaces.remove(0));
    ticketd_core::Workspace::restore(&path, &backup).unwrap();
    let mut desk = ticketd_core::Workspace::open(&path).unwrap();
    desk.sync_reconnect(&devices.remote).unwrap();
    devices.workspaces.insert(0, desk);
    for device in [0, 1, 0] {
        devices.sync(device);
    }
    // As with any field, the restored desktop keeps its value and is asked.
    assert_eq!(devices.workspaces[0].sync_conflicts().unwrap().len(), 1);
}
