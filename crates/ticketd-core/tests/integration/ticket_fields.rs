//! A Project's fields and the values its tickets hold.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use ticketd_core::{
    Error, FieldType, MarkdownExportSource, ProjectFieldEdit, StatusPlace, SyncKind, SyncRecord,
    Ticket, TicketPatch, Workspace,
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
        ("Cleared", json!("yes")),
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
    // Copying the ticket's text leaves the header out.
    assert!(
        workspace
            .ticket_export_markdown("T-UP1")
            .unwrap()
            .starts_with("# T-UP1")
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
