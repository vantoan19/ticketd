use tempfile::tempdir;
use ticketd_core::{BatchOperation, FailureKind, TicketChange, Workspace};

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
fn tag_appearance_and_group_looks_persist_without_changing_ticket_assignments() {
    use ticketd_core::{TicketTagColor, TicketTagLook};

    let root = tempdir().unwrap();
    let path = root.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let first = workspace.create_ticket("First bug").unwrap();
    let second = workspace.create_ticket("Second bug").unwrap();
    workspace.add_tag(&first.reference, "bug").unwrap();
    workspace.add_tag(&second.reference, "bug").unwrap();
    let initial = workspace.ticket_tag_vocabulary().unwrap();
    let bug = &initial.tags[0];
    assert_eq!(initial.other_look, TicketTagLook::Dot);
    assert_eq!(initial.groups[0].look, TicketTagLook::Tint);
    assert_eq!(bug.color, TicketTagColor::Neutral);
    assert_eq!(bug.description, None);
    assert_eq!(bug.usage_count, 2);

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
    create_workspace_at_format_version(&path, 108).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let ticket = workspace.create_ticket("A classified ticket").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    assert_eq!(tag.icon, None);

    let glyph = TicketTagIcon::Builtin {
        glyph: TicketTagGlyph::Bug,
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
