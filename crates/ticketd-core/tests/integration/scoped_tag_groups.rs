use tempfile::tempdir;
use ticketd_core::{ChatLinkKind, Workspace};

#[test]
fn upgrading_a_ticket_only_group_preserves_both_document_assignments() {
    check_upgrade_to_scoped_tags(115);
}

#[test]
fn upgrading_a_workspace_with_a_plan_chat_keeps_the_link_and_tag_assignments() {
    check_upgrade_to_scoped_tags(116);
}

#[allow(clippy::unwrap_used)]
fn check_upgrade_to_scoped_tags(version: i64) {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, version).unwrap();
    let legacy = rusqlite::Connection::open(&path).unwrap();
    legacy
        .execute_batch(
            "INSERT INTO tickets (id, reference, title, status) VALUES ('legacy-ticket', 'T-KQ1', 'Fix', 'Todo');
             INSERT INTO entities (id, kind) VALUES ('legacy-doc', 'document');
             INSERT INTO documents (id, title, body) VALUES ('legacy-doc', 'Notes', '');
             INSERT INTO tags (name) VALUES ('bug'), ('design');
             INSERT INTO ticket_tag_groups (id, name, name_key) VALUES ('type', 'Type', 'type');
             INSERT INTO ticket_tag_definitions (tag_name, id, group_id)
                 VALUES ('bug', 'bug-id', 'type'), ('design', 'design-id', 'type');
             INSERT INTO ticket_tags (ticket_id, tag_name) VALUES ('legacy-ticket', 'bug');
             INSERT INTO document_tags (document_id, tag_name)
                 VALUES ('legacy-doc', 'bug'), ('legacy-doc', 'design');",
        )
        .unwrap();
    if version == 116 {
        legacy
            .execute_batch(
                "INSERT INTO plans (id, name) VALUES ('plan-id', 'Release');
                 INSERT INTO chats (id, harness, execution_folder)
                     VALUES ('chat-id', 'codex', '');
                 INSERT INTO chat_links (chat_id, kind, target_id)
                     VALUES ('chat-id', 'plan', 'plan-id');",
            )
            .unwrap();
    }
    drop(legacy);

    let workspace = Workspace::open(&path).unwrap();
    if version == 116 {
        let records = workspace.chat_linked_records("chat-id").unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].kind, ChatLinkKind::Plan);
        assert_eq!(records[0].id, "plan-id");
        assert_eq!(records[0].title, "Release");
    }
    let vocabulary = serde_json::to_value(workspace.ticket_tag_vocabulary().unwrap()).unwrap();
    assert_eq!(
        vocabulary["groups"][0]["scope"],
        serde_json::json!(["tickets"])
    );
    assert_eq!(vocabulary["tags"][0]["usage_count"], 1);
    assert_eq!(vocabulary["tags"][0]["document_usage_count"], 1);
    assert_eq!(vocabulary["tags"][0]["file_usage_count"], 0);
    assert_eq!(
        workspace.document_tags("legacy-doc").unwrap(),
        ["bug", "design"]
    );

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.add_tag("T-KQ1", "design").unwrap().tags,
        ["design"]
    );
    assert_eq!(
        workspace.document_tags("legacy-doc").unwrap(),
        ["bug", "design"]
    );
}

#[test]
fn expanding_scope_refreshes_a_stale_review_then_applies_and_undoes_atomically() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into(), "task".into()])
        .unwrap();
    let first = workspace
        .create_document(Some("First document"), "")
        .unwrap()
        .id;
    let second = workspace
        .create_document(Some("Second document"), "")
        .unwrap()
        .id;
    for id in [&first, &second] {
        workspace.set_document_tag(id, "bug", true).unwrap();
        workspace.set_document_tag(id, "design", true).unwrap();
    }
    let change = ticketd_core::TicketTagMove {
        destination: ticketd_core::TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: [
                ticketd_core::TagCollection::Tickets,
                ticketd_core::TagCollection::Documents,
            ]
            .into_iter()
            .collect(),
        },
        tags: vec![],
    };
    let stale = workspace.preview_ticket_tag_move(&change).unwrap();
    assert_eq!(stale.affected_documents, 2);
    assert_eq!(stale.conflicts.len(), 2);
    workspace.set_document_tag(&second, "task", true).unwrap();
    let request = |preview: &ticketd_core::TicketTagMovePreview, choices| {
        ticketd_core::WriteRequest::ApplyTicketTagMove {
            change: change.clone(),
            basis: preview.basis.clone(),
            choices,
        }
    };
    assert!(matches!(
        workspace.write(Some("scope-change"), request(&stale, vec![])),
        Err(ticketd_core::Error::TicketTagMoveReviewChanged)
    ));
    let current = workspace.preview_ticket_tag_move(&change).unwrap();
    assert_ne!(current.basis, stale.basis);
    let choices: Vec<_> = current
        .conflicts
        .iter()
        .map(|item| ticketd_core::TicketTagMoveChoice {
            reference: item.reference.clone(),
            tag_id: item
                .candidates
                .iter()
                .find(|tag| tag.name == "design")
                .unwrap()
                .id
                .clone(),
        })
        .collect();
    assert!(matches!(
        workspace.write(
            Some("scope-change"),
            request(&current, vec![choices[0].clone()])
        ),
        Err(ticketd_core::Error::InvalidTicketTagMoveChoices)
    ));
    assert_eq!(workspace.document_tags(&first).unwrap(), ["bug", "design"]);
    assert_eq!(
        workspace.document_tags(&second).unwrap(),
        ["bug", "design", "task"]
    );
    workspace
        .write(Some("scope-change"), request(&current, choices.clone()))
        .unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.document_tags(&first).unwrap(), ["design"]);
    assert_eq!(workspace.document_tags(&second).unwrap(), ["design"]);
    let current_vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    assert_eq!(
        current_vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == "design")
            .unwrap()
            .document_usage_count,
        2
    );
    assert!(current_vocabulary.groups[0].applies_to(ticketd_core::TagCollection::Documents));
    workspace.set_document_tag(&first, "urgent", true).unwrap();
    workspace
        .write(
            Some("undo-scope"),
            ticketd_core::WriteRequest::UndoTicketTagMove {
                move_request_id: "scope-change".into(),
            },
        )
        .unwrap();
    assert_eq!(
        workspace.document_tags(&first).unwrap(),
        ["bug", "design", "urgent"]
    );
    assert_eq!(
        workspace.document_tags(&second).unwrap(),
        ["bug", "design", "task"]
    );
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().groups, [group]);
    assert!(matches!(
        workspace.write(Some("scope-change-again"), request(&current, choices)),
        Ok(ticketd_core::WriteResult::TicketTagMove(_))
    ));
    workspace.set_document_tag(&first, "task", true).unwrap();
    assert!(matches!(
        workspace.write(Some("unsafe-undo"), ticketd_core::WriteRequest::UndoTicketTagMove {
            move_request_id: "scope-change-again".into(),
        }),
        Err(ticketd_core::Error::TicketTagMoveUndoChanged(message)) if message.contains("First document")
    ));
    assert_eq!(workspace.document_tags(&first).unwrap(), ["task", "urgent"]);
    workspace.set_document_tag(&first, "design", true).unwrap();
    assert!(matches!(
        workspace.write(Some("undo after round trip"), ticketd_core::WriteRequest::UndoTicketTagMove {
            move_request_id: "scope-change-again".into(),
        }),
        Err(ticketd_core::Error::TicketTagMoveUndoChanged(message)) if message.contains("First document")
    ));
    assert_eq!(
        workspace.document_tags(&first).unwrap(),
        ["design", "urgent"]
    );
}

#[test]
fn files_scope_applies_to_a_file_identity_and_membership_review_keeps_ticket_tags() {
    use std::collections::BTreeSet;
    use ticketd_core::{
        Error, TagCollection, TicketTagMove, TicketTagMoveChoice, TicketTagMoveDestination,
        TicketTagMoveTag, WriteRequest,
    };

    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let scope = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: BTreeSet::from([TagCollection::Files]),
        },
        tags: vec![],
    };
    let apply = |change: TicketTagMove, basis: String, choices| WriteRequest::ApplyTicketTagMove {
        change,
        basis,
        choices,
    };
    let preview = workspace.preview_ticket_tag_move(&scope).unwrap();
    workspace
        .write(Some("files only"), apply(scope, preview.basis, vec![]))
        .unwrap();
    let ticket = workspace.create_ticket("First").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    workspace.add_tag(&ticket.reference, "design").unwrap();

    let file = workspace
        .import_attachment_bytes("first-revision", "review.png", b"first", |_, _| true)
        .unwrap();
    workspace
        .set_attachment_tag(&file.id, "design", true)
        .unwrap();
    workspace.set_attachment_tag(&file.id, "bug", true).unwrap();
    let vocab = workspace.ticket_tag_vocabulary().unwrap();
    let tag = |name: &str| vocab.tags.iter().find(|tag| tag.name == name).unwrap();
    assert_eq!(tag("bug").file_usage_count, 1);
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Group {
            id: group.id.clone(),
        },
        tags: vec![TicketTagMoveTag {
            id: tag("design").id.clone(),
            group_id: None,
        }],
    };
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    assert_eq!(preview.affected_files, 1);
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].collection, TagCollection::Files);
    assert_eq!(preview.conflicts[0].title, "review.png");
    let pick = TicketTagMoveChoice {
        reference: preview.conflicts[0].reference.clone(),
        tag_id: tag("design").id.clone(),
    };
    workspace
        .write(
            Some("organize file tags"),
            apply(change, preview.basis, vec![pick]),
        )
        .unwrap();
    assert_eq!(workspace.attachment_tags(&file.id).unwrap(), ["design"]);
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug", "design"]
    );
    workspace
        .write(
            Some("undo membership"),
            WriteRequest::UndoTicketTagMove {
                move_request_id: "organize file tags".into(),
            },
        )
        .unwrap();
    assert_eq!(
        workspace.attachment_tags(&file.id).unwrap(),
        ["bug", "design"]
    );
    workspace
        .set_attachment_tag(&file.id, "urgent", true)
        .unwrap();
    let cleared = workspace
        .set_attachment_tag_group_value(&file.id, &group.id, Some(&tag("bug").id), None)
        .unwrap();
    assert_eq!(cleared, ["design", "urgent"]);
    assert!(matches!(
        workspace.set_attachment_tag_group_value(&file.id, &group.id, Some(&tag("bug").id), None),
        Err(Error::TicketTagGroupValueChanged(_))
    ));
    workspace.quarantine_attachment(&file.id).unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.attachment_tags(&file.id).unwrap(),
        ["design", "urgent"]
    );
    workspace.restore_attachment(&file.id).unwrap();
    let revision = workspace
        .import_attachment_bytes("second-revision", "review.png", b"second", |_, _| true)
        .unwrap();
    assert_ne!(file.id, revision.id);
    assert!(workspace.attachment_tags(&revision.id).unwrap().is_empty());
}

#[test]
#[allow(clippy::unwrap_used)]
fn ordinary_ticket_tags_in_a_files_only_group_do_not_block_undo() {
    use ticketd_core::{TagCollection, TicketTagMove, TicketTagMoveDestination, TicketTagMoveTag};

    let directory = tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let group = workspace
        .create_ticket_tag_group("Phase", &["design".into()])
        .unwrap();
    set_scope(
        &mut workspace,
        "files scope",
        &group.id,
        TagCollection::Files,
    );
    let ticket = workspace.create_ticket("Keep both tags").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let tag = workspace
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    apply_move(
        &mut workspace,
        "move bug",
        TicketTagMove {
            destination: TicketTagMoveDestination::Group { id: group.id },
            tags: vec![TicketTagMoveTag {
                id: tag.id,
                group_id: None,
            }],
        },
        None,
    );

    workspace.add_tag(&ticket.reference, "design").unwrap();
    workspace
        .write(
            Some("undo move"),
            ticketd_core::WriteRequest::UndoTicketTagMove {
                move_request_id: "move bug".into(),
            },
        )
        .unwrap();
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug", "design"]
    );
    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    assert!(
        vocabulary
            .tags
            .iter()
            .any(|tag| tag.name == "bug" && tag.group_id.is_none())
    );
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_document_or_file_source_group_clear_blocks_move_undo_even_without_overlap() {
    use ticketd_core::{
        Error, TagCollection, TicketTagMove, TicketTagMoveDestination, TicketTagMoveTag,
        WriteRequest,
    };

    for (collection, overlap, edited) in [
        (TagCollection::Documents, true, true),
        (TagCollection::Files, true, true),
        (TagCollection::Files, true, false),
        (TagCollection::Documents, false, true),
        (TagCollection::Files, false, true),
        (TagCollection::Files, false, false),
    ] {
        let directory = tempdir().unwrap();
        let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
        let source = workspace
            .create_ticket_tag_group("Source", &["bug".into(), "chore".into()])
            .unwrap();
        let destination = workspace
            .create_ticket_tag_group("Destination", &["design".into()])
            .unwrap();
        set_scope(&mut workspace, "source scope", &source.id, collection);
        set_scope(
            &mut workspace,
            "destination scope",
            &destination.id,
            collection,
        );
        let item_id = if collection == TagCollection::Documents {
            workspace.create_document(Some("Review"), "").unwrap().id
        } else {
            workspace
                .import_attachment_bytes("upload", "review.txt", b"review", |_, _| true)
                .unwrap()
                .id
        };
        let set_tag = |workspace: &mut Workspace, tag, present| {
            if collection == TagCollection::Documents {
                workspace.set_document_tag(&item_id, tag, present).unwrap();
            } else {
                workspace
                    .set_attachment_tag(&item_id, tag, present)
                    .unwrap();
            }
        };
        let saved_tags = |workspace: &Workspace| {
            if collection == TagCollection::Documents {
                workspace.document_tags(&item_id).unwrap()
            } else {
                workspace.attachment_tags(&item_id).unwrap()
            }
        };
        set_tag(&mut workspace, "bug", true);
        if overlap {
            set_tag(&mut workspace, "design", true);
        }
        let tag = workspace
            .ticket_tag_vocabulary()
            .unwrap()
            .tags
            .into_iter()
            .find(|tag| tag.name == "bug")
            .unwrap();
        apply_move(
            &mut workspace,
            "move bug",
            TicketTagMove {
                destination: TicketTagMoveDestination::Group { id: destination.id },
                tags: vec![TicketTagMoveTag {
                    id: tag.id,
                    group_id: Some(source.id),
                }],
            },
            overlap.then_some("design"),
        );
        let moved = if overlap { "design" } else { "bug" };
        assert_eq!(saved_tags(&workspace), [moved]);
        if edited {
            set_tag(&mut workspace, "chore", true);
            set_tag(&mut workspace, "chore", false);
        } else {
            set_tag(&mut workspace, "independent", true);
        }
        let undo = workspace.write(
            Some("undo move"),
            WriteRequest::UndoTicketTagMove {
                move_request_id: "move bug".into(),
            },
        );
        if edited {
            assert!(
                matches!(undo, Err(Error::TicketTagMoveUndoChanged(_))),
                "{collection:?} {undo:?}"
            );
            assert_eq!(saved_tags(&workspace), [moved]);
        } else {
            undo.unwrap();
            let expected = if overlap {
                vec!["bug", "design", "independent"]
            } else {
                vec!["bug", "independent"]
            };
            assert_eq!(saved_tags(&workspace), expected);
        }
    }
}

fn set_scope(
    workspace: &mut Workspace,
    request_id: &str,
    group_id: &str,
    collection: ticketd_core::TagCollection,
) {
    apply_move(
        workspace,
        request_id,
        ticketd_core::TicketTagMove {
            destination: ticketd_core::TicketTagMoveDestination::Scope {
                id: group_id.into(),
                scope: [collection].into_iter().collect(),
            },
            tags: Vec::new(),
        },
        None,
    );
}

#[allow(clippy::unwrap_used)]
fn apply_move(
    workspace: &mut Workspace,
    request_id: &str,
    change: ticketd_core::TicketTagMove,
    keep: Option<&str>,
) {
    use ticketd_core::{TicketTagMoveChoice, WriteRequest};

    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    let choices = keep
        .map(|name| {
            let conflict = &preview.conflicts[0];
            TicketTagMoveChoice {
                reference: conflict.reference.clone(),
                tag_id: conflict
                    .candidates
                    .iter()
                    .find(|tag| tag.name == name)
                    .unwrap()
                    .id
                    .clone(),
            }
        })
        .into_iter()
        .collect();
    workspace
        .write(
            Some(request_id),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices,
            },
        )
        .unwrap();
}

#[test]
fn a_pre_scope_move_cannot_rejoin_a_group_whose_scope_has_expanded() {
    use std::collections::BTreeSet;
    use ticketd_core::{
        Error, TagCollection, TicketTagMove, TicketTagMoveDestination, WriteRequest,
    };

    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 115).unwrap();
    let legacy = rusqlite::Connection::open(&path).unwrap();
    legacy
        .execute_batch(
            "INSERT INTO entities (id, kind) VALUES ('legacy-doc', 'document');
             INSERT INTO documents (id, title, body) VALUES ('legacy-doc', 'Notes', '');
             INSERT INTO tags (name) VALUES ('bug'), ('design');
             INSERT INTO ticket_tag_groups (id, name, name_key) VALUES ('type', 'Type', 'type');
             INSERT INTO ticket_tag_definitions (tag_name, id, group_id)
                 VALUES ('bug', 'bug-id', NULL), ('design', 'design-id', 'type');
             INSERT INTO document_tags (document_id, tag_name)
                 VALUES ('legacy-doc', 'bug'), ('legacy-doc', 'design');
             INSERT INTO ticket_tag_move_guards (receipt_id, scope, tag_or_group_id, ticket_id)
                 VALUES ('legacy-guard', 'membership', 'bug-id', '');",
        )
        .unwrap();
    // This is the v115 write outcome, before a receipt carried collection scopes.
    legacy
        .execute(
            "INSERT INTO request_outcomes (id, request, outcome) VALUES (?1, ?2, ?3)",
            [
                "legacy-move",
                r#"{"operation":"apply_ticket_tag_move","change":{"destination":{"kind":"other_tags"},"tags":[{"id":"bug-id","group_id":"type"}]},"basis":"reviewed","choices":[]}"#,
                r#"{"kind":"ticket_tag_move","value":{"destination_name":"Other tags","affected_tickets":0,"changed_tickets":0,"group_id":null,"created_group":null,"moved_tags":[{"id":"bug-id","group_id":"type"}],"created_tags":[],"assignments":[],"receipt_id":"legacy-guard"}}"#,
            ],
        )
        .unwrap();
    drop(legacy);

    let mut workspace = Workspace::open(&path).unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: "type".into(),
            scope: BTreeSet::from([TagCollection::Tickets, TagCollection::Documents]),
        },
        tags: vec![],
    };
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    assert!(preview.conflicts.is_empty());
    workspace
        .write(
            Some("expand scope"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![],
            },
        )
        .unwrap();
    assert!(matches!(
        workspace.write(Some("undo legacy move"), WriteRequest::UndoTicketTagMove { move_request_id: "legacy-move".into() }),
        Err(Error::TicketTagMoveUndoChanged(message)) if message.contains("scope changed")
    ));
    assert_eq!(
        workspace.document_tags("legacy-doc").unwrap(),
        ["bug", "design"]
    );
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().tags[0].group_id,
        None
    );
}

#[test]
fn a_stale_ordinary_assignment_does_not_overwrite_or_clear_a_group_choice() {
    use std::collections::BTreeSet;
    use ticketd_core::{
        Error, TagCollection, TicketTagMove, TicketTagMoveDestination, WriteRequest,
    };

    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut picker = Workspace::open(&path).unwrap();
    let group = picker
        .create_ticket_tag_group("Phase", &["started".into(), "done".into()])
        .unwrap();
    let document = picker.create_document(Some("Release notes"), "").unwrap();
    let file = picker
        .import_attachment_bytes("file", "preview.png", b"file", |_, _| true)
        .unwrap();
    picker
        .set_document_ordinary_tag(&document.id, "started", true)
        .unwrap();
    picker
        .set_attachment_ordinary_tag(&file.id, "started", true)
        .unwrap();

    let mut other = Workspace::open(&path).unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id,
            scope: BTreeSet::from([
                TagCollection::Tickets,
                TagCollection::Documents,
                TagCollection::Files,
            ]),
        },
        tags: vec![],
    };
    let preview = other.preview_ticket_tag_move(&change).unwrap();
    other
        .write(
            Some("add document and file scope"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![],
            },
        )
        .unwrap();

    for (tag, present) in [(" DONE ", true), ("started", false)] {
        assert!(matches!(
            picker.set_document_ordinary_tag(&document.id, tag, present),
            Err(Error::TagBecameGroupChoice)
        ));
        assert!(matches!(
            picker.set_attachment_ordinary_tag(&file.id, tag, present),
            Err(Error::TagBecameGroupChoice)
        ));
    }
    assert_eq!(picker.document_tags(&document.id).unwrap(), ["started"]);
    assert_eq!(picker.attachment_tags(&file.id).unwrap(), ["started"]);

    picker
        .set_document_ordinary_tag(&document.id, "review", true)
        .unwrap();
    picker
        .set_attachment_ordinary_tag(&file.id, "review", true)
        .unwrap();
    picker.set_document_tag(&document.id, "done", true).unwrap();
    picker.set_attachment_tag(&file.id, "done", true).unwrap();
    assert_eq!(
        picker.document_tags(&document.id).unwrap(),
        ["done", "review"]
    );
    assert_eq!(
        picker.attachment_tags(&file.id).unwrap(),
        ["done", "review"]
    );
}
