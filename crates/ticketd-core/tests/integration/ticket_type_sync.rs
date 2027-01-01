//! Ticket Type definitions and assignments traveling between disposable Workspaces.
#![allow(clippy::unwrap_used, clippy::panic)] // Setup and sync failures must fail the test.

use std::io::Cursor;

use ticketd_core::{
    SetupAnswer, SetupChange, SetupRequest, SyncKind, SyncRecord, SyncValue, TicketPatch,
    TicketTagColor, TypeEntries, Workspace,
    sync::{
        SyncChoice, SyncResolution,
        remote::{RemoteKey, RemoteKind, RemoteStorage},
    },
};

use crate::support::sync_desks::Devices;

fn change_setup(workspace: &mut Workspace, request_id: &str, change: SetupChange) -> String {
    let mut request = SetupRequest {
        changes: vec![change],
        basis: None,
        moves: Default::default(),
    };
    match workspace.change_setup(request_id, &request).unwrap() {
        SetupAnswer::Applied(applied) => return applied.change,
        SetupAnswer::Review(preview) => request.basis = Some(preview.basis),
    }
    match workspace
        .change_setup(&format!("{request_id}-confirmed"), &request)
        .unwrap()
    {
        SetupAnswer::Applied(applied) => applied.change,
        SetupAnswer::Review(_) => panic!("current preview should be accepted"),
    }
}

pub(super) fn create_type(workspace: &mut Workspace, name: &str, entries: TypeEntries) -> String {
    change_setup(
        workspace,
        &format!("save-{name}"),
        SetupChange::SaveType {
            id: None,
            entries: TypeEntries {
                name: Some(name.into()),
                ..entries
            },
        },
    );
    workspace
        .workflow_setup()
        .unwrap()
        .ticket_types
        .into_iter()
        .find(|ticket_type| ticket_type.name == name)
        .unwrap()
        .id
}

fn set_type(workspace: &mut Workspace, ticket: &str, name: Option<&str>) {
    workspace
        .change_ticket(
            ticket,
            TicketPatch {
                ticket_type: Some(name.map(str::to_owned)),
                ..Default::default()
            },
        )
        .unwrap();
}

fn shown(workspace: &Workspace, ticket: &str) -> Option<String> {
    workspace
        .show_ticket(ticket)
        .unwrap()
        .ticket_type
        .map(|ticket_type| ticket_type.name)
}

#[test]
fn concurrent_same_name_creation_converges_to_one_definition() {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let bug = create_type(
        &mut devices.workspaces[0],
        "Bug",
        TypeEntries {
            instructions: Some("Read the reproduction first.".into()),
            ..Default::default()
        },
    );
    let same = create_type(
        &mut devices.workspaces[1],
        "bUG",
        TypeEntries {
            description: Some("## Expected result".into()),
            ..Default::default()
        },
    );
    assert_eq!(bug, same);
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 0);
    devices.sync(0);
    assert_eq!(
        devices
            .versions()
            .keys()
            .filter(|key| key.kind == RemoteKind::TicketType)
            .count(),
        1
    );
    for workspace in &devices.workspaces {
        let types = workspace.workflow_setup().unwrap().ticket_types;
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].id, bug);
        assert_eq!(types[0].name, "Bug");
        assert_eq!(types[0].instructions, "Read the reproduction first.");
        assert_eq!(types[0].description, "## Expected result");
    }
    let key = RemoteKey::new(RemoteKind::TicketType, &bug);
    let (_, bytes) = devices.desks.file(&key);
    let file = String::from_utf8(bytes).unwrap();
    assert!(file.contains("\nformat: 25\n"), "{file}");
    assert_eq!(
        SyncRecord::parse(&file).unwrap().path(),
        format!("ticket_types/{bug}.md")
    );
    assert_eq!(devices.sync(1).uploaded, 0);
}

#[test]
fn competing_assignments_wait_for_review_and_resolving_them_syncs_the_choice() {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let bug = create_type(&mut devices.workspaces[0], "Bug", TypeEntries::default());
    let feature = create_type(
        &mut devices.workspaces[0],
        "Feature",
        TypeEntries::default(),
    );
    let ticket = devices.workspaces[0]
        .create_ticket("Restore sign-in")
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    set_type(&mut devices.workspaces[0], &ticket.reference, Some("Bug"));
    set_type(
        &mut devices.workspaces[1],
        &ticket.reference,
        Some("Feature"),
    );
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);

    let review = devices.workspaces[1]
        .sync_conflict(SyncKind::Ticket, &ticket.id)
        .unwrap();
    assert_eq!(review.fields.len(), 1);
    let field = &review.fields[0];
    assert_eq!(field.field, "type");
    assert_eq!(field.base, None);
    assert_eq!(field.local, Some(SyncValue::Text(feature)));
    assert_eq!(field.remote, Some(SyncValue::Text(bug)));
    assert_eq!(
        shown(&devices.workspaces[1], &ticket.reference).as_deref(),
        Some("Feature")
    );

    devices.workspaces[1]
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
        assert_eq!(shown(workspace, &ticket.reference).as_deref(), Some("Bug"));
        assert_eq!(workspace.sync_conflicts().unwrap(), []);
    }
}

#[test]
fn an_assignment_survives_a_missing_definition_and_older_ticket_files_stay_readable() {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let bug = create_type(
        &mut devices.workspaces[0],
        "Bug",
        TypeEntries {
            color: Some(TicketTagColor::Red),
            ..Default::default()
        },
    );
    let typed = devices.workspaces[0].create_ticket("Fix sign-in").unwrap();
    let ordinary = devices.workspaces[0]
        .create_ticket("Open settings")
        .unwrap();
    set_type(&mut devices.workspaces[0], &typed.reference, Some("Bug"));
    devices.sync(0);
    let typed_key = RemoteKey::new(RemoteKind::Ticket, &typed.id);
    let ordinary_key = RemoteKey::new(RemoteKind::Ticket, &ordinary.id);
    let type_key = RemoteKey::new(RemoteKind::TicketType, &bug);
    let typed_before = devices.desks.file(&typed_key);
    let ordinary_before = devices.desks.file(&ordinary_key);
    let text = std::str::from_utf8(&typed_before.1).unwrap();
    assert!(text.contains("\nformat: 25\n") && text.contains(&format!("type: \"{bug}\"")));
    assert!(
        !std::str::from_utf8(&ordinary_before.1)
            .unwrap()
            .contains("\nformat: 25\n")
    );

    assert!(devices.remote.remove_file(&devices.folder, &type_key));
    assert_eq!(devices.sync(1).uploaded, 0);
    assert!(devices.workspaces[1].show_ticket(&typed.reference).is_err());
    assert!(devices.remote.restore_file(&devices.folder, &type_key));
    assert_eq!(devices.sync(1).uploaded, 0);
    assert_eq!(
        shown(&devices.workspaces[1], &typed.reference).as_deref(),
        Some("Bug")
    );
    assert_eq!(devices.desks.file(&typed_key), typed_before);
    assert_eq!(devices.desks.file(&ordinary_key), ordinary_before);
    assert!(devices.workspaces[1].dirty_records().unwrap().is_empty());

    let version = devices.desks.file(&typed_key).0;
    let named = text.replace(&format!("type: \"{bug}\""), "type: bUG");
    devices
        .remote
        .write(
            &devices.folder,
            &typed_key,
            "Fix sign-in.md",
            Some(&version),
            &mut Cursor::new(named),
        )
        .unwrap();
    assert_eq!(devices.sync(1).uploaded, 1);
    let (_, bytes) = devices.desks.file(&typed_key);
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains(&format!("type: \"{bug}\""))
    );

    set_type(&mut devices.workspaces[1], &typed.reference, None);
    devices.sync(1);
    let (_, bytes) = devices.desks.file(&typed_key);
    assert!(
        !std::str::from_utf8(&bytes)
            .unwrap()
            .contains("\nformat: 25\n")
    );
    devices.sync(0);
    assert_eq!(shown(&devices.workspaces[0], &typed.reference), None);
}

#[test]
fn delete_and_undo_sync_without_overwriting_a_reclassification() {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let bug = create_type(&mut devices.workspaces[0], "Bug", TypeEntries::default());
    create_type(
        &mut devices.workspaces[0],
        "Feature",
        TypeEntries::default(),
    );
    let unchanged = devices.workspaces[0]
        .create_ticket("Export crashes")
        .unwrap();
    let changed = devices.workspaces[0]
        .create_ticket("Output colors")
        .unwrap();
    for ticket in [&unchanged, &changed] {
        set_type(&mut devices.workspaces[0], &ticket.reference, Some("Bug"));
    }
    devices.sync(0);
    devices.sync(1);

    let change = change_setup(
        &mut devices.workspaces[0],
        "delete-bug",
        SetupChange::DeleteType { id: bug },
    );
    devices.sync(0);
    devices.sync(1);
    for ticket in [&unchanged, &changed] {
        assert_eq!(shown(&devices.workspaces[1], &ticket.reference), None);
    }
    set_type(
        &mut devices.workspaces[1],
        &changed.reference,
        Some("Feature"),
    );
    devices.sync(1);
    devices.sync(0);

    let undone = devices.workspaces[0]
        .undo_setup("undo-delete-bug", &change)
        .unwrap();
    assert_eq!(undone.restored_tickets, 1);
    assert_eq!(
        undone.skipped_tickets,
        std::slice::from_ref(&changed.reference)
    );
    devices.sync(0);
    devices.sync(1);
    for workspace in &devices.workspaces {
        assert_eq!(
            shown(workspace, &unchanged.reference).as_deref(),
            Some("Bug")
        );
        assert_eq!(
            shown(workspace, &changed.reference).as_deref(),
            Some("Feature")
        );
        assert_eq!(workspace.sync_conflicts().unwrap(), []);
    }
}

#[test]
fn the_reader_release_projects_its_saved_choice_when_the_workspace_upgrades() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, ticketd_core::FORMAT_VERSION - 1)
        .unwrap();
    let id = "c8e4326c-d4f9-4549-b252-f948c3e472da";
    let bug = "9b039683-8cdf-569c-be97-460352feba4b";
    let file = format!(
        "---\nkind: ticket\nformat: 25\nid: {id}\nref: T-AB1\ntitle: Fix sign-in\nstatus: Todo\ntype: {bug}\n---\n"
    );
    let previous = rusqlite::Connection::open(&path).unwrap();
    previous.execute(
        "INSERT INTO tickets (id, reference, title, status) VALUES (?1, 'T-AB1', 'Fix sign-in', 'Todo')",
        [id],
    ).unwrap();
    previous
        .execute(
            "INSERT INTO sync_files (kind, id, version, content) VALUES ('ticket', ?1, 'v1', ?2)",
            rusqlite::params![id, file],
        )
        .unwrap();
    previous.execute("DELETE FROM sync_dirty", []).unwrap();
    let event_head: i64 = previous
        .query_row(
            "SELECT COALESCE(MAX(id), 0) FROM workspace_events",
            [],
            |row| row.get(0),
        )
        .unwrap();
    drop(previous);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.workspace_event_head().unwrap(), event_head);
    let exported = workspace.export_sync_record(SyncKind::Ticket, id).unwrap();
    assert_eq!(exported.fields["type"], SyncValue::Text(bug.into()));
    assert!(workspace.dirty_records().unwrap().is_empty());
    let definition = SyncRecord::parse(&format!(
        "---\nkind: ticket_type\nformat: 25\nid: {bug}\nkey: bug\nname: Bug\ncolor: neutral\nposition: \"1\"\n---\n"
    )).unwrap();
    assert!(workspace.apply_sync_record(&definition).unwrap().is_empty());
    assert_eq!(shown(&workspace, "T-AB1").as_deref(), Some("Bug"));
    assert!(
        workspace
            .dirty_records()
            .unwrap()
            .iter()
            .all(|record| record.id != id)
    );
}

#[test]
fn a_type_edit_while_the_other_definition_waits_still_needs_review() {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    create_type(&mut devices.workspaces[0], "Bug", TypeEntries::default());
    let ticket = devices.workspaces[0]
        .create_ticket("Restore sign-in")
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let feature = create_type(
        &mut devices.workspaces[0],
        "Feature",
        TypeEntries::default(),
    );
    set_type(
        &mut devices.workspaces[0],
        &ticket.reference,
        Some("Feature"),
    );
    devices.sync(0);
    let definition = RemoteKey::new(RemoteKind::TicketType, feature);
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let typed_head = devices.desks.file(&key);
    assert!(devices.remote.remove_file(&devices.folder, &definition));
    devices.sync(1);
    assert_eq!(shown(&devices.workspaces[1], &ticket.reference), None);

    set_type(&mut devices.workspaces[1], &ticket.reference, Some("Bug"));
    devices.workspaces[1]
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                title: Some("Laptop title".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let remote_edit = String::from_utf8(typed_head.1)
        .unwrap()
        .replace("Restore sign-in", "Desk title");
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Desk title.md",
            Some(&typed_head.0),
            &mut Cursor::new(remote_edit),
        )
        .unwrap();
    let typed_head = devices.desks.file(&key);
    assert_eq!(devices.sync(1).uploaded, 0);
    assert_eq!(devices.desks.file(&key), typed_head);

    assert!(devices.remote.restore_file(&devices.folder, &definition));
    assert_eq!(devices.sync(1).conflicts, 2);
    let review = devices.workspaces[1]
        .sync_conflict(SyncKind::Ticket, &ticket.id)
        .unwrap();
    assert_eq!(
        review
            .fields
            .iter()
            .map(|field| field.field.as_str())
            .collect::<Vec<_>>(),
        ["title", "type"],
    );
    assert_eq!(
        shown(&devices.workspaces[1], &ticket.reference).as_deref(),
        Some("Bug")
    );
}

#[test]
fn a_typed_blocker_and_its_dependent_apply_in_one_sync_pass() {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let writer = &mut devices.workspaces[0];
    create_type(writer, "Bug", TypeEntries::default());
    let first = writer.create_ticket("First synced ticket").unwrap();
    let second = writer.create_ticket("Second synced ticket").unwrap();
    // Files apply in GUID order. Send the dependent before the typed Ticket it names.
    let (dependent, blocker) = if first.id < second.id {
        (first, second)
    } else {
        (second, first)
    };
    set_type(writer, &blocker.reference, Some("Bug"));
    writer
        .add_dependency(&blocker.reference, &dependent.reference, None)
        .unwrap();
    devices.sync(0);

    let read = devices.sync(1);
    assert_eq!((read.skipped, read.conflicts, read.uploaded), (0, 0, 0));
    let peer = &devices.workspaces[1];
    assert_eq!(shown(peer, &blocker.reference).as_deref(), Some("Bug"));
    let imported = peer.show_ticket(&dependent.reference).unwrap();
    assert_eq!(imported.prerequisites.len(), 1);
    assert_eq!(imported.prerequisites[0].reference, blocker.reference);
    assert!(imported.prerequisites[0].unresolved);
}
