//! A Project's fields and the values its tickets hold.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use ticketd_core::{
    AgentChanges, Error, FieldType, MarkdownExportSource, ProjectFieldEdit, StatusPlace, SyncKind,
    SyncRecord, SyncValue, Ticket, TicketFilter, TicketPatch, TicketTagColor, Workspace,
    WorkspaceFieldDelete,
    sync::{
        SyncChoice, SyncNoticeKind, SyncResolution,
        remote::{RemoteKey, RemoteKind, RemoteStorage},
    },
};

use crate::support::sync_desks::Devices;

struct World {
    dir: tempfile::TempDir,
    workspace: Workspace,
    project: String,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    let project = workspace
        .create_project("Press kit", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    World {
        dir,
        workspace,
        project,
    }
}

fn add(workspace: &mut Workspace, project: &str, name: &str, kind: FieldType) -> String {
    workspace
        .add_project_field(project, name, kind, false, &[], None)
        .unwrap()
        .into_iter()
        .find(|field| field.name == name)
        .unwrap()
        .id
}

fn values(given: &[(&str, Value)]) -> BTreeMap<String, Value> {
    given
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

fn set(given: &[(&str, Value)]) -> TicketPatch {
    TicketPatch {
        fields: values(given),
        ..TicketPatch::default()
    }
}

fn shown(ticket: &Ticket) -> Vec<(String, Value)> {
    ticket
        .fields
        .iter()
        .map(|field| (field.name.clone(), field.value.clone()))
        .collect()
}

fn is(expected: &[(&str, Value)]) -> Vec<(String, Value)> {
    expected
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

#[test]
fn promotion_keeps_the_definition_values_and_other_project_placement() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, &world.project);
    let other_checkout = tempfile::tempdir().unwrap();
    let other = workspace
        .create_project("Studio", other_checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let field = add(workspace, project, "Channel", FieldType::Single);
    let print = option(workspace, project, "Channel", "Print");
    workspace
        .edit_project_field(
            project,
            &field,
            ProjectFieldEdit {
                on_cards: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    let export = workspace.export().unwrap();
    let source_row = export["project_fields"][0]["id"].as_str().unwrap();
    let stale = workspace
        .export_sync_record(SyncKind::ProjectField, source_row)
        .unwrap();
    assert!(stale.to_markdown().contains("\nformat: 1\n"));
    let mut stale_definition = workspace
        .export_sync_record(SyncKind::TicketField, &field)
        .unwrap();
    let mut stale_option = workspace
        .export_sync_record(SyncKind::TicketFieldOption, &print)
        .unwrap();
    workspace
        .add_workspace_field("Due date", FieldType::Date, false, &[], None)
        .unwrap();
    workspace
        .move_project_field(project, &field, StatusPlace::Before("Due date"))
        .unwrap();
    let unrelated = add(workspace, &other, "Notes", FieldType::Text);
    workspace
        .add_existing_project_field(
            &other,
            &field,
            false,
            &["bug".into()],
            Some(StatusPlace::After("Notes")),
        )
        .unwrap();
    let original = workspace
        .project_fields(&other)
        .unwrap()
        .into_iter()
        .find(|candidate| candidate.id == field)
        .unwrap();
    let original_project_ticket = workspace
        .create_ticket_with_fields(
            "Print the brochure",
            Some(project),
            None,
            values(&[("Channel", json!("Print"))]),
        )
        .unwrap();
    let original_other_ticket = workspace
        .create_ticket_with_fields(
            "Print the proposal",
            Some(&other),
            None,
            values(&[("Channel", json!("Print"))]),
        )
        .unwrap();

    let promoted = workspace.promote_project_field(project, &field).unwrap();
    assert_eq!(promoted.id, field);
    assert!(promoted.workspace && promoted.on_cards);
    assert!(promoted.types.is_empty());
    assert_eq!(promoted.options[0].id, print);
    assert_eq!(workspace.workspace_fields().unwrap()[0].id, field);
    let protected = workspace
        .export_sync_record(SyncKind::ProjectField, source_row)
        .unwrap()
        .to_markdown();
    assert!(protected.contains("\nformat: 21\n"), "{protected}");
    assert!(protected.contains("\ninherited: true\n"), "{protected}");
    for legacy in [&mut stale_definition, &mut stale_option] {
        assert!(legacy.to_markdown().contains("\nformat: 1\n"));
        let newer = workspace
            .export_sync_record(legacy.kind, &legacy.id)
            .unwrap()
            .to_markdown();
        assert!(newer.contains("\nformat: 21\n"), "{newer}");
        legacy
            .fields
            .insert("name".into(), SyncValue::Text("Stale rename".into()));
        assert!(workspace.apply_sync_record(legacy).is_err());
    }
    assert!(
        workspace
            .export_sync_record(SyncKind::TicketField, &unrelated)
            .unwrap()
            .to_markdown()
            .contains("\nformat: 1\n")
    );
    assert_eq!(workspace.workspace_fields().unwrap()[0].name, "Channel");
    assert_eq!(
        workspace.workspace_fields().unwrap()[0].options[0].name,
        "Print"
    );
    let inherited = workspace
        .project_fields(&other)
        .unwrap()
        .into_iter()
        .find(|candidate| candidate.id == field)
        .unwrap();
    assert!(inherited.workspace);
    assert_eq!(
        (inherited.position, inherited.on_cards, inherited.types),
        (original.position, original.on_cards, original.types)
    );
    for ticket in [&original_project_ticket, &original_other_ticket] {
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().fields,
            ticket.fields
        );
    }
    let unlinked = workspace
        .create_ticket_with_fields(
            "Print the flyer",
            None,
            None,
            values(&[("Channel", json!("Print"))]),
        )
        .unwrap();
    assert_eq!(unlinked.fields[0].value["id"], print);
    let old_compatible = workspace
        .export_sync_record(SyncKind::Ticket, &original_project_ticket.id)
        .unwrap()
        .to_markdown();
    assert!(
        old_compatible.contains("\nformat: 20\n"),
        "{old_compatible}"
    );
    let mut unrelated_edit = SyncRecord::parse(&old_compatible).unwrap();
    unrelated_edit.fields.insert(
        "title".into(),
        SyncValue::Text("Book the brochure print".into()),
    );
    workspace.apply_sync_record(&unrelated_edit).unwrap();
    assert_eq!(
        workspace
            .show_ticket(&original_project_ticket.reference)
            .unwrap()
            .fields,
        original_project_ticket.fields
    );
    let mut all = TicketFilter::default();
    workspace
        .filter_field(&mut all, "Channel", "Print")
        .unwrap();
    workspace.sort_tickets(&mut all, "Channel", false).unwrap();
    assert_eq!(workspace.find_tickets(&all).unwrap().len(), 3);
    workspace.delete_workspace_field(&field).unwrap();
    assert!(workspace.apply_sync_record(&stale).is_err());
    assert!(
        workspace
            .project_fields(&other)
            .unwrap()
            .iter()
            .all(|candidate| candidate.id != field)
    );
    assert!(
        workspace
            .show_ticket(&original_other_ticket.reference)
            .unwrap()
            .fields
            .is_empty()
    );
    workspace.restore_workspace_field(&field).unwrap();
    assert_eq!(
        workspace
            .show_ticket(&original_other_ticket.reference)
            .unwrap()
            .fields,
        original_other_ticket.fields
    );
    let backup = world.dir.path().join("promoted-backup.sqlite3");
    let restored = world.dir.path().join("promoted-restored.sqlite3");
    workspace.backup(&backup).unwrap();
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(restored.workspace_fields().unwrap()[0].id, field);
    assert_eq!(
        restored.show_ticket(&unlinked.reference).unwrap().fields,
        unlinked.fields
    );
    let markdown = restored
        .ticket_export_markdown(&unlinked.reference)
        .unwrap();
    assert!(markdown.contains("\"Channel\": \"Print\""), "{markdown}");
}

#[test]
fn a_removed_field_in_an_archived_project_blocks_promotion() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, &world.project);
    let checkout = tempfile::tempdir().unwrap();
    let archived = workspace
        .create_project("Archived studio", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let source = add(workspace, project, "Area", FieldType::Text);
    let other = add(workspace, &archived, "area", FieldType::Number);
    workspace.delete_project_field(&archived, &other).unwrap();
    workspace.set_project_archived(&archived, true).unwrap();
    let before = workspace.export().unwrap();
    let error = workspace
        .promote_project_field(project, &source)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Archived studio"), "{error}");
    assert_eq!(
        workspace.export().unwrap()["project_fields"],
        before["project_fields"]
    );
    assert_eq!(
        workspace.export().unwrap()["ticket_fields"],
        before["ticket_fields"]
    );
}

#[test]
fn a_late_private_placement_never_revives_a_deleted_promoted_field() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let source_checkout = tempfile::tempdir().unwrap();
    let late_checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let source = desk
        .create_project("Press kit", source_checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let late = desk
        .create_project("Studio", late_checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    desk.create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let field = add(desk, &source, "Area", FieldType::Single);
    let studio = option(desk, &source, "Area", "Studio");
    settle(&mut devices);
    let laptop = &mut devices.workspaces[1];
    laptop
        .add_existing_project_field(&late, &field, true, &["bug".into()], None)
        .unwrap();
    let late_ticket = laptop
        .create_ticket_with_fields(
            "Film in studio",
            Some(&late),
            None,
            values(&[("Area", json!("Studio"))]),
        )
        .unwrap();
    devices.workspaces[0]
        .promote_project_field(&source, &field)
        .unwrap();
    devices.workspaces[0]
        .delete_workspace_field(&field)
        .unwrap();
    settle(&mut devices);
    for key in [
        RemoteKey::new(RemoteKind::TicketField, &field),
        RemoteKey::new(RemoteKind::TicketFieldOption, &studio),
    ] {
        let published = String::from_utf8(devices.desks.file(&key).1).unwrap();
        assert!(published.contains("\nformat: 21\n"), "{published}");
    }
    let desk = &mut devices.workspaces[0];
    assert!(desk.workspace_fields().unwrap().is_empty());
    assert!(desk.project_fields(&late).unwrap().is_empty());
    assert!(
        desk.show_ticket(&late_ticket.reference)
            .unwrap()
            .fields
            .is_empty()
    );
    desk.restore_workspace_field(&field).unwrap();
    let restored = desk.project_fields(&late).unwrap();
    assert_eq!(restored[0].id, field);
    assert!(restored[0].workspace && restored[0].on_cards);
    assert_eq!(restored[0].types, ["bug"]);
    assert_eq!(
        desk.project_field_overrides().unwrap()[&late][0].on_cards,
        Some(true)
    );
    desk.edit_project_field(
        &late,
        &field,
        ProjectFieldEdit {
            on_cards: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        let rows = workspace.project_fields(&late).unwrap();
        assert!(rows[0].workspace && !rows[0].on_cards);
        assert_eq!(rows[0].types, ["bug"]);
        assert_eq!(
            workspace
                .show_ticket(&late_ticket.reference)
                .unwrap()
                .fields,
            late_ticket.fields
        );
    }
}

#[test]
fn a_legacy_edit_that_arrives_before_promotion_is_published_needs_review() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Campaign", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let field = add(desk, &project, "Channel", FieldType::Single);
    let option = option(desk, &project, "Channel", "Print");
    settle(&mut devices);
    devices.workspaces[0]
        .promote_project_field(&project, &field)
        .unwrap();

    let stale_records = [
        (
            RemoteKind::TicketField,
            SyncKind::TicketField,
            &field,
            "Channel",
            "Legacy channel",
        ),
        (
            RemoteKind::TicketFieldOption,
            SyncKind::TicketFieldOption,
            &option,
            "Print",
            "Legacy print",
        ),
    ];
    for (kind, _, id, _, rename) in stale_records {
        let key = RemoteKey::new(kind, id);
        let file = String::from_utf8(devices.desks.file(&key).1).unwrap();
        assert!(file.contains("\nformat: 1\n"), "{file}");
        let mut legacy = SyncRecord::parse(&file).unwrap();
        legacy
            .fields
            .insert("name".into(), SyncValue::Text(rename.into()));
        edit_stored(&devices, &key, &legacy.to_markdown());
    }
    settle(&mut devices);
    for (remote_kind, kind, id, original, rename) in stale_records {
        let review = devices.workspaces[0].sync_conflict(kind, id).unwrap();
        let conflict = &review.fields[0];
        assert_eq!(conflict.field, "name");
        assert_eq!(conflict.local, Some(SyncValue::Text(original.into())));
        assert_eq!(conflict.remote, Some(SyncValue::Text(rename.into())));
        let published =
            String::from_utf8(devices.desks.file(&RemoteKey::new(remote_kind, id)).1).unwrap();
        assert!(published.contains("\nformat: 21\n"), "{published}");
        assert!(!published.contains(rename), "{published}");
    }
    for workspace in &devices.workspaces {
        let fields = workspace.workspace_fields().unwrap();
        assert_eq!(fields[0].name, "Channel");
        assert_eq!(fields[0].options[0].name, "Print");
    }
}

#[test]
fn a_new_legacy_option_survives_promotion_in_both_arrival_orders() {
    for promotion_first in [false, true] {
        let mut devices = Devices::new(&["desk", "laptop"]);
        let checkout = tempfile::tempdir().unwrap();
        let desk = &mut devices.workspaces[0];
        let project = desk
            .create_project("Campaign", checkout.path().to_str().unwrap())
            .unwrap()
            .id;
        let field = add(desk, &project, "Channel", FieldType::Single);
        let option = option(desk, &project, "Channel", "Print");
        let mut legacy = desk
            .export_sync_record(SyncKind::TicketFieldOption, &option)
            .unwrap();
        legacy.id = uuid::Uuid::new_v4().to_string();
        legacy
            .fields
            .insert("name".into(), SyncValue::Text("Digital".into()));
        let file = legacy.to_markdown();
        assert!(file.contains("\nformat: 1\n"), "{file}");
        let key = RemoteKey::new(RemoteKind::TicketFieldOption, &legacy.id);
        settle(&mut devices);

        if promotion_first {
            devices.workspaces[0]
                .promote_project_field(&project, &field)
                .unwrap();
            settle(&mut devices);
        }
        devices
            .remote
            .write(
                &devices.folder,
                &key,
                "Digital.md",
                None,
                &mut std::io::Cursor::new(file.as_bytes()),
            )
            .unwrap();
        settle(&mut devices);
        if !promotion_first {
            devices.workspaces[0]
                .promote_project_field(&project, &field)
                .unwrap();
            settle(&mut devices);
        }

        for workspace in &devices.workspaces {
            let fields = workspace.workspace_fields().unwrap();
            let digital = fields[0]
                .options
                .iter()
                .find(|option| option.id == legacy.id);
            assert_eq!(
                digital.map(|option| option.name.as_str()),
                Some("Digital"),
                "promotion first: {promotion_first}"
            );
        }
        let published = String::from_utf8(devices.desks.file(&key).1).unwrap();
        assert!(published.contains("\nformat: 21\n"), "{published}");
        assert!(
            published.contains("\nworkspace_protected: true\n"),
            "{published}"
        );
    }
}

#[test]
fn a_receiver_protects_its_legacy_option_when_the_promoted_field_arrives() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Campaign", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let field = add(desk, &project, "Channel", FieldType::Single);
    let print = option(desk, &project, "Channel", "Print");
    let mut legacy = desk
        .export_sync_record(SyncKind::TicketFieldOption, &print)
        .unwrap();
    legacy.id = uuid::Uuid::new_v4().to_string();
    legacy
        .fields
        .insert("name".into(), SyncValue::Text("Digital".into()));
    let key = RemoteKey::new(RemoteKind::TicketFieldOption, &legacy.id);
    settle(&mut devices);

    devices.workspaces[0]
        .promote_project_field(&project, &field)
        .unwrap();
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Digital.md",
            None,
            &mut std::io::Cursor::new(legacy.to_markdown().into_bytes()),
        )
        .unwrap();
    devices.sync(1);
    let received = devices.workspaces[1].project_fields(&project).unwrap();
    assert!(
        received[0]
            .options
            .iter()
            .any(|option| option.id == legacy.id)
    );

    devices
        .remote
        .omit_from_next_listing(std::slice::from_ref(&key));
    devices.sync(0);
    let promoted = devices.workspaces[0].workspace_fields().unwrap();
    assert_eq!(promoted[0].options.len(), 1);
    let before = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(before.contains("\nformat: 1\n"), "{before}");

    devices.sync(1);
    devices.sync(1);
    let received = devices.workspaces[1].workspace_fields().unwrap();
    assert!(
        received[0]
            .options
            .iter()
            .any(|option| option.id == legacy.id)
    );
    let published = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(published.contains("\nformat: 21\n"), "{published}");
    assert!(
        published.contains("\nworkspace_protected: true\n"),
        "{published}"
    );
}

#[test]
fn offline_promotion_and_a_same_name_project_field_keep_both_values() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let source_checkout = tempfile::tempdir().unwrap();
    let studio_checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let source = desk
        .create_project("Press kit", source_checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let studio = desk
        .create_project("Studio", studio_checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let shared = add(desk, &source, "Area", FieldType::Text);
    settle(&mut devices);
    devices.workspaces[0]
        .promote_project_field(&source, &shared)
        .unwrap();
    let laptop = &mut devices.workspaces[1];
    let private = add(laptop, &studio, "area", FieldType::Text);
    let ticket = laptop
        .create_ticket_with_fields(
            "Book a stage",
            Some(&studio),
            None,
            values(&[("Area", json!("Stage A"))]),
        )
        .unwrap();
    settle(&mut devices);
    let desk = &mut devices.workspaces[0];
    let error = desk
        .change_ticket(&ticket.reference, set(&[("Area", json!("Studio"))]))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(&shared) && error.contains(&private),
        "{error}"
    );
    desk.change_ticket(&ticket.reference, set(&[(&shared, json!("Studio"))]))
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        let fields = workspace.project_fields(&studio).unwrap();
        assert_eq!((&fields[0].id, fields[0].workspace), (&shared, true));
        assert_eq!((&fields[1].id, fields[1].workspace), (&private, false));
        let markdown = workspace.ticket_export_markdown(&ticket.reference).unwrap();
        assert!(
            markdown.contains(&format!("\"{shared}\": \"Studio\"")),
            "{markdown}"
        );
        assert!(
            markdown.contains(&format!("\"{private}\": \"Stage A\"")),
            "{markdown}"
        );
    }
}

#[test]
fn a_project_can_interleave_workspace_fields_and_keeps_that_placement_through_exclusion() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, &world.project);
    workspace
        .add_workspace_field("Brief", FieldType::Text, true, &[], None)
        .unwrap();
    workspace
        .add_workspace_field("Area", FieldType::Text, true, &[], None)
        .unwrap();
    add(workspace, project, "Budget", FieldType::Number);
    add(workspace, project, "Channel", FieldType::Text);
    let names = |workspace: &Workspace| {
        workspace
            .project_fields(project)
            .unwrap()
            .into_iter()
            .map(|field| field.name)
            .collect::<Vec<_>>()
    };
    workspace
        .move_project_field(project, "Brief", StatusPlace::After("Budget"))
        .unwrap();
    workspace
        .edit_project_field(
            project,
            "Brief",
            ProjectFieldEdit {
                on_cards: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(names(workspace), ["Area", "Budget", "Brief", "Channel"]);
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    workspace
        .edit_workspace_field(
            "Brief",
            ProjectFieldEdit {
                types: Some(vec!["bug".into()]),
                ..Default::default()
            },
        )
        .unwrap();
    let fields = workspace.project_fields(project).unwrap();
    assert_eq!(fields[2].types, ["bug"]);
    assert!(!fields[2].types_overridden);
    assert!(fields[2].position_overridden && fields[2].cards_overridden);
    workspace
        .add_workspace_field(
            "Links",
            FieldType::Text,
            false,
            &[],
            Some(StatusPlace::Before("Area")),
        )
        .unwrap();
    assert_eq!(
        names(workspace),
        ["Links", "Area", "Budget", "Brief", "Channel"]
    );
    let checkout = tempfile::tempdir().unwrap();
    let other = workspace
        .create_project("Studio", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    workspace
        .edit_project_field(
            project,
            "Area",
            ProjectFieldEdit {
                on_cards: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .move_workspace_field("Area", StatusPlace::Before("Links"))
        .unwrap();
    assert_eq!(
        names(workspace),
        ["Area", "Links", "Budget", "Brief", "Channel"]
    );
    let area = &workspace.project_fields(project).unwrap()[0];
    assert!(!area.on_cards && !area.position_overridden);
    assert!(
        workspace
            .project_fields(&other)
            .unwrap()
            .into_iter()
            .find(|field| field.name == "Area")
            .unwrap()
            .on_cards
    );
    let ticket = workspace
        .create_ticket_with_fields(
            "Write the brief",
            Some(project),
            None,
            values(&[
                ("Brief", json!("Campaign")),
                ("Budget", json!(200)),
                ("Area", json!("Shop")),
            ]),
        )
        .unwrap();
    workspace.delete_project_field(project, "Brief").unwrap();
    assert_eq!(names(workspace), ["Area", "Links", "Budget", "Channel"]);
    let retained = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(
        shown(&retained),
        is(&[
            ("Area", json!("Shop")),
            ("Budget", json!(200)),
            ("Brief", json!("Campaign"))
        ])
    );
    let excluded = workspace.excluded_project_fields(project).unwrap();
    let brief = &excluded[0];
    assert_eq!(brief.name, "Brief");
    for key in ["Brief", &brief.id] {
        assert!(
            workspace
                .change_ticket(&ticket.reference, set(&[(key, json!("Overwrite"))]))
                .is_err()
        );
    }
    let markdown = workspace.ticket_export_markdown(&ticket.reference).unwrap();
    assert!(
        markdown.contains(&format!("\"{}\": \"Campaign\"", brief.id)),
        "{markdown}"
    );
    let mut all = TicketFilter::default();
    let mut scoped = TicketFilter {
        project: Some(project.clone()),
        ..Default::default()
    };
    assert!(
        workspace
            .filter_field(&mut scoped, "Brief", "Campaign")
            .is_err()
    );
    workspace
        .filter_field(&mut all, "Brief", "Campaign")
        .unwrap();
    assert!(
        workspace
            .find_tickets(&all)
            .unwrap()
            .iter()
            .any(|found| found.reference == ticket.reference)
    );
    workspace.restore_project_field(project, "Brief").unwrap();
    assert_eq!(
        names(workspace),
        ["Area", "Links", "Budget", "Brief", "Channel"]
    );
    assert!(!workspace.project_fields(project).unwrap()[3].on_cards);
    assert!(workspace.workspace_fields().unwrap()[0].on_cards);
    assert_eq!(
        shown(&workspace.show_ticket(&ticket.reference).unwrap()),
        is(&[
            ("Area", json!("Shop")),
            ("Budget", json!(200)),
            ("Brief", json!("Campaign"))
        ])
    );
}

#[test]
fn offline_edits_to_separate_project_placement_settings_merge_and_restore() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    desk.create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let shared = desk
        .add_workspace_field("Area", FieldType::Single, true, &["bug".into()], None)
        .unwrap()[0]
        .id
        .clone();
    settle(&mut devices);
    devices.workspaces[0]
        .edit_project_field(
            &project,
            &shared,
            ProjectFieldEdit {
                on_cards: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    devices.workspaces[1]
        .edit_project_field(
            &project,
            &shared,
            ProjectFieldEdit {
                types: Some(Vec::new()),
                ..Default::default()
            },
        )
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        let fields = workspace.project_fields(&project).unwrap();
        assert_eq!(fields[0].id, shared);
        assert!(!fields[0].on_cards && fields[0].types.is_empty());
        let differences = workspace.project_field_overrides().unwrap();
        let difference = &differences[&project][0];
        assert_eq!(difference.on_cards, Some(false));
        assert_eq!(difference.types, Some(Vec::new()));
        assert!(difference.position.is_none() && !difference.excluded);
    }
    devices.workspaces[0]
        .delete_project_field(&project, &shared)
        .unwrap();
    settle(&mut devices);
    let laptop = &mut devices.workspaces[1];
    let excluded = laptop.excluded_project_fields(&project).unwrap();
    assert_eq!(excluded[0].id, shared);
    assert!(excluded[0].cards_overridden && excluded[0].types_overridden);
    let restored = laptop.restore_project_field(&project, &shared).unwrap();
    assert!(!restored[0].on_cards && restored[0].types.is_empty());
    let owned = laptop.workspace_fields().unwrap();
    assert!(owned[0].on_cards);
    assert_eq!(owned[0].types, ["bug"]);
    assert!(
        laptop
            .edit_project_field(
                &project,
                &shared,
                ProjectFieldEdit {
                    name: Some("Renamed".into()),
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert!(
        laptop
            .add_field_option(&project, &shared, "Studio", TicketTagColor::Neutral, None)
            .is_err()
    );
}

#[test]
fn workspace_fields_apply_with_or_without_a_project_and_keep_values_through_undo() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, &world.project);
    add(workspace, project, "Budget", FieldType::Number);
    let shared = workspace
        .add_workspace_field("Brief", FieldType::Text, true, &[], None)
        .unwrap();
    assert!(shared[0].workspace);
    let project_fields = workspace.project_fields(project).unwrap();
    assert_eq!(
        project_fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>(),
        ["Brief", "Budget"]
    );
    let mut tickets = Vec::new();
    let initial = workspace.preview_workspace_field_delete("Brief").unwrap();
    for project in [None, Some(project.as_str())] {
        let ticket = workspace
            .create_ticket_in_project("Campaign", project)
            .unwrap();
        let ticket = workspace
            .change_ticket(&ticket.reference, set(&[("brief", json!("Shoot early"))]))
            .unwrap();
        assert_eq!(shown(&ticket), is(&[("Brief", json!("Shoot early"))]));
        tickets.push(ticket.reference);
    }
    assert_eq!(
        workspace
            .preview_workspace_field_delete("Brief")
            .unwrap()
            .tickets,
        2
    );
    let current = workspace.preview_workspace_field_delete("Brief").unwrap();
    assert_eq!(
        workspace
            .delete_workspace_field_if_unchanged("Brief", &initial)
            .unwrap(),
        WorkspaceFieldDelete::Changed(current.clone())
    );
    assert_eq!(current.tickets, 2);
    assert_eq!(workspace.workspace_fields().unwrap().len(), 1);
    assert_eq!(
        workspace
            .delete_workspace_field_if_unchanged("Brief", &current)
            .unwrap(),
        WorkspaceFieldDelete::Deleted(current)
    );
    assert!(
        workspace
            .show_ticket(&tickets[0])
            .unwrap()
            .fields
            .is_empty()
    );
    workspace.restore_workspace_field("Brief").unwrap();
    for ticket in tickets {
        assert_eq!(
            shown(&workspace.show_ticket(&ticket).unwrap()),
            is(&[("Brief", json!("Shoot early"))])
        );
    }
    let error = workspace
        .add_workspace_field("budget", FieldType::Text, false, &[], None)
        .unwrap_err();
    assert!(error.to_string().contains("Press kit"), "{error}");
}

#[test]
fn a_removed_field_reserves_its_name_against_other_owners_until_undo() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, &world.project);
    let private = add(workspace, project, "Budget", FieldType::Number);
    workspace.delete_project_field(project, &private).unwrap();
    let error = workspace
        .add_workspace_field("budget", FieldType::Text, false, &[], None)
        .unwrap_err();
    assert!(error.to_string().contains("Press kit"), "{error}");
    workspace.restore_project_field(project, &private).unwrap();

    let shared = workspace
        .add_workspace_field("Brief", FieldType::Text, false, &[], None)
        .unwrap()[0]
        .id
        .clone();
    workspace.delete_workspace_field(&shared).unwrap();
    let error = workspace
        .edit_project_field(
            project,
            &private,
            ProjectFieldEdit {
                name: Some("brief".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(error.to_string().contains("Workspace"), "{error}");
    let restored = workspace.restore_workspace_field(&shared).unwrap();
    assert_eq!(restored[0].id, shared);
    let fields = workspace.project_fields(project).unwrap();
    assert_eq!(
        fields.iter().map(|field| &field.id).collect::<Vec<_>>(),
        [&shared, &private]
    );
}

#[test]
fn workspace_fields_sync_with_options_and_handwritten_names_and_survive_restore() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let desk = &mut devices.workspaces[0];
    desk.add_workspace_field("Area", FieldType::Single, true, &[], None)
        .unwrap();
    desk.add_workspace_field_option("Area", "Studio", TicketTagColor::Teal, None)
        .unwrap();
    desk.add_workspace_field_option("Area", "Shop", TicketTagColor::Neutral, None)
        .unwrap();
    let ticket = desk
        .create_ticket_with_fields(
            "Book a space",
            None,
            None,
            values(&[("Area", json!("Studio"))]),
        )
        .unwrap();
    let export = desk.export().unwrap();
    let placement_id = export["project_fields"][0]["id"].as_str().unwrap();
    settle(&mut devices);
    let placement_key = RemoteKey::new(RemoteKind::ProjectField, placement_id);
    let placement = String::from_utf8(devices.desks.file(&placement_key).1).unwrap();
    assert!(placement.contains("\nformat: 21\n"), "{placement}");
    assert!(placement.contains("\nworkspace: true\n"), "{placement}");
    let shared = SyncRecord::parse(&placement).unwrap();
    let mut private = shared.clone();
    private.fields.remove("workspace");
    private.fields.insert(
        "project".into(),
        SyncValue::Text("00000000-0000-0000-0000-000000000001".into()),
    );
    assert!(devices.workspaces[0].apply_sync_record(&private).is_err());
    let sandbox = tempfile::tempdir().unwrap();
    let mut imported = Workspace::open(sandbox.path().join("workspace.sqlite3")).unwrap();
    imported.apply_sync_record(&private).unwrap();
    assert!(imported.apply_sync_record(&shared).is_err());
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let file = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(file.contains("\nformat: 20\n"), "{file}");
    let (body, tail) = file.rsplit_once("---\n").unwrap();
    let (header, _) = body.split_once("fields:\n").unwrap();
    let edited = format!("{header}fields:\n  Area: Shop\n---\n{tail}");
    edit_stored(&devices, &key, &edited);
    settle(&mut devices);

    let laptop = &mut devices.workspaces[1];
    let fields = laptop.workspace_fields().unwrap();
    assert_eq!(fields[0].name, "Area");
    assert_eq!(fields[0].options.len(), 2);
    let markdown = laptop.ticket_export_markdown(&ticket.reference).unwrap();
    assert!(markdown.contains("\"Area\": \"Shop\""), "{markdown}");
    let copy = tempfile::tempdir().unwrap();
    let backup = copy.path().join("backup.sqlite3");
    let restored = copy.path().join("restored.sqlite3");
    laptop.backup(&backup).unwrap();
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(restored.workspace_fields().unwrap(), fields);
    assert_eq!(
        restored.ticket_export_markdown(&ticket.reference).unwrap(),
        markdown
    );
}

#[test]
fn offline_workspace_and_project_field_collisions_keep_both_ids_and_values() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let project = devices.workspaces[0]
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    settle(&mut devices);
    let shared = devices.workspaces[0]
        .add_workspace_field("Area", FieldType::Text, true, &[], None)
        .unwrap()[0]
        .id
        .clone();
    let local = add(
        &mut devices.workspaces[1],
        &project,
        "area",
        FieldType::Text,
    );
    settle(&mut devices);
    let desk = &mut devices.workspaces[0];
    let ticket = desk
        .create_ticket_in_project("Book a space", Some(&project))
        .unwrap();
    let error = desk
        .change_ticket(&ticket.reference, set(&[("Area", json!("Studio"))]))
        .unwrap_err();
    let error = error.to_string();
    assert!(error.contains(&shared) && error.contains(&local), "{error}");
    desk.change_ticket(
        &ticket.reference,
        set(&[(&shared, json!("Studio")), (&local, json!("Shop"))]),
    )
    .unwrap();
    let markdown = desk.ticket_export_markdown(&ticket.reference).unwrap();
    assert!(
        markdown.contains(&format!("\"{shared}\": \"Studio\"")),
        "{markdown}"
    );
    assert!(
        markdown.contains(&format!("\"{local}\": \"Shop\"")),
        "{markdown}"
    );
    desk.delete_project_field(&project, &shared).unwrap();
    let excluded = desk.ticket_export_markdown(&ticket.reference).unwrap();
    assert!(
        excluded.contains(&format!("\"{shared}\": \"Studio\"")),
        "{excluded}"
    );
    assert!(
        excluded.contains(&format!("\"{local}\": \"Shop\"")),
        "{excluded}"
    );
    desk.restore_project_field(&project, &shared).unwrap();

    let other_checkout = tempfile::tempdir().unwrap();
    let other = desk
        .create_project("Studio", other_checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    for destination in [None, Some(other)] {
        desk.change_ticket(
            &ticket.reference,
            TicketPatch {
                project_id: Some(destination),
                ..Default::default()
            },
        )
        .unwrap();
        let markdown = desk.ticket_export_markdown(&ticket.reference).unwrap();
        assert!(
            markdown.contains(&format!("\"{shared}\": \"Studio\"")),
            "{markdown}"
        );
        assert!(
            markdown.contains(&format!("\"{local}\": \"Shop\"")),
            "{markdown}"
        );
    }
}

#[test]
fn a_local_agent_field_takes_presentation_precedence_without_changing_the_assignment() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, &world.project);
    let local = add(workspace, project, "Project Agent", FieldType::Agent);
    let shared = workspace
        .add_workspace_field("Workspace Agent", FieldType::Agent, false, &[], None)
        .unwrap()[0]
        .id
        .clone();
    assert!(
        workspace
            .add_workspace_field("Another Agent", FieldType::Agent, false, &[], None)
            .is_err()
    );
    assert_eq!(workspace.workspace_field_columns().unwrap()[0].id, shared);
    let effective = workspace.project_fields(project).unwrap();
    assert_eq!(effective.len(), 1);
    assert_eq!(effective[0].id, local);

    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    let ticket = workspace
        .create_ticket_in_project("Book a space", Some(project))
        .unwrap();
    let assigned = workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                assigned_agent: Some(Some(agent)),
                ..Default::default()
            },
        )
        .unwrap()
        .assigned_agent;
    assert!(assigned.is_some());
    workspace.delete_workspace_field("Workspace Agent").unwrap();
    workspace
        .restore_workspace_field("Workspace Agent")
        .unwrap();
    assert_eq!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .assigned_agent,
        assigned
    );
}

#[test]
fn values_are_checked_by_type_and_read_back_in_the_projects_order() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    for (name, kind) in [
        ("Notes", FieldType::Text),
        ("Budget", FieldType::Number),
        ("Publish date", FieldType::Date),
        ("Brief", FieldType::Link),
        ("Cleared", FieldType::Checkbox),
    ] {
        add(workspace, &project, name, kind);
    }
    let reference = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    // A ticket without values has the JSON it had before.
    let bare = serde_json::to_value(workspace.show_ticket(&reference).unwrap()).unwrap();
    assert!(bare.get("fields").is_none());

    let filled = workspace
        .change_ticket(
            &reference,
            set(&[
                ("notes", json!("  Shoot early ")),
                ("Budget", json!("1200.50")),
                ("Publish date", json!("2026-12-04")),
                ("Brief", json!("ticketd://document/abc")),
                ("Cleared", json!("true")),
            ]),
        )
        .unwrap();
    assert_eq!(
        shown(&filled),
        is(&[
            ("Notes", json!("Shoot early")),
            ("Budget", json!(1200.5)),
            ("Publish date", json!("2026-12-04")),
            ("Brief", json!("ticketd://document/abc")),
            ("Cleared", json!(true)),
        ])
    );

    for (name, wrong) in [
        ("Notes", json!("two\nlines")),
        ("Notes", json!(5)),
        ("Budget", json!("soon")),
        ("Budget", json!("1234567890123456")),
        ("Budget", json!("10000000000000000001")),
        ("Budget", json!(1e19)),
        ("Budget", json!("inf")),
        ("Publish date", json!("2026-02-30")),
        ("Publish date", json!("2026-2-3")),
        ("Publish date", json!("2026-12-04T00:00:00Z")),
        ("Publish date", json!("+12026-01-01")),
        ("Brief", json!("javascript:alert(1)")),
        ("Brief", json!("example.com")),
        ("Cleared", json!("maybe")),
    ] {
        let error = workspace
            .change_ticket(&reference, set(&[(name, wrong.clone())]))
            .unwrap_err();
        assert!(
            matches!(&error, Error::TicketField(text) if text.contains("it takes")),
            "{name} {wrong}: {error}"
        );
    }

    // Null, empty text and an unticked checkbox all empty a field.
    let emptied = workspace
        .change_ticket(
            &reference,
            set(&[
                ("Notes", json!("")),
                ("Publish date", Value::Null),
                ("Brief", Value::Null),
                ("Cleared", json!(false)),
                ("Budget", json!(1e18)),
            ]),
        )
        .unwrap();
    assert_eq!(
        shown(&emptied),
        is(&[("Budget", json!(1_000_000_000_000_000_000_u64))])
    );
}

#[test]
fn a_stale_save_writes_nothing_and_changes_are_history() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let budget = add(workspace, &project, "Budget", FieldType::Number);
    add(workspace, &project, "Notes", FieldType::Text);
    let reference = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Budget", json!("10"))]),
        )
        .unwrap()
        .reference;

    let stale = TicketPatch {
        title: Some("New title".into()),
        fields: values(&[("Budget", json!("30")), ("Notes", json!("late"))]),
        expected_fields: values(&[("Budget", json!(20))]),
        ..TicketPatch::default()
    };
    assert!(matches!(
        workspace.change_ticket(&reference, stale),
        Err(Error::TicketChanged(_))
    ));
    let untouched = workspace.show_ticket(&reference).unwrap();
    assert_eq!(untouched.title, "Film the reel");
    assert_eq!(shown(&untouched), is(&[("Budget", json!(10))]));

    // A guard on a field that is not written guards nothing, and an empty one expects empty.
    let current = TicketPatch {
        fields: values(&[("Notes", json!("on time"))]),
        expected_fields: values(&[("Notes", Value::Null), ("Budget", json!(999))]),
        ..TicketPatch::default()
    };
    workspace.change_ticket(&reference, current).unwrap();

    workspace
        .change_ticket(&reference, set(&[("Budget", json!("20"))]))
        .unwrap();
    let history = workspace.ticket_history(&reference).unwrap();
    let last = history.last().unwrap();
    assert_eq!(last.kind, format!("field:{budget}"));
    assert_eq!(last.field.as_ref().unwrap().name, "Budget");
    assert_eq!((&*last.from_value, &*last.to_value), ("10", "20"));
}

#[test]
fn a_value_stays_when_its_field_is_deleted_or_the_ticket_moves() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let other = workspace
        .create_project("Site", world.dir.path().join("..").to_str().unwrap())
        .unwrap()
        .id;
    add(workspace, &project, "Budget", FieldType::Number);
    add(workspace, &project, "Notes", FieldType::Text);
    let listed = workspace
        .move_project_field(&project, "Notes", StatusPlace::Before("Budget"))
        .unwrap();
    assert_eq!(listed[0].name, "Notes");
    assert!(matches!(
        workspace.add_project_field(&project, "budget", FieldType::Text, false, &[], None),
        Err(Error::TicketField(_))
    ));
    let reference = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Budget", json!("10"))]),
        )
        .unwrap()
        .reference;

    // Types limit where the app offers a field; a value can be set on any ticket.
    workspace
        .create_ticket_tag_group("Type", &[])
        .and_then(|group| workspace.add_ticket_tag_to_group(&group.id, "bug"))
        .unwrap();
    assert!(matches!(
        workspace.edit_project_field(
            &project,
            "Budget",
            ProjectFieldEdit {
                types: Some(vec!["chore".into()]),
                ..Default::default()
            }
        ),
        Err(Error::TicketField(_))
    ));
    let limited = workspace
        .edit_project_field(
            &project,
            "Budget",
            ProjectFieldEdit {
                types: Some(vec!["Bug".into()]),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(limited[1].types, ["bug"]);
    workspace
        .change_ticket(&reference, set(&[("Budget", json!("11"))]))
        .unwrap();

    let removal = workspace.delete_project_field(&project, "Budget").unwrap();
    assert_eq!((&*removal.name, removal.tickets), ("Budget", 1));
    assert!(workspace.show_ticket(&reference).unwrap().fields.is_empty());
    assert!(
        workspace
            .change_ticket(&reference, set(&[("Budget", json!("1"))]))
            .is_err()
    );
    workspace.restore_project_field(&project, "Budget").unwrap();
    assert_eq!(
        shown(&workspace.show_ticket(&reference).unwrap()),
        is(&[("Budget", json!(11))])
    );

    let moved = workspace
        .change_ticket(
            &reference,
            TicketPatch {
                project_id: Some(Some(other)),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(shown(&moved), is(&[("Budget", json!(11))]));
    // The new Project has no such field, and the value can still be emptied by name.
    let emptied = workspace
        .change_ticket(&reference, set(&[("Budget", Value::Null)]))
        .unwrap();
    assert!(emptied.fields.is_empty());
}

#[test]
fn an_upgraded_workspace_keeps_fields_of_a_source_ticket_in_ticketd() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 86).unwrap();
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(
        "INSERT INTO projects (id, name, path) VALUES ('press-kit', 'Press kit', '');
         INSERT INTO tickets (id, reference, title, status, project_id)
         VALUES ('t-1', 'T-UP1', 'Imported issue', 'Todo', 'press-kit');
         INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin)
         VALUES ('t-1', 'github', '1', 'acme/site#1', 'acme/site#1', 'https://github.com/acme/site/issues/1', 'imported');
         INSERT INTO external_ownership (ticket_id, authority) VALUES ('t-1', 'external');
         INSERT INTO source_sync (ticket_id, external_state) VALUES ('t-1', 'open');",
    )
    .unwrap();
    drop(old);

    let mut workspace = Workspace::open(&path).unwrap();
    assert!(workspace.show_ticket("T-UP1").unwrap().fields.is_empty());
    add(&mut workspace, "press-kit", "Budget", FieldType::Number);
    // The source owns the title, not the field.
    let filled = workspace
        .change_ticket("T-UP1", set(&[("Budget", json!("10"))]))
        .unwrap();
    assert_eq!(shown(&filled), is(&[("Budget", json!(10))]));
    assert_eq!(filled.title, "Imported issue");
    let exported = workspace.export().unwrap();
    assert_eq!(exported["ticket_fields"][0]["name"], "Budget");
    assert_eq!(exported["ticket_field_values"][0]["ticket_id"], "t-1");
    let export = workspace
        .export_markdown_with_files(
            MarkdownExportSource::Ticket {
                reference: "T-UP1".into(),
            },
            dir.path(),
        )
        .unwrap();
    let written = std::fs::read_to_string(export.directory.join(&export.markdown_path)).unwrap();
    assert!(
        written.starts_with("---\nfields:\n  \"Budget\": 10\n---\n\n# T-UP1"),
        "{written}"
    );
    // Copying the ticket's text starts with the same entries.
    assert!(
        workspace
            .ticket_export_markdown("T-UP1")
            .unwrap()
            .starts_with("---\nfields:\n  \"Budget\": 10\n---\n\n# T-UP1")
    );
}

fn settle(devices: &mut Devices) {
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
}

#[test]
fn fields_reach_a_second_desktop_and_competing_values_go_to_review_one_by_one() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let budget = add(desk, &project, "Budget", FieldType::Number);
    add(desk, &project, "Notes", FieldType::Text);
    let reference = desk
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Budget", json!("10")), ("Notes", json!("first"))]),
        )
        .unwrap()
        .reference;
    settle(&mut devices);
    let laptop = &mut devices.workspaces[1];
    assert_eq!(laptop.sync_notices().unwrap(), []);
    assert_eq!(
        laptop.project_fields(&project).unwrap(),
        devices.workspaces[0].project_fields(&project).unwrap()
    );
    let id = devices.workspaces[1].show_ticket(&reference).unwrap().id;
    assert_eq!(
        shown(&devices.workspaces[1].show_ticket(&reference).unwrap()),
        is(&[("Budget", json!(10)), ("Notes", json!("first"))])
    );

    devices.workspaces[0]
        .change_ticket(&reference, set(&[("Budget", json!("20"))]))
        .unwrap();
    devices.workspaces[1]
        .change_ticket(
            &reference,
            set(&[("Budget", json!("30")), ("Notes", json!("second"))]),
        )
        .unwrap();
    settle(&mut devices);
    let laptop = &mut devices.workspaces[1];
    let conflict = laptop.sync_conflict(SyncKind::Ticket, &id).unwrap();
    let in_review: Vec<_> = conflict.fields.iter().map(|field| &*field.field).collect();
    assert_eq!(in_review, [format!("field_{budget}")]);
    laptop
        .resolve_sync_conflict(
            SyncKind::Ticket,
            &id,
            &[SyncResolution {
                field: conflict.fields[0].field.clone(),
                detected_at: conflict.fields[0].detected_at.clone(),
                choice: SyncChoice::Remote,
            }],
        )
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(
            shown(&workspace.show_ticket(&reference).unwrap()),
            is(&[("Budget", json!(20)), ("Notes", json!("second"))])
        );
    }

    // Emptying a value and removing a field travel too.
    devices.workspaces[0]
        .change_ticket(&reference, set(&[("Notes", Value::Null)]))
        .unwrap();
    devices.workspaces[0]
        .delete_project_field(&project, "Budget")
        .unwrap();
    settle(&mut devices);
    let laptop = &mut devices.workspaces[1];
    assert!(laptop.show_ticket(&reference).unwrap().fields.is_empty());
    laptop.restore_project_field(&project, "Budget").unwrap();
    assert_eq!(
        shown(&laptop.show_ticket(&reference).unwrap()),
        is(&[("Budget", json!(20))])
    );
}

#[test]
fn a_ticket_keeps_a_value_until_its_field_arrives_and_the_file_names_it() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let budget = add(workspace, &project, "Budget", FieldType::Number);
    let row = workspace
        .sync_record_ids(SyncKind::ProjectField)
        .unwrap()
        .remove(0);
    let ticket = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Budget", json!("1000000000000000000"))]),
        )
        .unwrap();
    let record = |kind, id: &str| workspace.export_sync_record(kind, id).unwrap();
    let file = workspace
        .sync_file_text(&record(SyncKind::Ticket, &ticket.id))
        .unwrap();
    assert!(
        file.contains(&format!(
            "fields:\n  \"{budget}\": 1000000000000000000 # Budget\n"
        )),
        "{file}"
    );
    let read = SyncRecord::parse(&file).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut other = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    other
        .apply_sync_record(&record(SyncKind::Project, &project))
        .unwrap();
    other.apply_sync_record(&read).unwrap();
    assert!(
        other
            .show_ticket(&ticket.reference)
            .unwrap()
            .fields
            .is_empty()
    );
    assert_eq!(
        other
            .export_sync_record(SyncKind::Ticket, &ticket.id)
            .unwrap()
            .fields,
        read.fields
    );
    for (kind, id) in [
        (SyncKind::TicketField, &budget),
        (SyncKind::ProjectField, &row),
    ] {
        let file = record(kind, id).to_markdown();
        other
            .apply_sync_record(&SyncRecord::parse(&file).unwrap())
            .unwrap();
    }
    assert_eq!(
        shown(&other.show_ticket(&ticket.reference).unwrap()),
        is(&[("Budget", json!(1_000_000_000_000_000_000_u64))])
    );

    // A known field refuses a wrong value from a file, and the ticket stays as it was.
    let wrong = SyncRecord::parse(&file.replace("1000000000000000000 #", "\"soon\" #")).unwrap();
    assert!(other.apply_sync_record(&wrong).is_err());
    assert_eq!(
        other.show_ticket(&ticket.reference).unwrap().fields.len(),
        1
    );
}

/// Replace a file in the storage the way a person editing it there would.
fn edit_stored(devices: &Devices, key: &RemoteKey, text: &str) {
    let (version, _) = devices.desks.file(key);
    devices
        .remote
        .write(
            &devices.folder,
            key,
            "edited by hand.md",
            Some(&version),
            &mut std::io::Cursor::new(text.as_bytes()),
        )
        .unwrap();
}

#[test]
fn a_wrong_value_in_one_file_skips_that_file_and_the_rest_still_syncs() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    add(desk, &project, "Budget", FieldType::Number);
    let ticket = desk
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Budget", json!("10"))]),
        )
        .unwrap();
    let other = desk.create_ticket("Book the studio").unwrap();
    settle(&mut devices);

    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let file = String::from_utf8(devices.desks.file(&key).1).unwrap();
    edit_stored(
        &devices,
        &key,
        &file.replace("10 # Budget", "\"soon\" # Budget"),
    );
    devices.workspaces[0]
        .change_ticket(
            &other.reference,
            TicketPatch {
                title: Some("Book the big studio".into()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let laptop = &devices.workspaces[1];
    assert_eq!(
        laptop.show_ticket(&other.reference).unwrap().title,
        "Book the big studio"
    );
    assert_eq!(
        shown(&laptop.show_ticket(&ticket.reference).unwrap()),
        is(&[("Budget", json!(10))])
    );
    let notices = laptop.sync_notices().unwrap();
    assert!(
        matches!(&notices[..], [notice] if matches!(&notice.notice,
            SyncNoticeKind::UnreadableFile { reason, .. }
                if reason.contains("Budget") && reason.contains("a number"))),
        "{notices:?}"
    );

    let wrong = String::from_utf8(devices.desks.file(&key).1).unwrap();
    edit_stored(&devices, &key, &wrong.replace("\"soon\"", "25"));
    devices.sync(1);
    assert_eq!(
        shown(
            &devices.workspaces[1]
                .show_ticket(&ticket.reference)
                .unwrap()
        ),
        is(&[("Budget", json!(25))])
    );
}

/// Add an option at the end and return its id.
fn option(workspace: &mut Workspace, project: &str, field: &str, name: &str) -> String {
    workspace
        .add_field_option(project, field, name, TicketTagColor::Neutral, None)
        .unwrap()
        .into_iter()
        .find(|listed| listed.id == field || listed.name == field)
        .unwrap()
        .options
        .into_iter()
        .find(|option| option.name == name)
        .unwrap()
        .id
}

fn option_names(workspace: &Workspace, project: &str, field: &str) -> Vec<String> {
    workspace
        .project_fields(project)
        .unwrap()
        .into_iter()
        .find(|listed| listed.name == field)
        .unwrap()
        .options
        .into_iter()
        .map(|option| option.name)
        .collect()
}

/// Each choice field a ticket shows with the names of its options.
fn chosen(workspace: &Workspace, reference: &str) -> Vec<(String, Vec<String>)> {
    let name = |option: &Value| option["name"].as_str().unwrap().to_owned();
    workspace
        .show_ticket(reference)
        .unwrap()
        .fields
        .into_iter()
        .map(|field| {
            let options = match &field.value {
                Value::Array(list) => list.iter().map(name).collect(),
                one => vec![name(one)],
            };
            (field.name, options)
        })
        .collect()
}

fn are(expected: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    expected
        .iter()
        .map(|(field, options)| {
            let options = options.iter().map(|option| (*option).to_owned()).collect();
            ((*field).to_owned(), options)
        })
        .collect()
}

#[test]
fn a_deleted_option_keeps_its_values_and_a_renamed_one_changes_no_ticket() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    add(workspace, &project, "Channel", FieldType::Single);
    add(workspace, &project, "Topics", FieldType::Multiple);
    let newsletter = option(workspace, &project, "Channel", "Newsletter");
    for (field, name) in [
        ("Channel", "Blog"),
        ("Channel", "High"),
        ("Topics", "paper"),
        ("Topics", "Studio"),
        // Each field has options of its own.
        ("Topics", "High"),
    ] {
        option(workspace, &project, field, name);
    }
    assert!(matches!(
        workspace.add_field_option(&project, "Channel", "blog", TicketTagColor::Red, None),
        Err(Error::TicketField(_))
    ));
    // Moving again and again between the same two runs out of gaps and numbers them anew.
    for _ in 0..12 {
        for name in ["High", "Blog"] {
            workspace
                .move_field_option(&project, "Channel", name, StatusPlace::After("Newsletter"))
                .unwrap();
        }
    }
    assert_eq!(
        option_names(workspace, &project, "Channel"),
        ["Newsletter", "Blog", "High"]
    );

    let reference = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[
                ("Channel", json!("newsletter")),
                ("Topics", json!(["Studio", "paper"])),
            ]),
        )
        .unwrap()
        .reference;
    assert_eq!(
        workspace.show_ticket(&reference).unwrap().fields[0].value,
        json!({"id": newsletter, "name": "Newsletter", "color": "neutral"})
    );
    for (field, wrong) in [
        ("Channel", json!(["Blog", "High"])),
        ("Channel", json!("Radio")),
        ("Topics", json!(["paper", "Radio"])),
    ] {
        assert!(matches!(
            workspace.change_ticket(&reference, set(&[(field, wrong)])),
            Err(Error::TicketField(_))
        ));
    }

    // A single choice replaces the value, and history words it by name.
    workspace
        .change_ticket(&reference, set(&[("Channel", json!("Blog"))]))
        .unwrap();
    let last = workspace.ticket_history(&reference).unwrap().pop().unwrap();
    assert_eq!((&*last.from_value, &*last.to_value), ("Newsletter", "Blog"));

    let id = workspace.show_ticket(&reference).unwrap().id;
    let file = workspace.export_sync_record(SyncKind::Ticket, &id).unwrap();
    workspace
        .edit_field_option(&project, "Channel", "Blog", Some("Journal"), None)
        .unwrap();
    assert_eq!(
        workspace.export_sync_record(SyncKind::Ticket, &id).unwrap(),
        file
    );

    let removal = workspace
        .delete_field_option(&project, "Topics", "Studio")
        .unwrap();
    assert_eq!((&*removal.name, removal.tickets), ("Studio", 1));
    workspace
        .delete_field_option(&project, "Channel", "Journal")
        .unwrap();
    assert_eq!(
        chosen(workspace, &reference),
        are(&[("Topics", &["paper"])])
    );
    // A ticket whose every chosen option is deleted isn't counted as using the field.
    let counts: Vec<u64> = workspace
        .project_fields(&project)
        .unwrap()
        .iter()
        .map(|field| field.tickets)
        .collect();
    assert_eq!(counts, [0, 1]);
    assert!(
        workspace
            .change_ticket(&reference, set(&[("Topics", json!(["Studio"]))]))
            .is_err()
    );
    // A change to what a person can see leaves the hidden choices in place, and its
    // guard compares only what was seen.
    workspace
        .change_ticket(
            &reference,
            TicketPatch {
                fields: values(&[("Topics", json!(["High"])), ("Channel", Value::Null)]),
                expected_fields: values(&[("Topics", json!(["paper"])), ("Channel", Value::Null)]),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(chosen(workspace, &reference), are(&[("Topics", &["High"])]));
    workspace
        .restore_field_option(&project, "Topics", "Studio")
        .unwrap();
    workspace
        .restore_field_option(&project, "Channel", "Journal")
        .unwrap();
    assert_eq!(
        chosen(workspace, &reference),
        are(&[("Channel", &["Journal"]), ("Topics", &["Studio", "High"])])
    );
}

#[test]
fn projects_share_a_fields_options_and_keep_their_own_order() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let other = |workspace: &mut Workspace, name: &str| {
        let path = world.dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        workspace
            .create_project(name, path.to_str().unwrap())
            .unwrap()
            .id
    };
    let site = other(workspace, "Site");
    let shop = other(workspace, "Shop");
    let channel = add(workspace, &project, "Channel", FieldType::Single);
    option(workspace, &project, "Channel", "Newsletter");
    add(workspace, &site, "Budget", FieldType::Number);
    let listed = workspace
        .add_existing_project_field(
            &site,
            "channel",
            true,
            &[],
            Some(StatusPlace::Before("Budget")),
        )
        .unwrap();
    assert_eq!((&listed[0].id, listed[0].on_cards), (&channel, true));
    assert!(!workspace.project_fields(&project).unwrap()[0].on_cards);
    option(workspace, &site, "Channel", "Blog");
    assert_eq!(
        option_names(workspace, &project, "Channel"),
        ["Newsletter", "Blog"]
    );
    assert!(
        workspace
            .add_existing_project_field(&site, "Channel", false, &[], None)
            .is_err()
    );
    // A shared field's name is free in every Project that has it, or it isn't taken.
    assert!(
        workspace
            .edit_project_field(
                &project,
                "Channel",
                ProjectFieldEdit {
                    name: Some("budget".into()),
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert!(workspace.project_fields(&shop).unwrap().is_empty());
    assert!(
        workspace
            .create_ticket_with_fields(
                "Book the studio",
                Some(&shop),
                None,
                values(&[("Channel", json!("Blog"))]),
            )
            .is_err()
    );
}

#[test]
fn choices_from_two_desktops_combine_and_two_single_choices_go_to_review() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let channel = add(desk, &project, "Channel", FieldType::Single);
    add(desk, &project, "Topics", FieldType::Multiple);
    option(desk, &project, "Channel", "Newsletter");
    let blog = option(desk, &project, "Channel", "Blog");
    option(desk, &project, "Channel", "Site");
    for name in ["paper", "studio", "film"] {
        option(desk, &project, "Topics", name);
    }
    let reference = desk
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[
                ("Channel", json!("Newsletter")),
                ("Topics", json!(["paper"])),
            ]),
        )
        .unwrap()
        .reference;
    settle(&mut devices);
    let id = devices.workspaces[1].show_ticket(&reference).unwrap().id;
    for (device, single, topic, added) in
        [(0, "Blog", "studio", "Radio"), (1, "Site", "film", "Press")]
    {
        let workspace = &mut devices.workspaces[device];
        workspace
            .change_ticket(
                &reference,
                set(&[
                    ("Channel", json!(single)),
                    ("Topics", json!(["paper", topic])),
                ]),
            )
            .unwrap();
        option(workspace, &project, "Channel", added);
    }
    settle(&mut devices);

    let laptop = &mut devices.workspaces[1];
    let conflict = laptop.sync_conflict(SyncKind::Ticket, &id).unwrap();
    let in_review: Vec<_> = conflict.fields.iter().map(|field| &*field.field).collect();
    assert_eq!(in_review, [format!("field_{channel}")]);
    assert_eq!(conflict.fields[0].remote, Some(SyncValue::Text(blog)));
    laptop
        .resolve_sync_conflict(
            SyncKind::Ticket,
            &id,
            &[SyncResolution {
                field: conflict.fields[0].field.clone(),
                detected_at: conflict.fields[0].detected_at.clone(),
                choice: SyncChoice::Remote,
            }],
        )
        .unwrap();
    settle(&mut devices);
    for workspace in &devices.workspaces {
        assert_eq!(
            chosen(workspace, &reference),
            are(&[
                ("Channel", &["Blog"]),
                ("Topics", &["paper", "studio", "film"])
            ])
        );
        let offered = option_names(workspace, &project, "Channel");
        assert_eq!(offered.len(), 5, "{offered:?}");
    }

    // Deleting an option and restoring it travel too.
    devices.workspaces[0]
        .delete_field_option(&project, "Topics", "studio")
        .unwrap();
    settle(&mut devices);
    let laptop = &mut devices.workspaces[1];
    assert_eq!(chosen(laptop, &reference)[1].1, ["paper", "film"]);
    laptop
        .restore_field_option(&project, "Topics", "studio")
        .unwrap();
    settle(&mut devices);
    assert_eq!(
        chosen(&devices.workspaces[0], &reference)[1].1,
        ["paper", "studio", "film"]
    );
}

#[test]
fn a_ticket_keeps_its_choices_until_their_options_arrive() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let channel = add(workspace, &project, "Channel", FieldType::Single);
    let topics = add(workspace, &project, "Topics", FieldType::Multiple);
    let newsletter = option(workspace, &project, "Channel", "Newsletter");
    let paper = option(workspace, &project, "Topics", "paper");
    let ticket = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[
                ("Channel", json!("Newsletter")),
                ("Topics", json!(["paper"])),
            ]),
        )
        .unwrap();
    let record = |kind, id: &str| workspace.export_sync_record(kind, id).unwrap();
    let file = workspace
        .sync_file_text(&record(SyncKind::Ticket, &ticket.id))
        .unwrap();
    for line in [
        format!("  \"{channel}\": \"{newsletter}\" # Channel: Newsletter\n"),
        format!("  \"{topics}\": # Topics\n    - \"{paper}\" # paper\n"),
    ] {
        assert!(file.contains(&line), "{file}");
    }
    let read = SyncRecord::parse(&file).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut other = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    let apply = |other: &mut Workspace, kind, id: &str| {
        let file = record(kind, id).to_markdown();
        other
            .apply_sync_record(&SyncRecord::parse(&file).unwrap())
            .unwrap();
    };
    apply(&mut other, SyncKind::Project, &project);
    for id in [&channel, &topics] {
        apply(&mut other, SyncKind::TicketField, id);
    }
    // The fields are here, the options are not.
    other.apply_sync_record(&read).unwrap();
    for id in workspace.sync_record_ids(SyncKind::ProjectField).unwrap() {
        apply(&mut other, SyncKind::ProjectField, &id);
    }
    assert!(chosen(&other, &ticket.reference).is_empty());
    assert_eq!(
        other
            .export_sync_record(SyncKind::Ticket, &ticket.id)
            .unwrap()
            .fields,
        read.fields
    );
    for id in [&newsletter, &paper] {
        apply(&mut other, SyncKind::TicketFieldOption, id);
    }
    assert_eq!(
        chosen(&other, &ticket.reference),
        are(&[("Channel", &["Newsletter"]), ("Topics", &["paper"])])
    );

    // A name the field doesn't offer is the fault of that file.
    let wrong = file.replace(&format!("\"{newsletter}\" #"), "\"Radio\" #");
    assert!(matches!(
        other.apply_sync_record(&SyncRecord::parse(&wrong).unwrap()),
        Err(Error::SyncFile(_))
    ));
}

#[test]
fn a_project_shows_the_agent_as_one_field_without_values() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let shown_as = add(workspace, &project, "Agent", FieldType::Agent);
    // Added without the mark, and shown: the switch rules the Agent's face on cards.
    assert!(workspace.project_fields(&project).unwrap()[0].on_cards);
    assert!(
        workspace
            .add_project_field(&project, "Owner", FieldType::Agent, false, &[], None)
            .is_err()
    );
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    let reference = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    let ticket = workspace
        .change_ticket(
            &reference,
            TicketPatch {
                assigned_agent: Some(Some(agent)),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert!(ticket.fields.is_empty());
    for value in [json!("Folio"), Value::Null] {
        let error = workspace
            .change_ticket(&reference, set(&[("Agent", value)]))
            .unwrap_err();
        assert!(error.to_string().contains("--assigned-agent"), "{error}");
    }
    let mut file = workspace
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    file.fields
        .insert(format!("field_{shown_as}"), SyncValue::Text("Folio".into()));
    assert!(matches!(
        workspace.apply_sync_record(&file),
        Err(Error::SyncFile(_))
    ));
    let removal = workspace.delete_project_field(&project, "Agent").unwrap();
    assert_eq!(removal.tickets, 1);
    assert_eq!(
        add(workspace, &project, "Agent", FieldType::Agent),
        shown_as
    );
}

#[test]
fn a_text_value_holding_a_hash_is_read_back_from_its_file_as_written() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let note = add(workspace, &project, "Note", FieldType::Text);
    let ticket = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Note", json!("Call # 5 now"))]),
        )
        .unwrap();
    let record = workspace
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    let file = workspace.sync_file_text(&record).unwrap();
    assert!(file.contains("\"Call # 5 now\" # Note\n"), "{file}");
    assert_eq!(
        SyncRecord::parse(&file).unwrap().fields[&format!("field_{note}")],
        SyncValue::Text("Call # 5 now".into())
    );
}

#[test]
fn a_row_shows_what_its_ticket_shows_and_projects_list_their_fields() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    add(workspace, &project, "Budget", FieldType::Number);
    add(workspace, &project, "Gone", FieldType::Text);
    let channel = add(workspace, &project, "Channel", FieldType::Multiple);
    let video = option(workspace, &project, "Channel", "Video");
    let blog = option(workspace, &project, "Channel", "Blog");
    let reference = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    workspace
        .change_ticket(
            &reference,
            set(&[
                ("Channel", json!([blog, video])),
                ("Budget", json!("12.50")),
                ("Gone", json!("x")),
            ]),
        )
        .unwrap();
    workspace.delete_project_field(&project, "Gone").unwrap();

    let rows = workspace.find_ticket_rows(&Default::default()).unwrap();
    let ticket = workspace.show_ticket(&reference).unwrap();
    assert_eq!(rows[0].fields, ticket.fields);
    // In the Project's order, and the options in theirs.
    assert_eq!(
        shown(&ticket),
        is(&[
            ("Budget", json!(12.5)),
            (
                "Channel",
                json!([
                    {"id": video, "name": "Video", "color": "neutral"},
                    {"id": blog, "name": "Blog", "color": "neutral"},
                ])
            ),
        ])
    );

    let listed = workspace.project_field_columns().unwrap();
    let names: Vec<_> = listed[&project].iter().map(|field| &field.name).collect();
    assert_eq!(names, ["Budget", "Channel"]);
    assert_eq!(listed[&project][1].id, channel);
    assert_eq!(listed[&project][1].options.len(), 2);
}

#[test]
fn a_limited_field_counts_the_tickets_of_other_types_that_keep_a_value() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    add(workspace, &project, "Severity", FieldType::Text);
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let mut reference = String::new();
    for title in ["A bug", "Now a task"] {
        reference = workspace
            .create_ticket_with_fields(
                title,
                Some(&project),
                None,
                values(&[("Severity", json!("High"))]),
            )
            .unwrap()
            .reference;
    }
    let kept = |workspace: &Workspace| workspace.project_fields(&project).unwrap()[0].kept;
    assert_eq!(kept(workspace), 0, "no type limits it yet");
    workspace
        .edit_project_field(
            &project,
            "Severity",
            ProjectFieldEdit {
                types: Some(vec!["bug".into()]),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(kept(workspace), 2);
    workspace.add_tag(&reference, "bug").unwrap();
    assert_eq!(kept(workspace), 1);
}

/// Two desktops that share the Projects "Press kit" and "Site". "Press kit" has the field
/// "Budget"; the ticket is in "Site".
struct Shared {
    devices: Devices,
    press: String,
    site: String,
    reference: String,
    _checkouts: (tempfile::TempDir, tempfile::TempDir),
}

fn shared_budget() -> Shared {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkouts = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let desk = &mut devices.workspaces[0];
    let press = desk
        .create_project("Press kit", checkouts.0.path().to_str().unwrap())
        .unwrap()
        .id;
    let site = desk
        .create_project("Site", checkouts.1.path().to_str().unwrap())
        .unwrap()
        .id;
    add(desk, &press, "Budget", FieldType::Number);
    let reference = desk
        .create_ticket_in_project("Film the reel", Some(&site))
        .unwrap()
        .reference;
    settle(&mut devices);
    Shared {
        devices,
        press,
        site,
        reference,
        _checkouts: checkouts,
    }
}

fn give_site_the_budget(shared: &mut Shared) {
    let desk = &mut shared.devices.workspaces[0];
    desk.add_existing_project_field(&shared.site, "Budget", false, &[], None)
        .unwrap();
    desk.change_ticket(&shared.reference, set(&[("Budget", json!("10"))]))
        .unwrap();
}

#[test]
fn a_field_one_desktop_shares_while_another_removes_it_stays_with_its_values() {
    let mut shared = shared_budget();
    give_site_the_budget(&mut shared);
    shared.devices.workspaces[1]
        .delete_project_field(&shared.press, "Budget")
        .unwrap();
    settle(&mut shared.devices);
    for workspace in &shared.devices.workspaces {
        assert_eq!(
            shown(&workspace.show_ticket(&shared.reference).unwrap()),
            is(&[("Budget", json!(10))])
        );
        assert_eq!(
            workspace.project_fields(&shared.site).unwrap()[0].name,
            "Budget"
        );
        assert!(workspace.project_fields(&shared.press).unwrap().is_empty());
    }
}

#[test]
fn a_field_removed_from_each_project_on_another_desktop_is_gone_until_either_undoes() {
    for undo in [0, 1] {
        let mut shared = shared_budget();
        give_site_the_budget(&mut shared);
        settle(&mut shared.devices);
        let projects = [shared.press.clone(), shared.site.clone()];
        for (device, project) in projects.iter().enumerate() {
            shared.devices.workspaces[device]
                .delete_project_field(project, "Budget")
                .unwrap();
        }
        settle(&mut shared.devices);
        for workspace in &mut shared.devices.workspaces {
            assert!(
                workspace
                    .show_ticket(&shared.reference)
                    .unwrap()
                    .fields
                    .is_empty()
            );
            // No Project uses it, so nobody offers it.
            assert!(
                workspace
                    .add_existing_project_field(&projects[0], "Budget", false, &[], None)
                    .is_err()
            );
        }
        shared.devices.workspaces[undo]
            .restore_project_field(&projects[undo], "Budget")
            .unwrap();
        settle(&mut shared.devices);
        for workspace in &shared.devices.workspaces {
            assert_eq!(
                workspace.project_fields(&projects[undo]).unwrap()[0].name,
                "Budget"
            );
        }
        // The ticket is in Site. Press alone having it again, Site is offered it.
        if undo == 0 {
            shared.devices.workspaces[0]
                .add_existing_project_field(&projects[1], "Budget", false, &[], None)
                .unwrap();
            settle(&mut shared.devices);
        }
        for workspace in &shared.devices.workspaces {
            assert_eq!(
                shown(&workspace.show_ticket(&shared.reference).unwrap()),
                is(&[("Budget", json!(10))])
            );
        }
    }
}

#[test]
fn yes_and_no_tick_a_box_and_an_empty_text_empties_a_choice() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    add(workspace, &project, "Approved", FieldType::Checkbox);
    let channel = add(workspace, &project, "Channel", FieldType::Single);
    option(workspace, &project, "Channel", "Print");
    let ticket = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap();
    let ticked = workspace
        .change_ticket(
            &ticket.reference,
            set(&[("Approved", json!("Yes")), ("Channel", json!("Print"))]),
        )
        .unwrap();
    assert_eq!(ticked.fields.len(), 2);
    let cleared = workspace
        .change_ticket(&ticket.reference, set(&[("Approved", json!("no"))]))
        .unwrap();
    assert_eq!(cleared.fields.len(), 1);
    let mut file = workspace
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    file.fields
        .insert(format!("field_{channel}"), SyncValue::Text(String::new()));
    workspace.apply_sync_record(&file).unwrap();
    assert!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .fields
            .is_empty()
    );
}

#[test]
fn a_new_color_for_an_option_shows_on_its_tickets() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    add(workspace, &project, "Channel", FieldType::Single);
    option(workspace, &project, "Channel", "Print");
    let reference = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Channel", json!("Print"))]),
        )
        .unwrap()
        .reference;
    workspace
        .edit_field_option(
            &project,
            "Channel",
            "Print",
            None,
            Some(TicketTagColor::Red),
        )
        .unwrap();
    let shown = workspace.show_ticket(&reference).unwrap();
    assert_eq!(shown.fields[0].value["color"], "red");
}

#[test]
fn an_exported_ticket_names_each_field_once_the_projects_own_first() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    let other = workspace
        .create_project("Site", world.dir.path().join("..").to_str().unwrap())
        .unwrap()
        .id;
    add(workspace, &project, "Budget", FieldType::Number);
    add(workspace, &other, "budget", FieldType::Number);
    let reference = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Budget", json!("10"))]),
        )
        .unwrap()
        .reference;
    workspace
        .change_ticket(
            &reference,
            TicketPatch {
                project_id: Some(Some(other)),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    workspace
        .change_ticket(&reference, set(&[("budget", json!("20"))]))
        .unwrap();
    let copied = workspace.ticket_export_markdown(&reference).unwrap();
    assert!(
        copied.starts_with("---\nfields:\n  \"budget\": 20\n---\n"),
        "{copied}"
    );
}

#[test]
fn a_backup_holds_the_values_options_and_agent_and_the_export_the_fields() {
    let mut world = world();
    let (workspace, project) = (&mut world.workspace, world.project.clone());
    add(workspace, &project, "Channel", FieldType::Single);
    option(workspace, &project, "Channel", "Print");
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    let reference = workspace
        .create_ticket_with_fields(
            "Film the reel",
            Some(&project),
            None,
            values(&[("Channel", json!("Print"))]),
        )
        .unwrap()
        .reference;
    workspace
        .change_ticket(
            &reference,
            TicketPatch {
                assigned_agent: Some(Some(agent)),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    let fields = workspace.project_fields(&project).unwrap();
    let ticket = workspace.show_ticket(&reference).unwrap();
    let export = workspace.export().unwrap();
    assert_eq!(export["project_fields"].as_array().unwrap().len(), 1);
    assert_eq!(export["ticket_field_options"][0]["name"], "Print");

    let path = world.dir.path().join("w.sqlite3");
    let backup = world.dir.path().join("backup.sqlite3");
    world.workspace.backup(&backup).unwrap();
    world
        .workspace
        .delete_project_field(&project, "Channel")
        .unwrap();
    drop(world.workspace);
    Workspace::restore(&path, &backup).unwrap();
    let restored = Workspace::open(&path).unwrap();
    assert_eq!(restored.project_fields(&project).unwrap(), fields);
    let after = restored.show_ticket(&reference).unwrap();
    assert_eq!(after.fields, ticket.fields);
    assert_eq!(after.assigned_agent, ticket.assigned_agent);
}
