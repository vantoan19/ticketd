use tempfile::tempdir;
use ticketd_core::{
    Error, SyncKind, TicketFilter, TicketTag, TicketTagLook, TicketTagMove,
    TicketTagMoveDestination, TicketTagMoveTag, Workspace, WriteRequest, WriteResult,
};

#[allow(clippy::expect_used)] // A missing fixture tag should fail the test.
fn tag(workspace: &Workspace, name: &str) -> TicketTag {
    workspace
        .ticket_tag_vocabulary()
        .expect("read the workspace tag vocabulary")
        .tags
        .into_iter()
        .find(|tag| tag.name == name)
        .expect("find the fixture tag")
}

#[test]
fn moving_a_tag_without_overlap_keeps_its_identity_and_replays_after_reopening() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["design".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Fix the picker").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let bug = tag(&workspace, "bug");
    let individual = TicketFilter {
        tag_ids: vec![bug.id.clone()],
        ..TicketFilter::default()
    };
    let saved_by_name: TicketFilter = serde_json::from_str(r#"{"tags":["bug"]}"#).unwrap();
    let before = workspace.find_ticket_rows(&individual).unwrap();
    assert_eq!(before[0].reference, ticket.reference);
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group {
            id: group.id.clone(),
        },
        tags: vec![TicketTagMoveTag {
            id: bug.id.clone(),
            group_id: bug.group_id.clone(),
        }],
    };

    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    assert_eq!(preview.affected_tickets, 1);
    assert!(preview.conflicts.is_empty());
    let request = || WriteRequest::ApplyTicketTagMove {
        change: change.clone(),
        basis: preview.basis.clone(),
        choices: vec![],
    };
    let applied = workspace.write(Some("move-bug"), request()).unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.write(Some("move-bug"), request()).unwrap(),
        applied
    );
    let moved = tag(&workspace, "bug");
    assert_eq!(moved.id, bug.id);
    assert_eq!(moved.group_id.as_deref(), Some(group.id.as_str()));
    assert_eq!(workspace.find_ticket_rows(&individual).unwrap(), before);
    assert_eq!(workspace.find_ticket_rows(&saved_by_name).unwrap(), before);
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug"]
    );
    workspace.add_tag(&ticket.reference, "urgent").unwrap();
    let layout = workspace
        .sync_record_ids(SyncKind::TicketTagLayout)
        .unwrap()
        .remove(0);
    let mut other = Workspace::open(directory.path().join("other.sqlite3")).unwrap();
    other
        .apply_sync_record(
            &workspace
                .export_sync_record(SyncKind::TicketTagLayout, &layout)
                .unwrap(),
        )
        .unwrap();
    other
        .update_ticket_tag_look(None, TicketTagLook::Outline)
        .unwrap();
    workspace
        .apply_sync_record(
            &other
                .export_sync_record(SyncKind::TicketTagLayout, &layout)
                .unwrap(),
        )
        .unwrap();
    assert!(matches!(
        workspace
            .write(
                Some("undo-move-bug"),
                WriteRequest::UndoTicketTagMove {
                    move_request_id: "move-bug".into()
                },
            )
            .unwrap(),
        WriteResult::Deleted
    ));
    assert_eq!(tag(&workspace, "bug"), bug);
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug", "urgent"]
    );
}

fn membership(workspace: &Workspace, name: &str) -> TicketTagMoveTag {
    let tag = tag(workspace, name);
    TicketTagMoveTag {
        id: tag.id,
        group_id: tag.group_id,
    }
}

#[test]
fn an_undone_move_cannot_restore_assignments_during_a_later_move() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["design".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Fix the picker").unwrap().reference;
    workspace.add_tag(&ticket, "bug").unwrap();
    workspace.add_tag(&ticket, "design").unwrap();
    let bug = membership(&workspace, "bug");
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group { id: group.id },
        tags: vec![bug.clone()],
    };
    let first_preview = workspace.preview_ticket_tag_move(&change).unwrap();
    let first_move = || WriteRequest::ApplyTicketTagMove {
        change: change.clone(),
        basis: first_preview.basis.clone(),
        choices: vec![ticketd_core::TicketTagMoveChoice {
            reference: ticket.clone(),
            tag_id: bug.id.clone(),
        }],
    };
    let first_result = workspace.write(Some("first-move"), first_move()).unwrap();
    let undo = |id: &str| WriteRequest::UndoTicketTagMove {
        move_request_id: id.into(),
    };
    workspace
        .write(Some("undo-first"), undo("first-move"))
        .unwrap();
    workspace.remove_tag(&ticket, "design").unwrap();
    let second_preview = workspace.preview_ticket_tag_move(&change).unwrap();
    workspace
        .write(
            Some("second-move"),
            WriteRequest::ApplyTicketTagMove {
                change: change.clone(),
                basis: second_preview.basis,
                choices: vec![],
            },
        )
        .unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.write(Some("first-move"), first_move()).unwrap(),
        first_result
    );
    assert_eq!(
        workspace
            .write(Some("undo-first"), undo("first-move"))
            .unwrap(),
        WriteResult::Deleted
    );
    assert!(matches!(
        workspace.write(Some("another-undo-first"), undo("first-move")),
        Err(ticketd_core::Error::TicketTagMoveUndoChanged(_))
    ));
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, ["bug"]);
    workspace
        .write(Some("undo-second"), undo("second-move"))
        .unwrap();
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, ["bug"]);
    assert_eq!(membership(&workspace, "bug").group_id, None);
}

#[test]
fn a_move_cannot_restore_assignments_after_later_moves_return_to_the_same_membership() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["design".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Fix the picker").unwrap().reference;
    workspace.add_tag(&ticket, "bug").unwrap();
    workspace.add_tag(&ticket, "design").unwrap();
    let tag_id = membership(&workspace, "bug").id;
    let target = TicketTagMoveDestination::Group { id: group.id };
    let apply = |workspace: &mut Workspace, id, destination, choices| {
        let change = TicketTagMove {
            destination,
            tags: vec![membership(workspace, "bug")],
        };
        let preview = workspace.preview_ticket_tag_move(&change).unwrap();
        workspace
            .write(
                Some(id),
                WriteRequest::ApplyTicketTagMove {
                    change,
                    basis: preview.basis,
                    choices,
                },
            )
            .unwrap();
    };
    apply(
        &mut workspace,
        "first-move",
        target.clone(),
        vec![ticketd_core::TicketTagMoveChoice {
            reference: ticket.clone(),
            tag_id,
        }],
    );
    apply(
        &mut workspace,
        "move-out",
        TicketTagMoveDestination::OtherTags,
        vec![],
    );
    workspace.add_tag(&ticket, "design").unwrap();
    workspace.remove_tag(&ticket, "design").unwrap();
    apply(&mut workspace, "second-move", target, vec![]);
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert!(matches!(
        workspace.write(
            Some("undo-first"),
            WriteRequest::UndoTicketTagMove {
                move_request_id: "first-move".into()
            }
        ),
        Err(ticketd_core::Error::TicketTagMoveUndoChanged(_))
    ));
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, ["bug"]);
    workspace
        .write(
            Some("undo-second"),
            WriteRequest::UndoTicketTagMove {
                move_request_id: "second-move".into(),
            },
        )
        .unwrap();
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, ["bug"]);
    assert!(membership(&workspace, "bug").group_id.is_none());
}

#[test]
fn creating_a_group_resolves_every_competing_value_and_undo_restores_original_assignments() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .create_ticket_tag_group("Area", &["desktop".into()])
        .unwrap();
    let ticket = workspace
        .create_ticket("Review the picker")
        .unwrap()
        .reference;
    for name in ["bug", "design", "research", "desktop", "urgent"] {
        workspace.add_tag(&ticket, name).unwrap();
    }
    workspace.set_trashed(&ticket, true, None).unwrap();
    let other = workspace.create_ticket("Quick fix").unwrap().reference;
    workspace.add_tag(&other, "bug").unwrap();

    let change = TicketTagMove {
        destination: TicketTagMoveDestination::NewGroup {
            name: "Type".into(),
            new_tags: vec!["enhancement".into()],
        },
        tags: ["bug", "design", "research"]
            .map(|name| membership(&workspace, name))
            .to_vec(),
    };
    let original = workspace.ticket_tag_vocabulary().unwrap();
    let history_len = workspace.ticket_history(&ticket).unwrap().len();
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    assert_eq!(preview.affected_tickets, 2);
    let [conflict] = preview.conflicts.as_slice() else {
        panic!("expected one conflict")
    };
    assert_eq!(conflict.reference, ticket);
    assert_eq!(conflict.title, "Review the picker");
    assert!(conflict.trashed);
    assert_eq!(
        conflict
            .candidates
            .iter()
            .map(|tag| tag.name.as_str())
            .collect::<Vec<_>>(),
        ["bug", "design", "research"],
    );
    let apply = |choices| WriteRequest::ApplyTicketTagMove {
        change: change.clone(),
        basis: preview.basis.clone(),
        choices,
    };
    assert!(matches!(
        workspace.write(Some("create-type"), apply(vec![])),
        Err(ticketd_core::Error::InvalidTicketTagMoveChoices)
    ));
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap(), original);
    assert_eq!(
        workspace.ticket_history(&ticket).unwrap().len(),
        history_len
    );
    let result = workspace
        .write(
            Some("create-type"),
            apply(vec![ticketd_core::TicketTagMoveChoice {
                reference: ticket.clone(),
                tag_id: tag(&workspace, "research").id,
            }]),
        )
        .unwrap();
    let WriteResult::TicketTagMove(applied) = result else {
        panic!("expected the move outcome")
    };
    assert_eq!(applied.changed_tickets, 1);
    assert_eq!(applied.affected_tickets, 2);
    assert_eq!(
        workspace.show_ticket(&ticket).unwrap().tags,
        ["desktop", "research", "urgent"]
    );
    assert_eq!(workspace.show_ticket(&other).unwrap().tags, ["bug"]);
    let history = workspace.ticket_history(&ticket).unwrap();
    let replacements: Vec<_> = history[history_len..]
        .iter()
        .map(|row| (row.from_value.as_str(), row.to_value.as_str()))
        .collect();
    assert_eq!(replacements, [("bug", "research"), ("design", "research")]);
    let enhancement = tag(&workspace, "enhancement");
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .write(
            Some("undo-create-type"),
            WriteRequest::UndoTicketTagMove {
                move_request_id: "create-type".into(),
            },
        )
        .unwrap();
    let restored = workspace.ticket_tag_vocabulary().unwrap();
    assert_eq!(restored.groups, original.groups);
    assert_eq!(
        restored
            .tags
            .into_iter()
            .filter(|tag| tag.name != "enhancement")
            .collect::<Vec<_>>(),
        original.tags
    );
    assert_eq!(tag(&workspace, "enhancement").id, enhancement.id);
    assert!(tag(&workspace, "enhancement").group_id.is_none());
    assert_eq!(
        workspace.show_ticket(&ticket).unwrap().tags,
        ["bug", "design", "desktop", "research", "urgent"]
    );
}

#[test]
fn creating_a_group_without_existing_tags_replays_and_can_be_undone() {
    for new_tags in [vec!["bug".into(), "design".into()], vec![]] {
        let directory = tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let other = workspace
            .create_ticket_tag_group("Area", &["desktop".into()])
            .unwrap();
        let before = workspace.ticket_tag_vocabulary().unwrap();
        let change = TicketTagMove {
            destination: TicketTagMoveDestination::NewGroup {
                name: "Type".into(),
                new_tags: new_tags.clone(),
            },
            tags: vec![],
        };
        let preview = workspace.preview_ticket_tag_move(&change).unwrap();
        assert_eq!(preview.destination_name, "Type");
        assert_eq!(preview.affected_tickets, 0);
        assert!(preview.conflicts.is_empty());
        assert_eq!(workspace.ticket_tag_vocabulary().unwrap(), before);

        let apply = || WriteRequest::ApplyTicketTagMove {
            change: change.clone(),
            basis: preview.basis.clone(),
            choices: vec![],
        };
        let expected = workspace.write(Some("create-type"), apply()).unwrap();
        let WriteResult::TicketTagMove(applied) = &expected else {
            panic!("expected the move outcome")
        };
        assert_eq!(applied.affected_tickets, 0);
        assert_eq!(applied.changed_tickets, 0);
        let created = workspace.ticket_tag_vocabulary().unwrap();
        assert_eq!(created.groups.len(), 2);
        assert_eq!(created.groups[0], other);
        assert_eq!(created.groups[1].name, "Type");
        for name in &new_tags {
            assert_eq!(
                membership(&workspace, name).group_id.as_deref(),
                Some(created.groups[1].id.as_str())
            );
        }
        drop(workspace);

        let mut workspace = Workspace::open(&path).unwrap();
        assert_eq!(
            workspace.write(Some("create-type"), apply()).unwrap(),
            expected
        );
        assert_eq!(workspace.ticket_tag_vocabulary().unwrap(), created);

        let undo = || WriteRequest::UndoTicketTagMove {
            move_request_id: "create-type".into(),
        };
        for _ in 0..2 {
            assert_eq!(
                workspace.write(Some("undo-create-type"), undo()).unwrap(),
                WriteResult::Deleted
            );
        }
        let restored = workspace.ticket_tag_vocabulary().unwrap();
        assert_eq!(restored.groups, before.groups);
        for name in &new_tags {
            let original = created.tags.iter().find(|tag| &tag.name == name).unwrap();
            let restored = membership(&workspace, name);
            assert_eq!(restored.id, original.id);
            assert!(restored.group_id.is_none());
        }
        assert!(matches!(
            workspace.write(Some("undo-type-again"), undo()),
            Err(Error::TicketTagMoveUndoChanged(_))
        ));
    }
}

#[test]
fn assigning_a_new_tag_after_creating_its_group_blocks_undo() {
    let directory = tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::NewGroup {
            name: "Type".into(),
            new_tags: vec!["bug".into()],
        },
        tags: vec![],
    };
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    workspace
        .write(
            Some("create-type"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![],
            },
        )
        .unwrap();
    let ticket = workspace.create_ticket("Fix the picker").unwrap().reference;
    workspace.add_tag(&ticket, "bug").unwrap();
    let before = workspace.ticket_tag_vocabulary().unwrap();
    let Err(Error::TicketTagMoveUndoChanged(reason)) = workspace.write(
        Some("undo-create-type"),
        WriteRequest::UndoTicketTagMove {
            move_request_id: "create-type".into(),
        },
    ) else {
        panic!("expected Undo to refuse the newer assignment")
    };
    assert!(reason.contains(&ticket));
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap(), before);
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, ["bug"]);
}

#[test]
fn moving_no_tags_to_an_existing_group_or_other_tags_is_invalid() {
    let directory = tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let existing = workspace.create_ticket_tag_group("Type", &[]).unwrap();
    for destination in [
        TicketTagMoveDestination::Group { id: existing.id },
        TicketTagMoveDestination::OtherTags,
    ] {
        assert!(matches!(
            workspace.preview_ticket_tag_move(&TicketTagMove {
                destination,
                tags: vec![],
            }),
            Err(Error::InvalidTicketTagMove)
        ));
    }
}

#[test]
fn a_changed_assignment_requires_review_and_undo_names_a_newer_source_value() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let source = workspace
        .create_ticket_tag_group("Scope", &["bug".into(), "platform".into()])
        .unwrap();
    let target = workspace
        .create_ticket_tag_group("Type", &["design".into(), "research".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Fix the picker").unwrap().reference;
    workspace.add_tag(&ticket, "bug").unwrap();
    workspace.add_tag(&ticket, "design").unwrap();
    let bug = membership(&workspace, "bug");
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group {
            id: target.id.clone(),
        },
        tags: vec![bug.clone()],
    };
    let initial = workspace.preview_ticket_tag_move(&change).unwrap();
    let mut concurrent = Workspace::open(&path).unwrap();
    concurrent.add_tag(&ticket, "research").unwrap();
    let apply = |basis: String| WriteRequest::ApplyTicketTagMove {
        change: change.clone(),
        basis,
        choices: vec![ticketd_core::TicketTagMoveChoice {
            reference: ticket.clone(),
            tag_id: bug.id.clone(),
        }],
    };
    assert!(matches!(
        workspace.write(Some("reviewed-move"), apply(initial.basis)),
        Err(ticketd_core::Error::TicketTagMoveReviewChanged)
    ));
    assert_eq!(
        tag(&workspace, "bug").group_id.as_deref(),
        Some(source.id.as_str())
    );
    assert_eq!(
        workspace.show_ticket(&ticket).unwrap().tags,
        ["bug", "research"]
    );
    let latest = workspace.preview_ticket_tag_move(&change).unwrap();
    assert_eq!(latest.conflicts[0].candidates[1].name, "research");
    workspace
        .write(Some("reviewed-move"), apply(latest.basis))
        .unwrap();
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, ["bug"]);

    concurrent.add_tag(&ticket, "platform").unwrap();
    concurrent.add_tag(&ticket, "urgent").unwrap();
    let undo = || WriteRequest::UndoTicketTagMove {
        move_request_id: "reviewed-move".into(),
    };
    let error = workspace
        .write(Some("undo-reviewed-move"), undo())
        .unwrap_err();
    assert_eq!(error.kind(), ticketd_core::FailureKind::Conflict);
    assert!(error.to_string().contains(&ticket));
    assert_eq!(
        tag(&workspace, "bug").group_id.as_deref(),
        Some(target.id.as_str())
    );
    assert_eq!(
        workspace.show_ticket(&ticket).unwrap().tags,
        ["bug", "platform", "urgent"]
    );
    concurrent.remove_tag(&ticket, "platform").unwrap();
    let error = workspace
        .write(Some("undo-reviewed-move"), undo())
        .unwrap_err();
    assert_eq!(error.kind(), ticketd_core::FailureKind::Conflict);
    assert_eq!(
        tag(&workspace, "bug").group_id.as_deref(),
        Some(target.id.as_str())
    );
    assert_eq!(
        workspace.show_ticket(&ticket).unwrap().tags,
        ["bug", "urgent"]
    );
}
