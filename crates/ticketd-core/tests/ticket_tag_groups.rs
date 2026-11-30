use tempfile::tempdir;
use ticketd_core::{
    BatchOperation, Error, FailureKind, TicketChange, TicketTagGroupSelection, Workspace,
    WriteRequest, WriteResult,
};

#[path = "support/old_workspace.rs"]
mod old_workspace;

#[test]
fn adding_a_tag_to_a_group_replays_the_original_result_after_reopening() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace.create_ticket_tag_group("Type", &[]).unwrap();
    let request = |name: &str| WriteRequest::AddTicketTagToGroup {
        group_id: group.id.clone(),
        name: name.into(),
    };
    let result = workspace.write(Some("add-tag"), request(" Bug ")).unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.write(Some("add-tag"), request(" Bug ")).unwrap(),
        result
    );
    assert!(matches!(
        workspace.write(Some("add-tag"), request("bug")),
        Err(Error::RequestConflict(_))
    ));
    assert!(matches!(
        workspace.write(Some("other-add"), request("bug")),
        Err(Error::TicketTagNameTaken(_))
    ));
    let WriteResult::TicketTag(tag) = result else {
        panic!("expected the added ticket tag");
    };
    assert_eq!(tag.name, "bug");
    assert_eq!(tag.group_id.as_deref(), Some(group.id.as_str()));
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().tags, [tag]);
}

#[test]
fn bulk_classification_replaces_and_records_the_value_on_each_ticket() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let design = workspace
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "design")
        .unwrap();
    workspace
        .create_ticket_tag_group("Area", &["desktop".into()])
        .unwrap();
    let typed = workspace.create_ticket("Typed").unwrap().reference;
    let untyped = workspace.create_ticket("Untyped").unwrap().reference;
    workspace.add_tag(&typed, "bug").unwrap();
    workspace.add_tag(&typed, "desktop").unwrap();
    workspace.add_tag(&untyped, "urgent").unwrap();

    let request = || WriteRequest::Batch {
        operations: [&typed, &untyped]
            .into_iter()
            .map(|reference| {
                serde_json::from_value(serde_json::json!({
                    "operation": "change",
                    "ticket": reference,
                    "change": { "set_tag_group": { "group_id": group.id, "tag_id": design.id } },
                }))
                .unwrap()
            })
            .collect(),
    };
    let original = workspace.write(Some("classify"), request()).unwrap();
    assert_eq!(
        workspace.show_ticket(&typed).unwrap().tags,
        ["design", "desktop"]
    );
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    workspace.add_tag(&typed, "bug").unwrap();
    let newer_history = workspace.ticket_history(&typed).unwrap();
    assert_eq!(
        workspace.write(Some("classify"), request()).unwrap(),
        original
    );
    assert_eq!(
        workspace.show_ticket(&typed).unwrap().tags,
        ["bug", "desktop"]
    );
    assert_eq!(workspace.ticket_history(&typed).unwrap(), newer_history);
    assert_eq!(
        workspace.show_ticket(&untyped).unwrap().tags,
        ["design", "urgent"]
    );
    for (reference, previous) in [(&typed, "bug"), (&untyped, "")] {
        let history = workspace.ticket_history(reference).unwrap();
        let transitions: Vec<_> = history
            .iter()
            .filter(|entry| entry.kind == "tag" && entry.to_value == "design")
            .map(|entry| entry.from_value.as_str())
            .collect();
        assert_eq!(transitions, [previous]);
    }
}

#[test]
fn bulk_clearing_a_group_rolls_back_if_the_selection_contains_a_trashed_ticket() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let first = workspace.create_ticket("First").unwrap().reference;
    let second = workspace.create_ticket("Second").unwrap().reference;
    workspace.add_tag(&first, "bug").unwrap();
    workspace.add_tag(&second, "design").unwrap();
    workspace.add_tag(&second, "urgent").unwrap();
    workspace.set_trashed(&second, true, None).unwrap();
    let first_history = workspace.ticket_history(&first).unwrap();

    let operations = || {
        [&first, &second]
            .into_iter()
            .map(|reference| BatchOperation::Change {
                ticket: reference.clone(),
                change: Box::new(TicketChange {
                    set_tag_group: Some(TicketTagGroupSelection {
                        group_id: group.id.clone(),
                        tag_id: None,
                    }),
                    ..TicketChange::default()
                }),
            })
            .collect()
    };
    assert!(matches!(
        workspace.apply_batch(operations()),
        Err(Error::BatchOperation { index: 1, .. })
    ));
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.show_ticket(&first).unwrap().tags, ["bug"]);
    assert_eq!(
        workspace.show_ticket(&second).unwrap().tags,
        ["design", "urgent"]
    );
    assert_eq!(workspace.ticket_history(&first).unwrap(), first_history);
    workspace.set_trashed(&second, false, None).unwrap();
    workspace.apply_batch(operations()).unwrap();
    assert!(workspace.show_ticket(&first).unwrap().tags.is_empty());
    assert_eq!(workspace.show_ticket(&second).unwrap().tags, ["urgent"]);
    let history = workspace.ticket_history(&second).unwrap();
    let clear = history.last().unwrap();
    assert_eq!(
        (
            clear.kind.as_str(),
            clear.from_value.as_str(),
            clear.to_value.as_str()
        ),
        ("tag", "design", "")
    );
}

#[test]
fn a_serialized_batch_requires_the_tag_id_key_to_clear_a_group() {
    let root = tempdir().unwrap();
    let mut workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Fix login").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let mut operation = serde_json::json!({
        "operation": "change",
        "ticket": ticket.reference,
        "change": { "set_tag_group": { "group_id": group.id } }
    });
    if let Ok(operation) = serde_json::from_value(operation.clone()) {
        workspace.apply_batch(vec![operation]).unwrap();
    }
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug"]
    );
    operation["change"]["set_tag_group"]["tag_id"] = serde_json::Value::Null;
    workspace
        .apply_batch(vec![serde_json::from_value(operation).unwrap()])
        .unwrap();
    assert!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .tags
            .is_empty()
    );
}

#[test]
fn a_ticket_keeps_one_value_per_group_across_workspace_reopens() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    workspace
        .add_ticket_tag_to_group(&group.id, "research")
        .unwrap();
    workspace
        .create_ticket_tag_group("Area", &["desktop".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Classify a ticket").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    workspace.add_tag(&ticket.reference, "desktop").unwrap();
    workspace.add_tag(&ticket.reference, "urgent").unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    assert_eq!(vocabulary.groups[0], group);
    let values: Vec<_> = vocabulary
        .tags
        .iter()
        .filter(|tag| tag.group_id.as_deref() == Some(&group.id))
        .map(|tag| tag.name.as_str())
        .collect();
    assert_eq!(values, ["bug", "design", "research"]);
    let saved = workspace.add_tag(&ticket.reference, " DESIGN ").unwrap();
    assert_eq!(saved.tags, ["design", "desktop", "urgent"]);
    let result = workspace
        .apply_batch(vec![BatchOperation::Change {
            ticket: ticket.reference,
            change: Box::new(TicketChange {
                add_tags: vec!["bug".into(), "research".into()],
                ..TicketChange::default()
            }),
        }])
        .unwrap();
    assert_eq!(result[0].tags, ["desktop", "research", "urgent"]);
}

#[test]
fn undo_only_restores_a_group_value_if_the_saved_choice_is_still_current() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into(), "research".into()])
        .unwrap();
    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    let id = |name| {
        vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == name)
            .unwrap()
            .id
            .as_str()
    };
    let reference = workspace
        .create_ticket("Review a classification")
        .unwrap()
        .reference;
    workspace.add_tag(&reference, "bug").unwrap();
    workspace.add_tag(&reference, "urgent").unwrap();

    let saved = workspace
        .set_ticket_tag_group_value(&reference, &group.id, Some(id("bug")), Some(id("design")))
        .unwrap();
    assert_eq!(saved.tags, ["design", "urgent"]);
    let history = workspace.ticket_history(&reference).unwrap();
    let replacement = history.last().unwrap();
    assert_eq!(
        (
            replacement.from_value.as_str(),
            replacement.to_value.as_str()
        ),
        ("bug", "design")
    );
    workspace
        .set_ticket_tag_group_value(
            &reference,
            &group.id,
            Some(id("design")),
            Some(id("design")),
        )
        .unwrap();
    assert_eq!(
        workspace.ticket_history(&reference).unwrap().len(),
        history.len()
    );

    let cleared = workspace
        .set_ticket_tag_group_value(&reference, &group.id, Some(id("design")), None)
        .unwrap();
    assert_eq!(cleared.tags, ["urgent"]);
    workspace
        .set_ticket_tag_group_value(&reference, &group.id, None, Some(id("design")))
        .unwrap();
    let mut other = Workspace::open(&path).unwrap();
    other.add_tag(&reference, "research").unwrap();
    let history_len = other.ticket_history(&reference).unwrap().len();
    let failed = workspace
        .set_ticket_tag_group_value(&reference, &group.id, Some(id("design")), Some(id("bug")))
        .unwrap_err();
    assert_eq!(failed.kind(), FailureKind::Conflict);
    drop((workspace, other));

    let reopened = Workspace::open(&path).unwrap();
    assert_eq!(
        reopened.show_ticket(&reference).unwrap().tags,
        ["research", "urgent"]
    );
    assert_eq!(
        reopened.ticket_history(&reference).unwrap().len(),
        history_len
    );
}

#[test]
fn migrating_flat_tags_keeps_legacy_names_assignments_and_document_tags() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 36).unwrap();
    let legacy = rusqlite::Connection::open(&path).unwrap();
    legacy
        .execute_batch(
            "INSERT INTO tickets (id, title, status) VALUES ('legacy-ticket', 'Keep tags', 'Todo');
         INSERT INTO entities (id, kind) VALUES ('legacy-doc', 'document');
         INSERT INTO documents (id, title, body) VALUES ('legacy-doc', 'Keep tags', '');
         INSERT INTO tags (name) VALUES ('old');
         INSERT INTO ticket_tags (ticket_id, tag_name) VALUES ('legacy-ticket', 'old');
         INSERT INTO document_tags (document_id, tag_name) VALUES ('legacy-doc', 'old');",
        )
        .unwrap();
    drop(legacy);

    let mut workspace = Workspace::open(&path).unwrap();
    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    assert!(vocabulary.groups.is_empty());
    assert_eq!(vocabulary.tags[0].name, "old");
    assert!(vocabulary.tags[0].group_id.is_none());
    assert_eq!(workspace.show_ticket("T-KQ1").unwrap().tags, ["old"]);
    assert!(
        workspace
            .remove_tag("T-KQ1", " OLD ")
            .unwrap()
            .tags
            .is_empty()
    );
    assert_eq!(workspace.document_tags("legacy-doc").unwrap(), ["old"]);

    assert!(
        workspace
            .create_ticket_tag_group("Type", &["bug".into(), " OLD ".into()])
            .is_err()
    );
    let mut expected = vocabulary;
    expected.tags[0].usage_count = 0;
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap(), expected);
    workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    assert!(workspace.create_ticket_tag_group(" type ", &[]).is_err());
    workspace
        .set_document_tag("legacy-doc", "bug", true)
        .unwrap();
    workspace
        .set_document_tag("legacy-doc", "design", true)
        .unwrap();
    assert_eq!(
        workspace.document_tags("legacy-doc").unwrap(),
        ["bug", "design", "old"]
    );
}

#[test]
fn migrating_format_108_preserves_attachment_metadata_and_initializes_ticket_tags() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let bytes = b"existing local snapshot";
    let id = old_workspace::workspace_with_attachment(&path, 108, "report.pdf", bytes);
    let opened_at = "2026-11-01T12:00:00.000Z";
    let legacy = rusqlite::Connection::open(&path).unwrap();
    legacy
        .execute(
            "INSERT INTO attachment_opens (attachment_id, last_opened_at) VALUES (?1, ?2)",
            [&id, opened_at],
        )
        .unwrap();
    legacy
        .execute(
            "INSERT INTO attachment_pdf_pages (attachment_id, pages) VALUES (?1, 7)",
            [&id],
        )
        .unwrap();
    legacy
        .execute("INSERT INTO tags (name) VALUES ('legacy')", [])
        .unwrap();
    drop(legacy);

    let mut workspace = Workspace::open(&path).unwrap();
    let files = workspace.unused_attachments_page(1, 0).unwrap();
    let file = &files[0];
    assert_eq!(file.attachment.id, id);
    assert_eq!(file.pdf_pages, Some(7));
    assert_eq!(file.last_opened_at.as_deref(), Some(opened_at));
    assert!(file.opened);
    assert_eq!(
        std::fs::read(workspace.attachment_open_path(&id).unwrap()).unwrap(),
        bytes
    );

    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    assert_eq!(vocabulary.tags[0].name, "legacy");
    assert!(vocabulary.tags[0].group_id.is_none());
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Track report").unwrap();
    assert_eq!(
        workspace.add_tag(&ticket.reference, "bug").unwrap().tags,
        ["bug"]
    );
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().groups[0].id,
        group.id
    );
}

#[test]
fn migrating_format_109_keeps_the_active_workflow_guide() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 109).unwrap();
    let guide_id = "7e8a3a77-a86d-4e65-8591-4f1a88473fac";
    let legacy = rusqlite::Connection::open(&path).unwrap();
    legacy
        .execute(
            "INSERT INTO entities (id, kind) VALUES (?1, 'document')",
            [guide_id],
        )
        .unwrap();
    legacy
        .execute(
            "INSERT INTO documents (id, title, body, role)
             VALUES (?1, 'Existing guide', 'Keep these instructions.', 'workflow_guide')",
            [guide_id],
        )
        .unwrap();
    legacy
        .execute(
            "UPDATE workspace_instructions SET active_guide_id = ?1",
            [guide_id],
        )
        .unwrap();
    drop(legacy);

    let mut workspace = Workspace::open(&path).unwrap();
    let guide = workspace.active_workflow_guide().unwrap().unwrap();
    assert_eq!(guide.id, guide_id);
    assert_eq!(guide.body, "Keep these instructions.");
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().groups, [group]);
    assert_eq!(workspace.active_workflow_guide().unwrap(), Some(guide));
}

#[test]
fn migrating_format_110_keeps_github_repository_rules_and_refresh_history() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 110).unwrap();
    let repository = "git.example/owner/repo";
    let refreshed_at = "2026-11-01T12:00:00Z";
    let legacy = rusqlite::Connection::open(&path).unwrap();
    legacy
        .execute(
            "INSERT INTO github_repository_rules
                 (repository, host, assignee, labels, revision, saved_at)
             VALUES (?1, 'git.example', 'fixture-user', ?2, 'fixture-revision', ?3)",
            [repository, r#"["support"]"#, refreshed_at],
        )
        .unwrap();
    legacy
        .execute(
            "INSERT INTO github_repository_status (repository, last_refreshed_at) VALUES (?1, ?2)",
            [repository, refreshed_at],
        )
        .unwrap();
    drop(legacy);

    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().groups, [group]);
    let repositories = workspace.github_repositories().unwrap();
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0].rule.repository, repository);
    assert_eq!(
        repositories[0].rule.assignee.as_deref(),
        Some("fixture-user")
    );
    assert_eq!(repositories[0].rule.labels, ["support"]);
    assert_eq!(
        repositories[0].last_refreshed_at.as_deref(),
        Some(refreshed_at)
    );
}

#[test]
fn migrating_format_111_keeps_a_custom_chat_title() {
    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 111).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO chats (id, title, title_is_custom, harness, execution_folder)
             VALUES ('fixture-chat', 'Release planning', 1, 'claude-code', '/work/app')",
            [],
        )
        .unwrap();

    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    assert_eq!(workspace.ticket_tag_vocabulary().unwrap().groups, [group]);
    let chat = workspace.chat("fixture-chat").unwrap();
    assert_eq!(chat.title.as_deref(), Some("Release planning"));
    assert!(chat.title_is_custom);
}

#[test]
fn grouped_filters_match_rows_status_counts_and_continuation_pages() {
    use ticketd_core::{Status, TicketFilter, TicketOrder, TicketPatch, TicketTagGroupFilter};

    let root = tempdir().unwrap();
    let mut workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let kind = workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into(), "research".into()])
        .unwrap();
    let area = workspace
        .create_ticket_tag_group("Area", &["desktop".into(), "cli".into()])
        .unwrap();
    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    let tag_id = |name| {
        vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == name)
            .unwrap()
            .id
            .clone()
    };
    let mut ticket = |title: &str, status: Status, tags: &[&str]| {
        let ticket = workspace.create_ticket(title).unwrap();
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(status),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
        for tag in tags {
            workspace.add_tag(&ticket.reference, tag).unwrap();
        }
        ticket.reference
    };
    let bug = ticket("A bug", Status::Todo, &["bug", "desktop", "ui", "qa"]);
    let design = ticket(
        "A design",
        Status::InReview,
        &["design", "desktop", "ui", "qa"],
    );
    let untyped = ticket("Classify later", Status::Todo, &["desktop", "ui", "qa"]);
    ticket(
        "Different type",
        Status::Todo,
        &["research", "desktop", "ui", "qa"],
    );
    ticket("Different area", Status::Todo, &["bug", "cli", "ui", "qa"]);
    ticket("No area", Status::Todo, &["design", "ui", "qa"]);
    ticket(
        "Missing ordinary tag",
        Status::Todo,
        &["design", "desktop", "ui"],
    );
    let trashed = ticket("Trashed", Status::Todo, &["bug", "desktop", "ui", "qa"]);
    workspace.set_trashed(&trashed, true, None).unwrap();

    let mut filter = TicketFilter {
        tag_groups: vec![
            TicketTagGroupFilter {
                group_id: kind.id,
                tag_ids: vec![tag_id("bug"), tag_id("design")],
                include_empty: false,
            },
            TicketTagGroupFilter {
                group_id: area.id,
                tag_ids: vec![tag_id("desktop")],
                include_empty: false,
            },
        ],
        tags: vec!["ui".into(), "qa".into()],
        order: TicketOrder::Workflow,
        limit: 1,
        ..TicketFilter::default()
    };
    assert_eq!(workspace.count_tickets(&filter).unwrap().total(), 2);
    assert_eq!(
        workspace.find_ticket_rows(&filter).unwrap()[0].reference,
        design
    );
    filter.offset = 1;
    assert_eq!(
        workspace.find_ticket_rows(&filter).unwrap()[0].reference,
        bug
    );

    filter.tag_groups[0].include_empty = true;
    let counts = workspace.count_tickets(&filter).unwrap();
    assert_eq!((counts.total(), counts.todo, counts.in_review), (3, 2, 1));
    let mut column = TicketFilter {
        status: Some(Status::Todo),
        offset: 0,
        ..filter
    };
    assert_eq!(workspace.count_tickets(&column).unwrap().total(), 2);
    assert_eq!(
        workspace.find_ticket_rows(&column).unwrap()[0].reference,
        untyped
    );
    column.offset = 1;
    assert_eq!(
        workspace.find_ticket_rows(&column).unwrap()[0].reference,
        bug
    );
    column.tag_groups[0].tag_ids.clear();
    column.offset = 0;
    assert_eq!(workspace.count_tickets(&column).unwrap().total(), 1);
    assert_eq!(
        workspace.find_ticket_rows(&column).unwrap()[0].reference,
        untyped
    );
    column.tag_groups[0].include_empty = false;
    assert_eq!(workspace.count_tickets(&column).unwrap().total(), 3);
}

#[test]
fn tag_appearance_and_group_looks_persist_without_changing_ticket_assignments() {
    use ticketd_core::{TicketFilter, TicketTagColor, TicketTagLook};

    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let first = workspace.create_ticket("First bug").unwrap();
    let second = workspace.create_ticket("Second bug").unwrap();
    workspace.create_ticket("Unclassified").unwrap();
    workspace.add_tag(&first.reference, "bug").unwrap();
    workspace.add_tag(&second.reference, "bug").unwrap();
    let initial = workspace.ticket_tag_vocabulary().unwrap();
    let bug = &initial.tags[0];
    assert_eq!(initial.other_look, TicketTagLook::Dot);
    assert_eq!(initial.groups[0].look, TicketTagLook::Tint);
    assert_eq!(bug.color, TicketTagColor::Neutral);
    assert_eq!(bug.description, None);
    assert_eq!(bug.usage_count, 2);
    let individual = TicketFilter {
        tag_ids: vec![bug.id.clone()],
        ..TicketFilter::default()
    };
    let matching = |workspace: &Workspace| {
        workspace
            .find_ticket_rows(&individual)
            .unwrap()
            .into_iter()
            .map(|ticket| ticket.reference)
            .collect::<Vec<_>>()
    };
    let before = matching(&workspace);
    assert_eq!(before, [second.reference, first.reference.clone()]);

    workspace
        .update_ticket_tag_color(&bug.id, TicketTagColor::Red)
        .unwrap();
    workspace
        .update_ticket_tag_description(&bug.id, Some("  A broken behavior  "))
        .unwrap();
    assert!(
        workspace
            .update_ticket_tag_description(&bug.id, Some("Two\nlines"))
            .is_err()
    );
    workspace
        .update_ticket_tag_look(Some(&group.id), TicketTagLook::Outline)
        .unwrap();
    workspace
        .update_ticket_tag_look(None, TicketTagLook::Solid)
        .unwrap();
    drop(workspace);

    let workspace = Workspace::open(&path).unwrap();
    let saved = workspace.ticket_tag_vocabulary().unwrap();
    assert_eq!(saved.groups[0].look, TicketTagLook::Outline);
    assert_eq!(saved.other_look, TicketTagLook::Solid);
    assert_eq!(saved.tags[0].color, TicketTagColor::Red);
    assert_eq!(
        saved.tags[0].description.as_deref(),
        Some("A broken behavior")
    );
    assert_eq!(saved.tags[0].usage_count, 2);
    assert_eq!(matching(&workspace), before);
    assert_eq!(
        workspace.show_ticket(&first.reference).unwrap().tags,
        ["bug"]
    );
}

#[test]
fn tag_icons_survive_an_upgrade_and_reopen_and_export_with_the_tag() {
    use ticketd_core::{TicketTagGlyph, TicketTagIcon, create_workspace_at_format_version};

    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    create_workspace_at_format_version(&path, 113).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let ticket = workspace.create_ticket("A classified ticket").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    assert_eq!(tag.icon, None);

    let glyph = TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::new("bug").unwrap(),
    };
    workspace
        .update_ticket_tag_icon(&tag.id, Some(&glyph))
        .unwrap();
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().tags[0].icon,
        Some(glyph)
    );

    let image = TicketTagIcon::Image {
        png: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8CVAsIADqUC2zXyb1QAAAAASUVORK5CYII=".into(),
    };
    workspace
        .update_ticket_tag_icon(&tag.id, Some(&image))
        .unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    let saved = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    assert_eq!(saved.icon.as_ref(), Some(&image));
    let export = workspace.export().unwrap();
    let exported_icon: TicketTagIcon = serde_json::from_str(
        export["ticket_tag_definitions"][0]["icon"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(exported_icon, image);

    let invalid_images = [
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+K",
        "iVBORw0KGgoAAAANSUhEUgAAAGEAAAABCAYAAADO8sD5AAAAEUlEQVR4nGP4z8CVMooHFgMAcWCKTvnjzAAAAAAASUVORK5CYII=",
    ];
    for png in invalid_images {
        let invalid = TicketTagIcon::Image { png: png.into() };
        assert!(
            workspace
                .update_ticket_tag_icon(&tag.id, Some(&invalid))
                .is_err()
        );
    }
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().tags[0].icon,
        Some(image)
    );
    workspace.update_ticket_tag_icon(&tag.id, None).unwrap();
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().tags[0].icon,
        None
    );
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug"]
    );
}

#[test]
fn a_tag_icon_accepts_any_snake_case_glyph_name_and_rejects_anything_else() {
    use ticketd_core::{TicketTagGlyph, TicketTagIcon};

    let root = tempdir().unwrap();
    let mut workspace = Workspace::open(root.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("A classified ticket").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);

    let unknown = TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::new("satellite_dish_2").unwrap(),
    };
    workspace
        .update_ticket_tag_icon(&tag.id, Some(&unknown))
        .unwrap();
    assert_eq!(
        workspace.ticket_tag_vocabulary().unwrap().tags[0].icon,
        Some(unknown)
    );

    let longest = "a".repeat(64);
    assert!(TicketTagGlyph::new(&longest).is_ok());
    for malformed in [
        "",
        "Bug",
        "pen-tool",
        "pen tool",
        "bug
",
        "café",
        &"a".repeat(65),
    ] {
        assert!(TicketTagGlyph::new(malformed).is_err(), "{malformed:?}");
        let json = format!(r#"{{"kind":"builtin","glyph":{malformed:?}}}"#);
        assert!(serde_json::from_str::<TicketTagIcon>(&json).is_err());
    }
}
