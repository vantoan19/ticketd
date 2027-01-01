//! Project statuses on two desktops: competing changes converge, and no ticket is lost
//! or left naming a deleted status.
#![allow(clippy::unwrap_used)] // Setup and sync runs that fail must fail the test.

use ticketd_core::{
    FieldType, MarkdownExportSource, ProjectStatus, ProjectStatusEdit, ProjectStatuses, Status,
    StatusPlace, SyncKind, SyncRecord, SyncValue, TicketPatch, TicketTagColor, TypeEntries,
    Workspace,
    sync::{
        SyncChoice, SyncResolution,
        remote::{RemoteKey, RemoteKind, RemoteStorage},
    },
};

use crate::{support::sync_desks::Devices, ticket_type_sync::create_type};

/// Two desktops that share the Project "Press kit".
struct Two {
    devices: Devices,
    project: String,
    _checkout: tempfile::TempDir,
}

fn two() -> Two {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let project = devices.workspaces[0]
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let mut two = Two {
        devices,
        project,
        _checkout: checkout,
    };
    two.settle(FIRST);
    two
}

const FIRST: [usize; 2] = [0, 1];
const ORDERS: [[usize; 2]; 2] = [[0, 1], [1, 0]];

/// A ticket as both desktops must show it: its kind and the status name.
type Shown = (Status, Option<String>);

fn is(kind: Status, name: &str) -> Shown {
    (kind, Some(name.into()))
}

fn named(status: &str) -> TicketPatch {
    TicketPatch {
        project_status: Some(status.into()),
        ..Default::default()
    }
}

impl Two {
    fn settle(&mut self, order: [usize; 2]) {
        for _ in 0..3 {
            for device in order {
                self.devices.sync(device);
            }
        }
    }

    fn add(&mut self, device: usize, name: &str, kind: Status) {
        self.devices.workspaces[device]
            .add_project_status(&self.project, name, kind, TicketTagColor::Teal, None)
            .unwrap();
    }

    fn edit(&mut self, device: usize, status: &str, edit: ProjectStatusEdit) {
        self.devices.workspaces[device]
            .edit_project_status(&self.project, status, edit)
            .unwrap();
    }

    fn delete(&mut self, device: usize, status: &str, to: &str) {
        self.devices.workspaces[device]
            .delete_project_status(&self.project, status, Some(to), None)
            .unwrap();
    }

    fn ticket(&mut self, device: usize, title: &str) -> String {
        self.devices.workspaces[device]
            .create_ticket_in_project(title, Some(&self.project))
            .unwrap()
            .reference
    }

    fn change(&mut self, device: usize, reference: &str, patch: TicketPatch) {
        self.devices.workspaces[device]
            .change_ticket(reference, patch)
            .unwrap();
    }

    fn statuses(&self, device: usize) -> ProjectStatuses {
        self.devices.workspaces[device]
            .project_statuses(&self.project)
            .unwrap()
    }

    /// The Project's own statuses. The list also ends with the built-in Canceled.
    fn own(&self, device: usize) -> Vec<ProjectStatus> {
        let mut statuses = self.statuses(device).statuses;
        statuses.retain(|status| status.id.is_some());
        statuses
    }

    fn names(&self, device: usize) -> Vec<String> {
        self.own(device)
            .into_iter()
            .map(|status| status.name)
            .collect()
    }

    fn shown(&self, device: usize, reference: &str) -> Shown {
        let ticket = self.devices.workspaces[device]
            .show_ticket(reference)
            .unwrap();
        (ticket.status, ticket.project_status.map(|own| own.name))
    }

    /// Both desktops hold the same statuses and show each ticket the same, nothing
    /// waits for review, and further runs move nothing.
    fn assert_same(&mut self, tickets: &[(&str, Shown)]) {
        assert_eq!(self.statuses(0), self.statuses(1));
        for device in FIRST {
            for (reference, expected) in tickets {
                assert_eq!(
                    self.shown(device, reference),
                    *expected,
                    "{reference} on desktop {device}"
                );
            }
            assert_eq!(
                self.devices.workspaces[device].sync_conflicts().unwrap(),
                [],
                "desktop {device}"
            );
            assert_eq!(
                self.devices.workspaces[device].sync_notices().unwrap(),
                [],
                "desktop {device}"
            );
        }
        for device in [0, 1, 0, 1] {
            let run = self.devices.sync(device);
            assert_eq!((run.uploaded, run.pending), (0, 0), "desktop {device}");
        }
    }

    /// The one field in review on a desktop, settled with the other desktop's value.
    fn take_theirs(&mut self, device: usize) -> (String, Option<SyncValue>, Option<SyncValue>) {
        let workspace = &mut self.devices.workspaces[device];
        let conflicts = workspace.sync_conflicts().unwrap();
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        let conflict = &conflicts[0];
        assert_eq!(conflict.fields.len(), 1, "{conflicts:?}");
        let field = &conflict.fields[0];
        workspace
            .resolve_sync_conflict(
                conflict.kind,
                &conflict.id,
                &[SyncResolution {
                    field: field.field.clone(),
                    choice: SyncChoice::Remote,
                    detected_at: field.detected_at.clone(),
                }],
            )
            .unwrap();
        (
            conflict.title.clone(),
            field.local.clone(),
            field.remote.clone(),
        )
    }
}

#[test]
fn a_rename_a_recolor_and_two_reorders_combine() {
    for order in ORDERS {
        let mut two = two();
        two.add(0, "Drafting", Status::InProgress);
        two.add(0, "Editing", Status::InProgress);
        two.settle(FIRST);
        two.edit(
            0,
            "Drafting",
            ProjectStatusEdit {
                name: Some("Writing".into()),
                ..Default::default()
            },
        );
        two.edit(
            1,
            "Drafting",
            ProjectStatusEdit {
                color: Some(TicketTagColor::Red),
                ..Default::default()
            },
        );
        two.devices.workspaces[0]
            .move_project_status(&two.project, "Editing", StatusPlace::Before("Todo"))
            .unwrap();
        two.devices.workspaces[1]
            .move_project_status(&two.project, "Done", StatusPlace::Before("In review"))
            .unwrap();
        two.settle(order);
        assert_eq!(
            two.names(0),
            [
                "Editing",
                "Todo",
                "In progress",
                "Done",
                "In review",
                "Writing"
            ]
        );
        let writing = two.own(1).pop().unwrap();
        assert_eq!(writing.color, TicketTagColor::Red);
        two.assert_same(&[]);
    }
}

#[test]
fn two_first_changes_to_one_project_share_the_four_statuses() {
    for order in ORDERS {
        let mut two = two();
        two.add(0, "Drafting", Status::InProgress);
        two.edit(
            1,
            "Todo",
            ProjectStatusEdit {
                name: Some("Ideas".into()),
                ..Default::default()
            },
        );
        two.settle(order);
        assert_eq!(
            two.names(0),
            ["Ideas", "In progress", "In review", "Done", "Drafting"]
        );
        two.assert_same(&[]);
    }
}

#[test]
fn one_status_renamed_twice_goes_to_review_by_name() {
    let mut two = two();
    for (device, name) in [(0, "Ideas"), (1, "Backlog")] {
        two.edit(
            device,
            "Todo",
            ProjectStatusEdit {
                name: Some(name.into()),
                ..Default::default()
            },
        );
    }
    two.settle(FIRST);
    let (title, local, remote) = two.take_theirs(1);
    assert_eq!(title, "Backlog");
    assert_eq!(local, Some(SyncValue::Text("Backlog".into())));
    assert_eq!(remote, Some(SyncValue::Text("Ideas".into())));
    two.settle(FIRST);
    assert_eq!(two.names(0)[0], "Ideas");
    two.assert_same(&[]);
}

#[test]
fn a_ticket_moved_into_a_status_deleted_elsewhere_takes_the_default() {
    for order in ORDERS {
        let mut two = two();
        two.add(0, "Drafting", Status::InProgress);
        two.add(0, "Editing", Status::InProgress);
        let drafted = two.ticket(0, "Write the story");
        let moved = two.ticket(0, "Film the reel");
        two.change(0, &drafted, named("Drafting"));
        two.settle(FIRST);
        two.delete(0, "Drafting", "Editing");
        two.change(1, &moved, named("Drafting"));
        two.settle(order);
        two.assert_same(&[
            (&drafted, is(Status::InProgress, "Editing")),
            (&moved, is(Status::InProgress, "In progress")),
        ]);
    }
}

#[test]
fn a_stranded_status_keeps_a_pending_ticket_type_removal() {
    use std::io::Cursor;

    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    let reference = two.ticket(0, "Film the reel");
    two.change(0, &reference, named("Drafting"));
    let type_id = create_type(
        &mut two.devices.workspaces[0],
        "Video",
        TypeEntries::default(),
    );
    two.settle(FIRST);
    let id = two.devices.workspaces[0]
        .show_ticket(&reference)
        .unwrap()
        .id;
    let key = RemoteKey::new(RemoteKind::Ticket, &id);
    let (_, untyped) = two.devices.desks.file(&key);
    two.change(
        0,
        &reference,
        TicketPatch {
            ticket_type: Some(Some("Video".into())),
            ..Default::default()
        },
    );
    two.settle(FIRST);
    assert_eq!(
        two.devices.workspaces[1]
            .show_ticket(&reference)
            .unwrap()
            .ticket_type
            .unwrap()
            .id,
        type_id
    );

    two.change(
        0,
        &reference,
        TicketPatch {
            title: Some("Film the opening".into()),
            ..Default::default()
        },
    );
    two.devices
        .remote
        .write_unseen_before_next_update(&key, &untyped);
    two.devices.sync(0);
    // The outgoing title write displaced the untyped revision. Its removal
    // has merged locally, but won't be published until the following pass.
    let (_, content) = two.devices.desks.file(&key);
    let written = SyncRecord::parse(std::str::from_utf8(&content).unwrap()).unwrap();
    assert_eq!(written.fields["type"], SyncValue::Text(type_id));
    assert!(
        two.devices.workspaces[0]
            .show_ticket(&reference)
            .unwrap()
            .ticket_type
            .is_none()
    );

    let status_id = two
        .own(0)
        .into_iter()
        .find(|status| status.name == "Drafting")
        .unwrap()
        .id
        .unwrap();
    let status_key = RemoteKey::new(RemoteKind::ProjectStatus, &status_id);
    let (version, content) = two.devices.desks.file(&status_key);
    let mut trashed = SyncRecord::parse(std::str::from_utf8(&content).unwrap()).unwrap();
    trashed
        .fields
        .insert("trashed".into(), SyncValue::Flag(true));
    two.devices
        .remote
        .write(
            &two.devices.folder,
            &status_key,
            &trashed.display_name(),
            Some(&version),
            &mut Cursor::new(trashed.to_markdown()),
        )
        .unwrap();

    two.devices.sync(0);
    assert_eq!(
        two.shown(0, &reference),
        is(Status::InProgress, "In progress")
    );
    let (_, content) = two.devices.desks.file(&key);
    let content = std::str::from_utf8(&content).unwrap();
    let published = SyncRecord::parse(content).unwrap();
    assert!(!published.fields.contains_key("type"));
    let original_format = std::str::from_utf8(&untyped)
        .unwrap()
        .lines()
        .find(|line| line.starts_with("format: "))
        .unwrap();
    assert!(content.lines().any(|line| line == original_format));
    assert_eq!(
        published.fields["project_status"],
        SyncValue::Text(status_id)
    );
    assert_eq!(
        published.fields["title"],
        SyncValue::Text("Film the opening".into())
    );
}

/// One desktop moves a ticket to another Project while the other puts it into a status of
/// the Project it left.
#[test]
fn a_status_of_the_project_a_ticket_left_follows_the_rule_for_moving_it() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    let folder = tempfile::tempdir().unwrap();
    let projects = ["Blog", "Shop"].map(|name| {
        let path = folder.path().join(name);
        std::fs::create_dir(&path).unwrap();
        two.devices.workspaces[0]
            .create_project(name, path.to_str().unwrap())
            .unwrap()
            .id
    });
    // The shop has a status of the same name, the blog has only the built-in ones.
    two.devices.workspaces[0]
        .add_project_status(
            &projects[1],
            "Drafting",
            Status::InProgress,
            TicketTagColor::Red,
            None,
        )
        .unwrap();
    let tickets = ["Write the story", "Film the reel"].map(|title| two.ticket(0, title));
    two.settle(FIRST);
    for (reference, project) in tickets.iter().zip(&projects) {
        two.change(
            0,
            reference,
            TicketPatch {
                project_id: Some(Some(project.clone())),
                ..Default::default()
            },
        );
        two.change(1, reference, named("Drafting"));
        two.settle([1, 0]);
        // The move gave the ticket its new Project's Todo, so the two values compete.
        two.take_theirs(0);
        two.settle(FIRST);
    }
    two.assert_same(&[
        (&tickets[0], (Status::InProgress, None)),
        (&tickets[1], is(Status::InProgress, "Drafting")),
    ]);
    let shown = two.devices.workspaces[1].show_ticket(&tickets[1]).unwrap();
    assert_eq!(shown.project_status.unwrap().color, TicketTagColor::Red);
}

#[test]
fn a_status_that_changes_kind_keeps_the_ticket_moved_into_it_in_its_kind() {
    for order in ORDERS {
        let mut two = two();
        two.add(0, "Drafting", Status::InProgress);
        let drafted = two.ticket(0, "Write the story");
        let moved = two.ticket(0, "Film the reel");
        two.change(0, &drafted, named("Drafting"));
        two.settle(FIRST);
        two.edit(
            0,
            "Drafting",
            ProjectStatusEdit {
                kind: Some(Status::InReview),
                ..Default::default()
            },
        );
        two.change(1, &moved, named("Drafting"));
        two.settle(order);
        two.assert_same(&[
            (&drafted, is(Status::InReview, "Drafting")),
            (&moved, is(Status::InProgress, "In progress")),
        ]);
    }
}

#[test]
fn two_moves_of_one_ticket_within_a_kind_go_to_review() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    two.add(0, "Editing", Status::InProgress);
    let ticket = two.ticket(0, "Film the reel");
    two.settle(FIRST);
    two.change(0, &ticket, named("Drafting"));
    two.change(1, &ticket, named("Editing"));
    two.settle(FIRST);
    two.take_theirs(1);
    two.settle(FIRST);
    two.assert_same(&[(&ticket, is(Status::InProgress, "Drafting"))]);
}

#[test]
fn a_move_within_a_kind_reaches_the_other_desktops_history() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    let ticket = two.ticket(0, "Film the reel");
    two.change(
        0,
        &ticket,
        TicketPatch {
            status: Some(Status::InProgress),
            ..Default::default()
        },
    );
    two.settle(FIRST);
    two.change(0, &ticket, named("Drafting"));
    two.settle(FIRST);
    let last = two.devices.workspaces[1]
        .ticket_history(&ticket)
        .unwrap()
        .into_iter()
        .rfind(|entry| entry.kind == "status")
        .unwrap();
    let name = |status: Option<ticketd_core::ProjectStatusRef>| status.map(|own| own.name);
    assert_eq!(
        (name(last.from_project_status), name(last.to_project_status)),
        (Some("In progress".into()), Some("Drafting".into()))
    );
    let id = two.devices.workspaces[0].show_ticket(&ticket).unwrap().id;
    let (_, file) = two
        .devices
        .desks
        .file(&RemoteKey::new(RemoteKind::Ticket, id));
    assert!(String::from_utf8(file).unwrap().contains("\nformat: 20\n"));
    two.assert_same(&[(&ticket, is(Status::InProgress, "Drafting"))]);
}

#[test]
fn a_ticket_made_a_duplicate_returns_to_its_status_on_the_other_desktop() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    two.add(0, "Editing", Status::InProgress);
    let canonical = two.ticket(0, "Film the reel");
    let copy = two.ticket(0, "Film a reel");
    two.change(0, &copy, named("Editing"));
    two.devices.workspaces[0]
        .mark_duplicate(&copy, &canonical, None)
        .unwrap();
    two.settle(FIRST);
    two.devices.workspaces[1]
        .remove_duplicate(&copy, None)
        .unwrap();
    two.settle([1, 0]);
    two.assert_same(&[(&copy, is(Status::InProgress, "Editing"))]);
}

fn status_keys(two: &Two) -> Vec<RemoteKey> {
    two.statuses(0)
        .statuses
        .into_iter()
        .filter_map(|status| status.id)
        .map(|id| RemoteKey::new(RemoteKind::ProjectStatus, id))
        .collect()
}

#[test]
fn a_ticket_that_arrives_before_its_status_shows_its_kind_and_waits() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    let ticket = two.ticket(0, "Film the reel");
    two.change(0, &ticket, named("Drafting"));
    two.devices.sync(0);
    let keys = status_keys(&two);
    two.devices.remote.omit_from_next_listing(&keys);
    let run = two.devices.sync(1);
    assert_eq!(run.uploaded, 0);
    assert_eq!(two.shown(1, &ticket), (Status::InProgress, None));
    // Another change to the ticket keeps the status it waits for.
    two.devices.workspaces[1]
        .add_activity(&ticket, "Booked the light", None)
        .unwrap();
    two.settle(FIRST);
    two.assert_same(&[(&ticket, is(Status::InProgress, "Drafting"))]);
}

#[test]
fn workspace_status_files_protect_explicit_ids_and_reconcile_out_of_order() {
    workspace_status_round_trip(false);
}

#[test]
fn sharing_projects_protect_workspace_status_ids_and_accept_handwritten_names() {
    workspace_status_round_trip(true);
}

fn workspace_status_round_trip(linked: bool) {
    let mut two = two();
    let ws = &mut two.devices.workspaces[0];
    let plain = ws.create_ticket("Implicit default").unwrap();
    ws.add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let statuses = ws
        .add_workspace_status("Awaiting", Status::InReview, TicketTagColor::Purple, None)
        .unwrap();
    let project = linked.then_some(two.project.as_str());
    let ticket = ws
        .create_ticket_in_project("Explicit status", project)
        .unwrap();
    ws.change_ticket(&ticket.reference, named("Drafting"))
        .unwrap();
    two.devices.sync(0);

    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let (version, bytes) = two.devices.desks.file(&key);
    let written = String::from_utf8(bytes).unwrap();
    assert!(written.contains("\nformat: 21\n"), "{written}");
    assert!(written.contains("\nstatus: \"In progress\"\n"), "{written}");
    assert!(written.contains("\nproject_status: "), "{written}");
    assert_eq!(written.contains("\nproject: "), linked, "{written}");
    let (_, bytes) = two
        .devices
        .desks
        .file(&RemoteKey::new(RemoteKind::Ticket, &plain.id));
    assert!(String::from_utf8(bytes).unwrap().contains("\nformat: 1\n"));

    let definition_keys: Vec<_> = statuses
        .statuses
        .into_iter()
        .filter_map(|status| status.id)
        .map(|id| RemoteKey::new(RemoteKind::ProjectStatus, id))
        .collect();
    for definition in &definition_keys {
        let (_, bytes) = two.devices.desks.file(definition);
        let definition = String::from_utf8(bytes).unwrap();
        assert!(definition.contains("\nformat: 21\n"), "{definition}");
        assert!(definition.contains("\nworkspace: true\n"), "{definition}");
        assert!(!definition.contains("\nproject: "), "{definition}");
    }
    two.devices.remote.omit_from_next_listing(&definition_keys);
    assert_eq!(two.devices.sync(1).uploaded, 0);
    assert_eq!(two.shown(1, &ticket.reference), (Status::InProgress, None));
    two.devices.sync(1);
    assert_eq!(
        two.shown(1, &ticket.reference),
        is(Status::InProgress, "Drafting")
    );
    assert_eq!(two.devices.desks.file(&key).0, version);

    let handwritten = written
        .lines()
        .filter(|line| !line.starts_with("project_status: "))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("status: \"In progress\"", "status: aWaItInG");
    two.devices
        .remote
        .write(
            &two.devices.folder,
            &key,
            "Explicit status.md",
            Some(&version),
            &mut std::io::Cursor::new(handwritten),
        )
        .unwrap();
    two.settle([1, 0]);
    assert_eq!(
        two.shown(0, &ticket.reference),
        is(Status::InReview, "Awaiting")
    );
    assert_eq!(
        two.shown(1, &ticket.reference),
        is(Status::InReview, "Awaiting")
    );
}

#[test]
fn sync_cannot_reassign_a_status_that_already_has_an_owner() {
    let mut two = two();
    let workspace = &mut two.devices.workspaces[0];
    let color = TicketTagColor::Teal;
    let local = workspace
        .add_project_status(&two.project, "Checking", Status::InReview, color, None)
        .unwrap();
    let shared = workspace
        .add_workspace_status("Drafting", Status::InProgress, color, None)
        .unwrap();
    for (listed, name, project) in [
        (shared, "Drafting", None),
        (local, "Checking", Some(two.project.as_str())),
    ] {
        let id = listed
            .statuses
            .into_iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
            .unwrap();
        let ticket = workspace
            .create_ticket_in_project("Film the reel", project)
            .unwrap();
        workspace
            .change_ticket(&ticket.reference, named(name))
            .unwrap();
        let original = workspace
            .export_sync_record(SyncKind::ProjectStatus, &id)
            .unwrap();
        let mut changed = original.clone();
        changed.fields.remove("workspace");
        changed.fields.remove("project");
        assert!(workspace.apply_sync_record(&changed).is_err());
        if project.is_some() {
            changed
                .fields
                .insert("workspace".into(), SyncValue::Flag(true));
        } else {
            changed
                .fields
                .insert("project".into(), SyncValue::Text(two.project.clone()));
        }
        assert!(workspace.apply_sync_record(&changed).is_err());
        assert_eq!(
            workspace
                .export_sync_record(SyncKind::ProjectStatus, &id)
                .unwrap()
                .fields,
            original.fields
        );
        assert_eq!(
            workspace
                .show_ticket(&ticket.reference)
                .unwrap()
                .project_status
                .unwrap()
                .name,
            name
        );
    }
}

#[test]
fn sharing_project_keeps_a_workspace_choice_while_private_statuses_arrive_and_leave() {
    let mut two = two();
    two.devices.workspaces[0]
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let ticket = two.ticket(0, "Film the reel");
    two.change(0, &ticket, named("Drafting"));
    two.settle(FIRST);
    let id = two.devices.workspaces[0].show_ticket(&ticket).unwrap().id;
    let ticket_key = RemoteKey::new(RemoteKind::Ticket, id);
    let protected = two.devices.desks.file(&ticket_key);

    let private = "fecaee02-61c9-437b-89bf-67950c38cb2f";
    let key = RemoteKey::new(RemoteKind::ProjectStatus, private);
    let file = format!(
        "---\nkind: project_status\nformat: 1\nid: \"{private}\"\nproject: \"{}\"\nname: \"Private draft\"\nstatus_kind: \"In progress\"\ncolor: \"teal\"\nposition: \"100\"\ndefault: true\ntrashed: false\n---\n",
        two.project
    );
    let version = two
        .devices
        .remote
        .write(
            &two.devices.folder,
            &key,
            "Private draft.md",
            None,
            &mut std::io::Cursor::new(&file),
        )
        .unwrap()
        .version;
    two.settle(FIRST);
    assert_eq!(
        two.shown(0, &ticket),
        is(Status::InProgress, "Private draft")
    );
    assert_eq!(
        two.shown(1, &ticket),
        is(Status::InProgress, "Private draft")
    );
    assert_eq!(two.devices.desks.file(&ticket_key), protected);

    let removed = file.replace("trashed: false", "trashed: true");
    two.devices
        .remote
        .write(
            &two.devices.folder,
            &key,
            "Private draft.md",
            Some(&version),
            &mut std::io::Cursor::new(removed),
        )
        .unwrap();
    two.settle([1, 0]);
    two.assert_same(&[(&ticket, is(Status::InProgress, "Drafting"))]);
    assert_eq!(two.devices.desks.file(&ticket_key), protected);
}

#[test]
fn legacy_statuses_without_a_project_stay_dormant() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Unlinked ticket").unwrap();
    let file = "---\nkind: project_status\nformat: 1\nid: \"b2fea2ab-1292-4124-9b17-8b8a57b8ab10\"\nname: \"Draft\"\nstatus_kind: \"Todo\"\ncolor: \"teal\"\nposition: \"1\"\ndefault: true\ntrashed: false\n---\n";
    let legacy = SyncRecord::parse(file).unwrap();
    workspace.apply_sync_record(&legacy).unwrap();
    assert!(!workspace.workspace_statuses().unwrap().own);
    assert!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .project_status
            .is_none()
    );
    let malformed = file.replace(
        "format: 1",
        "format: 21\nworkspace: true\nproject: \"bad-project-id\"",
    );
    assert!(SyncRecord::parse(&malformed).is_err());
    let conflicting = malformed.replace("bad-project-id", "b3dbc4f4-cbc0-4fa5-9609-a57aef750592");
    assert!(SyncRecord::parse(&conflicting).is_err());
}

#[test]
fn restored_workspace_statuses_keep_their_ids_and_export_names() {
    restored_workspace_statuses(false);
}

#[test]
fn a_restored_sharing_project_keeps_its_workspace_status_choices() {
    restored_workspace_statuses(true);
}

fn restored_workspace_statuses(linked: bool) {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let statuses = workspace
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let id = statuses
        .statuses
        .into_iter()
        .find(|status| status.name == "Drafting")
        .unwrap()
        .id
        .unwrap();
    let project = linked.then(|| {
        workspace
            .create_project("Press kit", dir.path().to_str().unwrap())
            .unwrap()
            .id
    });
    let ticket = workspace
        .create_ticket_in_project("Film the reel", project.as_deref())
        .unwrap();
    workspace
        .change_ticket(&ticket.reference, named("Drafting"))
        .unwrap();
    let backup = dir.path().join("before-deletion.sqlite3");
    workspace.backup(&backup).unwrap();
    workspace
        .delete_workspace_status("Drafting", Some("In progress"), None)
        .unwrap();
    drop(workspace);
    Workspace::restore(&database, &backup).unwrap();
    let workspace = Workspace::open(database).unwrap();
    assert_eq!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .project_status
            .unwrap()
            .id,
        id
    );
    let export = workspace.export().unwrap();
    let definition = export["project_statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap();
    assert!(definition["project_id"].is_null());
    assert_eq!(definition["name"], "Drafting");
    let exported = &export["tickets"][0];
    assert_eq!(exported["project_id"], serde_json::json!(project));
    assert_eq!(exported["project_status_id"], id);
    let markdown = workspace.ticket_export_markdown(&ticket.reference).unwrap();
    assert!(
        markdown.contains("project_status: \"Drafting\""),
        "{markdown}"
    );
    assert!(!markdown.contains(&id), "{markdown}");
}

#[test]
fn undoing_a_deletion_brings_back_the_ticket_moved_into_the_status_elsewhere() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    let ticket = two.ticket(0, "Film the reel");
    two.settle(FIRST);
    let removal = two.devices.workspaces[0]
        .delete_project_status(&two.project, "Drafting", None, None)
        .unwrap();
    two.change(1, &ticket, named("Drafting"));
    two.settle(FIRST);
    two.assert_same(&[(&ticket, is(Status::InProgress, "In progress"))]);
    two.devices.workspaces[0]
        .undo_project_status_removal(&removal)
        .unwrap();
    two.settle(FIRST);
    two.assert_same(&[(&ticket, is(Status::InProgress, "Drafting"))]);
}

#[test]
fn deleting_the_last_canceled_status_reaches_the_other_desktop_and_so_does_undo() {
    let mut two = two();
    two.add(0, "Rejected", Status::Canceled);
    let ticket = two.ticket(0, "Film the reel");
    two.change(0, &ticket, named("Rejected"));
    two.settle(FIRST);
    let removal = two.devices.workspaces[0]
        .delete_project_status(&two.project, "Rejected", None, None)
        .unwrap();
    two.settle(FIRST);
    two.assert_same(&[(&ticket, (Status::Canceled, None))]);
    let id = two.devices.workspaces[0].show_ticket(&ticket).unwrap().id;
    let (_, file) = two
        .devices
        .desks
        .file(&RemoteKey::new(RemoteKind::Ticket, id));
    assert!(!String::from_utf8(file).unwrap().contains("project_status"));
    two.devices.workspaces[0]
        .undo_project_status_removal(&removal)
        .unwrap();
    two.settle(FIRST);
    two.assert_same(&[(&ticket, is(Status::Canceled, "Rejected"))]);
}

#[test]
fn two_statuses_of_one_name_both_stay_and_the_name_picks_neither() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    two.settle(FIRST);
    two.add(0, "Editing", Status::InProgress);
    two.add(1, "Editing", Status::InProgress);
    two.settle(FIRST);
    assert_eq!(
        two.names(0)
            .iter()
            .filter(|name| *name == "Editing")
            .count(),
        2
    );
    let ticket = two.ticket(0, "Film the reel");
    let error = two.devices.workspaces[0]
        .change_ticket(&ticket, named("editing"))
        .unwrap_err();
    assert!(error.to_string().contains("two statuses"), "{error}");
    // Either one stays editable.
    let second = two.own(0).pop().unwrap().id.unwrap();
    two.edit(
        0,
        &second,
        ProjectStatusEdit {
            color: Some(TicketTagColor::Red),
            ..Default::default()
        },
    );
}

#[test]
fn a_wrong_status_file_is_skipped_and_the_rest_still_syncs() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    two.settle(FIRST);
    let key = status_keys(&two).pop().unwrap();
    let (version, bytes) = two.devices.desks.file(&key);
    let wrong = String::from_utf8(bytes)
        .unwrap()
        .replace("color: \"teal\"", "color: \"pink\"");
    let folder = two.devices.folder.clone();
    two.devices
        .remote
        .write(
            &folder,
            &key,
            "Drafting.md",
            Some(&version),
            &mut std::io::Cursor::new(wrong.into_bytes()),
        )
        .unwrap();
    let ticket = two.ticket(0, "Film the reel");
    two.devices.sync(0);
    let run = two.devices.sync(1);
    assert_eq!(run.skipped, 1);
    assert_eq!(two.shown(1, &ticket), is(Status::Todo, "Todo"));
    assert_eq!(two.names(1).last().unwrap(), "Drafting");
}

#[test]
fn status_origins_use_format_1_for_base_statuses_20_for_project_statuses_and_23_for_today_days() {
    let mut two = two();
    let plain = two.ticket(0, "Write the story");
    for status in [Status::InProgress, Status::Done] {
        two.change(
            0,
            &plain,
            TicketPatch {
                status: Some(status),
                ..Default::default()
            },
        );
    }
    two.add(0, "Drafting", Status::InProgress);
    two.add(0, "Published", Status::Done);
    let ticket = two.ticket(0, "Film the reel");
    two.change(0, &ticket, named("Drafting"));
    two.change(0, &ticket, named("Published"));

    let workspace = &two.devices.workspaces[0];
    let mut origins = Vec::new();
    for id in workspace.sync_record_ids(SyncKind::RecordOrigin).unwrap() {
        let record = workspace
            .export_sync_record(SyncKind::RecordOrigin, &id)
            .unwrap();
        let Some(SyncValue::Text(status)) = record.fields.get("to_status") else {
            continue;
        };
        let text = record.to_markdown();
        let format = text
            .lines()
            .find_map(|line| line.strip_prefix("format: "))
            .unwrap();
        assert_eq!(ticketd_core::SyncRecord::parse(&text).unwrap(), record);
        origins.push((
            format.to_owned(),
            status.clone(),
            record.fields.contains_key("to_status_id"),
            record.fields.contains_key("today_day"),
        ));
    }
    origins.sort_unstable();
    assert_eq!(
        origins,
        [
            ("1".to_owned(), "In progress".to_owned(), false, false),
            ("20".to_owned(), "In progress".to_owned(), true, false),
            ("23".to_owned(), "Done".to_owned(), false, true),
            ("23".to_owned(), "Done".to_owned(), true, true),
        ],
    );
}

/// A Project whose one ticket is in a red Drafting status listed first.
fn drafting() -> (tempfile::TempDir, Workspace, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    let project = workspace
        .create_project("Press kit", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    workspace
        .add_project_status(
            &project,
            "Drafting",
            Status::InProgress,
            TicketTagColor::Red,
            Some(StatusPlace::Before("Todo")),
        )
        .unwrap();
    let ticket = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    workspace.change_ticket(&ticket, named("Drafting")).unwrap();
    (dir, workspace, project, ticket)
}

#[test]
fn a_restored_backup_holds_the_statuses_and_the_ticket_values() {
    let (dir, mut workspace, project, ticket) = drafting();
    let statuses = workspace.project_statuses(&project).unwrap();
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    workspace
        .delete_project_status(&project, "Drafting", Some("Done"), None)
        .unwrap();
    drop(workspace);
    Workspace::restore(dir.path().join("w.sqlite3"), &backup).unwrap();
    let workspace = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    assert_eq!(workspace.project_statuses(&project).unwrap(), statuses);
    let restored = workspace.show_ticket(&ticket).unwrap();
    assert_eq!(restored.project_status.unwrap().name, "Drafting");
}

#[test]
fn a_backup_restores_an_explicit_built_in_source_with_private_definitions_present() {
    use ticketd_core::{ProjectStatusSource, ProjectStatusSourceOutcome};

    let (dir, mut workspace, project, ticket) = drafting();
    let source = ProjectStatusSource::BuiltIn;
    let preview = workspace
        .preview_project_status_source(&project, source)
        .unwrap();
    assert!(matches!(
        workspace
            .change_project_status_source(&project, source, &preview)
            .unwrap(),
        ProjectStatusSourceOutcome::Applied(_)
    ));
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    drop(workspace);

    Workspace::restore(dir.path().join("w.sqlite3"), &backup).unwrap();
    let restored = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    assert_eq!(restored.project_status_source(&project).unwrap(), source);
    let ticket = restored.show_ticket(&ticket).unwrap();
    assert_eq!(ticket.status, Status::InProgress);
    assert!(ticket.project_status.is_none());
    assert_eq!(
        restored.export().unwrap()["projects"][0]["status_source"],
        "built_in"
    );
}

#[test]
fn the_json_export_holds_the_statuses_and_the_ticket_values() {
    let (_dir, workspace, _, _) = drafting();
    let export = workspace.export().unwrap();
    let drafting = export["project_statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|status| status["name"] == "Drafting")
        .unwrap();
    assert_eq!(drafting["kind"], "In progress");
    assert_eq!(drafting["color"], "red");
    assert!(drafting["position"].as_i64().unwrap() < 1000);
    assert_eq!(export["tickets"][0]["project_status_id"], drafting["id"]);
    assert_eq!(export["projects"][0]["status_source"], "private");
}

#[test]
fn an_exported_tickets_markdown_names_its_project_status() {
    let (dir, workspace, _, ticket) = drafting();
    let exported = workspace
        .export_markdown_with_files(
            MarkdownExportSource::Ticket {
                reference: ticket.clone(),
            },
            dir.path(),
        )
        .unwrap();
    let text = std::fs::read_to_string(exported.directory.join("content.md")).unwrap();
    assert!(
        text.starts_with("---\nproject_status: \"Drafting\"\n---\n\n# "),
        "{text}"
    );
    let copied = workspace.ticket_export_markdown(&ticket).unwrap();
    assert!(
        copied.starts_with("---\nproject_status: \"Drafting\"\n---\n\n# "),
        "{copied}"
    );
}

#[test]
fn a_kind_chosen_while_the_status_is_waiting_replaces_it() {
    let mut two = two();
    two.add(0, "Drafting", Status::InProgress);
    let ticket = two.ticket(0, "Film the reel");
    two.change(0, &ticket, named("Drafting"));
    two.devices.sync(0);
    let keys = status_keys(&two);
    two.devices.remote.omit_from_next_listing(&keys);
    two.devices.sync(1);
    let shown = two.devices.workspaces[1].show_ticket(&ticket).unwrap();
    two.change(
        1,
        &ticket,
        TicketPatch {
            status: Some(Status::InReview),
            ..Default::default()
        },
    );
    two.settle([1, 0]);
    two.assert_same(&[(&ticket, is(Status::InReview, "In review"))]);
    // The file no longer names the status that was waiting.
    let drafting = two
        .statuses(0)
        .statuses
        .into_iter()
        .find(|status| status.name == "Drafting")
        .and_then(|status| status.id)
        .unwrap();
    let key = RemoteKey::new(RemoteKind::Ticket, shown.id);
    let file = String::from_utf8(two.devices.desks.file(&key).1).unwrap();
    assert!(!file.contains(&drafting), "{file}");
}

#[test]
fn every_status_deleted_between_two_desktops_leaves_a_project_that_can_start_again() {
    let mut two = two();
    two.add(0, "Backlog", Status::Todo);
    two.add(0, "Shipped", Status::Done);
    two.settle(FIRST);
    // Each desktop keeps a Todo and a Done status; the other one deletes those.
    two.delete(0, "Todo", "Backlog");
    two.delete(0, "Done", "Shipped");
    two.delete(1, "Backlog", "Todo");
    two.delete(1, "Shipped", "Done");
    two.delete(0, "In progress", "Backlog");
    two.delete(0, "In review", "Backlog");
    two.settle(FIRST);
    assert_eq!(two.names(0), [""; 0]);

    two.add(0, "Drafting", Status::InProgress);
    two.settle(FIRST);
    assert_eq!(
        two.names(1),
        ["Todo", "In progress", "In review", "Done", "Drafting"]
    );
    two.assert_same(&[]);
}

#[test]
fn two_desktops_that_move_the_same_status_agree_and_nothing_waits_for_review() {
    for order in ORDERS {
        let mut two = two();
        two.add(0, "Drafting", Status::InProgress);
        two.settle(FIRST);
        for (device, place) in [
            (0, StatusPlace::Before("Todo")),
            (1, StatusPlace::After("Todo")),
        ] {
            two.devices.workspaces[device]
                .move_project_status(&two.project, "Done", place)
                .unwrap();
        }
        two.settle(order);
        two.assert_same(&[]);
    }
}

/// The desk's Workspace as `backup` left it, connected to the folder again.
fn restore_the_desk(devices: &mut Devices, backup: &std::path::Path) {
    let path = devices.desks.directory.path().join("desk");
    drop(devices.workspaces.remove(0));
    Workspace::restore(&path, backup).unwrap();
    let mut desk = Workspace::open(&path).unwrap();
    desk.sync_reconnect(&devices.remote).unwrap();
    devices.workspaces.insert(0, desk);
}

/// Two desktops whose journal lets one be restored, sharing a Project.
fn restorable() -> (Devices, String, tempfile::TempDir) {
    let mut devices = Devices::with_rollback_journal(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let project = devices.workspaces[0]
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    for device in [0, 1] {
        devices.sync(device);
    }
    (devices, project, checkout)
}

fn both(devices: &mut Devices) {
    for device in [0, 1, 0, 1] {
        devices.sync(device);
    }
}

fn rename(workspace: &mut Workspace, project: &str, from: &str, to: &str) {
    let edit = ProjectStatusEdit {
        name: Some(to.into()),
        ..Default::default()
    };
    workspace.edit_project_status(project, from, edit).unwrap();
}

fn status_names(workspace: &Workspace, project: &str) -> Vec<String> {
    let listed = workspace.project_statuses(project).unwrap();
    listed
        .statuses
        .into_iter()
        .map(|status| status.name)
        .collect()
}

/// What waits for review on the desk: the records' kinds, and their fields' names.
fn in_review(workspace: &Workspace) -> Vec<(SyncKind, Vec<String>)> {
    let mut waiting: Vec<_> = workspace
        .sync_conflicts()
        .unwrap()
        .into_iter()
        .map(|conflict| {
            let mut fields: Vec<_> = conflict.fields.into_iter().map(|f| f.field).collect();
            fields.sort();
            (conflict.kind, fields)
        })
        .collect();
    waiting.sort_by_key(|(_, fields)| fields.clone());
    waiting
}

#[test]
fn a_restored_older_name_of_a_built_in_status_goes_to_review() {
    let (mut devices, project, _checkout) = restorable();
    rename(&mut devices.workspaces[0], &project, "Todo", "Ideas");
    both(&mut devices);
    let backup = devices.desks.directory.path().join("backup.sqlite3");
    devices.workspaces[0].backup(&backup).unwrap();
    rename(&mut devices.workspaces[0], &project, "Ideas", "Todo");
    both(&mut devices);

    restore_the_desk(&mut devices, &backup);
    both(&mut devices);

    // As with any field, the restored desktop keeps its value and is asked.
    assert_eq!(
        in_review(&devices.workspaces[0]),
        [(SyncKind::ProjectStatus, vec!["name".to_owned()])]
    );
}

#[test]
fn a_backup_older_than_a_rename_and_a_deletion_asks_about_each_difference() {
    let (mut devices, project, _checkout) = restorable();
    let desk = &mut devices.workspaces[0];
    desk.add_project_status(
        &project,
        "Drafting",
        Status::InProgress,
        TicketTagColor::Red,
        None,
    )
    .unwrap();
    desk.add_project_field(&project, "Channel", FieldType::Single, false, &[], None)
        .unwrap();
    for option in ["Print", "Blog"] {
        desk.add_field_option(&project, "Channel", option, TicketTagColor::Neutral, None)
            .unwrap();
    }
    both(&mut devices);
    let backup = devices.desks.directory.path().join("backup.sqlite3");
    devices.workspaces[0].backup(&backup).unwrap();
    let desk = &mut devices.workspaces[0];
    rename(desk, &project, "Drafting", "Writing");
    desk.delete_project_status(&project, "In review", Some("Done"), None)
        .unwrap();
    desk.edit_field_option(&project, "Channel", "Print", Some("Paper"), None)
        .unwrap();
    desk.delete_field_option(&project, "Channel", "Blog")
        .unwrap();
    both(&mut devices);

    restore_the_desk(&mut devices, &backup);
    both(&mut devices);

    // The restored desktop keeps what it has, and is asked about each.
    let waiting = in_review(&devices.workspaces[0]);
    for expected in [
        (SyncKind::ProjectStatus, "name"),
        (SyncKind::ProjectStatus, "trashed"),
        (SyncKind::TicketFieldOption, "name"),
        (SyncKind::TicketFieldOption, "trashed"),
    ] {
        assert!(
            waiting.iter().any(|(kind, fields)| *kind == expected.0
                && fields.iter().any(|field| field == expected.1)),
            "{expected:?} is missing from {waiting:?}"
        );
    }
}

#[test]
fn a_restore_does_not_ask_about_a_deleted_status_a_ticket_waits_for() {
    let (mut devices, project, _checkout) = restorable();
    let desk = &mut devices.workspaces[0];
    desk.add_project_status(
        &project,
        "Drafting",
        Status::InProgress,
        TicketTagColor::Red,
        None,
    )
    .unwrap();
    let ticket = desk
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    both(&mut devices);
    devices.workspaces[0]
        .change_ticket(&ticket, named("Drafting"))
        .unwrap();
    let removal = devices.workspaces[1]
        .delete_project_status(&project, "Drafting", None, None)
        .unwrap();
    both(&mut devices);
    both(&mut devices);
    let shown = |devices: &Devices| {
        [0, 1].map(|device| {
            let ticket = devices.workspaces[device].show_ticket(&ticket).unwrap();
            ticket.project_status.unwrap().name
        })
    };
    assert_eq!(shown(&devices), ["In progress", "In progress"]);

    let backup = devices.desks.directory.path().join("backup.sqlite3");
    devices.workspaces[0].backup(&backup).unwrap();
    restore_the_desk(&mut devices, &backup);
    both(&mut devices);

    assert_eq!(in_review(&devices.workspaces[0]), []);
    assert_eq!(shown(&devices), ["In progress", "In progress"]);
    // The desk was still waiting for the status.
    devices.workspaces[1]
        .undo_project_status_removal(&removal)
        .unwrap();
    both(&mut devices);
    assert_eq!(shown(&devices), ["Drafting", "Drafting"]);
}

#[test]
fn a_backup_from_before_a_project_had_statuses_and_fields_takes_the_shared_ones() {
    let (mut devices, project, _checkout) = restorable();
    let reference = devices.workspaces[0]
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    both(&mut devices);
    let backup = devices.desks.directory.path().join("backup.sqlite3");
    devices.workspaces[0].backup(&backup).unwrap();
    let desk = &mut devices.workspaces[0];
    desk.add_project_status(
        &project,
        "Drafting",
        Status::InProgress,
        TicketTagColor::Red,
        None,
    )
    .unwrap();
    desk.add_project_field(&project, "Budget", FieldType::Number, false, &[], None)
        .unwrap();
    desk.change_ticket(
        &reference,
        TicketPatch {
            project_status: Some("Drafting".into()),
            fields: [("Budget".to_owned(), 10.into())].into(),
            ..Default::default()
        },
    )
    .unwrap();
    both(&mut devices);

    restore_the_desk(&mut devices, &backup);
    both(&mut devices);

    // The ticket's kind changed since the backup, so the desk is asked about it.
    let waiting = in_review(&devices.workspaces[0]);
    assert!(
        matches!(waiting.as_slice(), [(SyncKind::Ticket, fields)]
            if fields.iter().any(|field| field == "status")),
        "{waiting:?}"
    );
    for workspace in &devices.workspaces {
        assert!(status_names(workspace, &project).contains(&"Drafting".to_owned()));
        assert_eq!(workspace.project_fields(&project).unwrap().len(), 1);
    }
    // What only the folder had is taken.
    let desk = devices.workspaces[0].show_ticket(&reference).unwrap();
    assert_eq!(desk.fields[0].value, 10);
}

#[test]
fn a_custom_review_status_keeps_the_same_cycle_on_both_desktops() {
    let mut two = two();
    two.add(0, "Proofing", Status::InReview);
    let ticket = two.ticket(0, "Review the reel");
    two.devices.workspaces[0].act_from_command_line().unwrap();
    two.change(
        0,
        &ticket,
        TicketPatch {
            status: Some(Status::InReview),
            ..Default::default()
        },
    );
    two.settle(FIRST);
    let cycle_id = |desk: &Workspace| {
        desk.inbox_attention()
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.reference == ticket && entry.review_cycle.is_some())
            .unwrap()
            .review_cycle
            .unwrap()
            .id
    };
    assert_eq!(two.shown(0, &ticket), is(Status::InReview, "In review"));
    let before = cycle_id(&two.devices.workspaces[0]);
    assert_eq!(cycle_id(&two.devices.workspaces[1]), before);
    two.change(0, &ticket, named("Proofing"));
    two.settle(FIRST);
    two.assert_same(&[(&ticket, is(Status::InReview, "Proofing"))]);
    for desk in &two.devices.workspaces {
        assert_eq!(cycle_id(desk), before);
    }
}

#[test]
fn two_offline_copies_keep_one_set_and_late_private_statuses_stay_dormant() {
    use ticketd_core::{ProjectStatusSource, ProjectStatusSourceOutcome};

    for order in ORDERS {
        let mut two = two();
        let ws = &mut two.devices.workspaces[0];
        ws.add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
            .unwrap();
        let ticket = two.ticket(0, "Film the reel");
        two.change(0, &ticket, named("Next"));
        two.settle(FIRST);

        let choose = |ws: &mut Workspace, source| {
            let preview = ws
                .preview_project_status_source(&two.project, source)
                .unwrap();
            assert!(matches!(
                ws.change_project_status_source(&two.project, source, &preview)
                    .unwrap(),
                ProjectStatusSourceOutcome::Applied(_)
            ));
        };
        for ws in &mut two.devices.workspaces {
            choose(ws, ProjectStatusSource::Private);
        }
        two.settle(order);
        two.assert_same(&[(&ticket, is(Status::Todo, "Next"))]);
        for ws in &two.devices.workspaces {
            let statuses = ws.project_statuses(&two.project).unwrap();
            assert_eq!(
                statuses
                    .statuses
                    .iter()
                    .filter(|row| row.kind == Status::Todo)
                    .count(),
                2
            );
            assert!(in_review(ws).is_empty());
        }

        let ws = &mut two.devices.workspaces[0];
        let preview = ws
            .preview_project_status_source(&two.project, ProjectStatusSource::Workspace)
            .unwrap();
        assert!(matches!(
            ws.change_project_status_source(&two.project, ProjectStatusSource::Workspace, &preview)
                .unwrap(),
            ProjectStatusSourceOutcome::Applied(_)
        ));
        two.add(1, "Waiting", Status::Todo);
        two.settle(order);
        two.assert_same(&[(&ticket, is(Status::Todo, "Next"))]);
        for ws in &two.devices.workspaces {
            assert_eq!(
                ws.project_status_source(&two.project).unwrap(),
                ProjectStatusSource::Workspace
            );
            assert!(
                !ws.project_statuses(&two.project)
                    .unwrap()
                    .statuses
                    .iter()
                    .any(|row| row.name == "Waiting")
            );
            assert!(in_review(ws).is_empty());
        }
    }
}

#[test]
fn explicit_project_source_waits_for_copied_definitions_without_uploading_a_substitute() {
    use ticketd_core::{ProjectStatusSource, ProjectStatusSourceOutcome};

    let mut two = two();
    two.devices.workspaces[0]
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    let ticket = two.ticket(0, "Film the reel");
    two.change(0, &ticket, named("Next"));
    two.settle(FIRST);

    let ws = &mut two.devices.workspaces[0];
    let source = ProjectStatusSource::Private;
    let preview = ws
        .preview_project_status_source(&two.project, source)
        .unwrap();
    assert!(matches!(
        ws.change_project_status_source(&two.project, source, &preview)
            .unwrap(),
        ProjectStatusSourceOutcome::Applied(_)
    ));
    let ticket_id = ws.show_ticket(&ticket).unwrap().id;
    let copied_keys = status_keys(&two);
    two.devices.sync(0);
    let project_key = RemoteKey::new(RemoteKind::Project, &two.project);
    let (_, choice) = two.devices.desks.file(&project_key);
    let choice = String::from_utf8(choice).unwrap();
    assert!(choice.contains("\nformat: 21\n"));
    assert!(choice.contains("\nstatus_source: \"private\"\n"));

    let ticket_key = RemoteKey::new(RemoteKind::Ticket, ticket_id);
    let uploaded = two.devices.desks.file(&ticket_key);
    two.devices.remote.omit_from_next_listing(&copied_keys);
    assert_eq!(two.devices.sync(1).uploaded, 0);
    assert_eq!(
        two.devices.workspaces[1]
            .project_status_source(&two.project)
            .unwrap(),
        source
    );
    assert_eq!(two.shown(1, &ticket), (Status::Todo, None));
    two.settle([1, 0]);
    two.assert_same(&[(&ticket, is(Status::Todo, "Next"))]);
    assert_eq!(two.devices.desks.file(&ticket_key), uploaded);
}

const BUG_WORKFLOW: &str = "b036dc0c-70d0-4d27-885a-85d83380c15a";
const BUG_STEP: &str = "b6731bfd-ff93-40a0-85cf-ecc948de42a2";

fn named_workflow_fixture() -> (Devices, String) {
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let here = &mut devices.workspaces[0];
    let bug =
        super::ticket_type_sync::create_type(here, "Bug", ticketd_core::TypeEntries::default());
    let workflow = SyncRecord::parse(&format!(
        "---\nkind: workflow\nformat: 25\nid: {BUG_WORKFLOW}\nname: Bug Fixing\n---\n"
    ))
    .unwrap();
    let step = SyncRecord::parse(&format!(
        "---\nkind: project_status\nformat: 25\nid: {BUG_STEP}\nworkflow: {BUG_WORKFLOW}\nname: Triage\nstatus_kind: Todo\ncolor: teal\nposition: '0'\ndefault: true\nstart: true\n---\n"
    ))
    .unwrap();
    let mut kind = here.export_sync_record(SyncKind::TicketType, &bug).unwrap();
    kind.fields
        .insert("workflow".into(), SyncValue::Text(BUG_WORKFLOW.into()));
    for record in [workflow, step, kind] {
        assert_eq!(here.apply_sync_record(&record).unwrap(), []);
    }
    (devices, bug)
}

#[test]
fn named_workflow_ticket_waits_for_definitions_and_does_not_download_again_until_ready() {
    use ticketd_core::sync::remote::RemoteOp;

    let (mut devices, bug) = named_workflow_fixture();
    let here = &mut devices.workspaces[0];
    let ticket = here.create_ticket("Restore sign-in").unwrap();
    let mut typed = here
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    typed.fields.insert("type".into(), SyncValue::Text(bug));
    typed
        .fields
        .insert("project_status".into(), SyncValue::Text(BUG_STEP.into()));
    assert_eq!(here.apply_sync_record(&typed).unwrap(), []);
    devices.remote.reverse_listings(true);
    devices.sync(0);

    let workflow = RemoteKey::new(RemoteKind::Workflow, BUG_WORKFLOW);
    let step = RemoteKey::new(RemoteKind::ProjectStatus, BUG_STEP);
    assert!(devices.remote.remove_file(&devices.folder, &workflow));
    assert!(devices.remote.remove_file(&devices.folder, &step));
    assert_eq!(devices.sync(1).uploaded, 0);
    assert!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .is_err()
    );

    let calls = devices.remote.calls().len();
    assert_eq!(devices.sync(1).uploaded, 0);
    assert!(!devices.remote.calls()[calls..].contains(&RemoteOp::Download));
    assert!(devices.remote.restore_file(&devices.folder, &workflow));
    assert_eq!(devices.sync(1).uploaded, 0);
    assert!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .is_err()
    );

    assert!(devices.remote.restore_file(&devices.folder, &step));
    assert_eq!(devices.sync(1).uploaded, 0);
    let arrived = devices.workspaces[1]
        .show_ticket(&ticket.reference)
        .unwrap();
    assert_eq!(arrived.ticket_type.unwrap().name, "Bug");
    assert_eq!(arrived.project_status.unwrap().id, BUG_STEP);
    let arrived_step = devices.workspaces[1]
        .export_sync_record(SyncKind::ProjectStatus, BUG_STEP)
        .unwrap();
    assert_eq!(
        arrived_step.fields.get("start"),
        Some(&SyncValue::Flag(true))
    );
    assert!(devices.workspaces[1].dirty_records().unwrap().is_empty());
    assert!(devices.workspaces[1].sync_notices().unwrap().is_empty());
}

#[test]
fn named_workflow_step_merges_independent_edits_and_retains_both_conflicting_names() {
    let (mut devices, _) = named_workflow_fixture();
    devices.sync(0);
    devices.sync(1);
    let legacy = devices.workspaces[0]
        .add_workspace_status(
            "Ready to review",
            Status::InReview,
            TicketTagColor::Teal,
            None,
        )
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Ready to review")
        .unwrap()
        .id
        .unwrap();

    let edit = |workspace: &mut Workspace, name, value| {
        let mut record = workspace
            .export_sync_record(SyncKind::ProjectStatus, BUG_STEP)
            .unwrap();
        record.fields.insert(name, value);
        assert_eq!(workspace.apply_sync_record(&record).unwrap(), []);
    };
    edit(
        &mut devices.workspaces[0],
        "name".into(),
        SyncValue::Text("Investigate".into()),
    );
    edit(
        &mut devices.workspaces[1],
        "color".into(),
        SyncValue::Text("purple".into()),
    );
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 0);
    devices.sync(0);
    for workspace in &devices.workspaces {
        let record = workspace
            .export_sync_record(SyncKind::ProjectStatus, BUG_STEP)
            .unwrap();
        assert_eq!(record.fields["name"], SyncValue::Text("Investigate".into()));
        assert_eq!(record.fields["color"], SyncValue::Text("purple".into()));
    }

    let (_, legacy_file) = devices
        .desks
        .file(&RemoteKey::new(RemoteKind::ProjectStatus, legacy));
    assert!(
        std::str::from_utf8(&legacy_file)
            .unwrap()
            .contains("\nformat: 21\n")
    );
    edit(
        &mut devices.workspaces[0],
        "name".into(),
        SyncValue::Text("Confirm".into()),
    );
    edit(
        &mut devices.workspaces[1],
        "name".into(),
        SyncValue::Text("Reproduce".into()),
    );
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);
    let review = devices.workspaces[1]
        .sync_conflict(SyncKind::ProjectStatus, BUG_STEP)
        .unwrap();
    assert_eq!(review.fields.len(), 1);
    let field = &review.fields[0];
    assert_eq!(field.field, "name");
    assert_eq!(field.local, Some(SyncValue::Text("Reproduce".into())));
    assert_eq!(field.remote, Some(SyncValue::Text("Confirm".into())));
}

#[test]
fn older_writer_step_is_carried_without_losing_the_chosen_id() {
    use std::io::Cursor;

    let (mut devices, bug) = named_workflow_fixture();
    let here = &mut devices.workspaces[0];
    let legacy = here
        .add_workspace_status("Legacy intake", Status::Todo, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Legacy intake")
        .unwrap()
        .id
        .unwrap();
    let ticket = here.create_ticket("Restore sign-in").unwrap();
    let mut typed = here
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    typed
        .fields
        .insert("type".into(), SyncValue::Text(bug.clone()));
    typed
        .fields
        .insert("project_status".into(), SyncValue::Text(BUG_STEP.into()));
    assert_eq!(here.apply_sync_record(&typed).unwrap(), []);
    devices.sync(0);
    devices.sync(1);

    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let (version, bytes) = devices.desks.file(&key);
    let older = String::from_utf8(bytes).unwrap().replace(BUG_STEP, &legacy);
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "Older ticket writer.md",
            Some(&version),
            &mut Cursor::new(older.as_bytes()),
        )
        .unwrap();
    let run = devices.sync(1);
    assert_eq!((run.uploaded, run.conflicts, run.skipped), (0, 0, 0));
    let reader = &mut devices.workspaces[1];
    assert_eq!(
        reader
            .show_ticket(&ticket.reference)
            .unwrap()
            .project_status
            .unwrap()
            .id,
        BUG_STEP
    );
    assert!(reader.dirty_records().unwrap().is_empty());
    reader
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                title: Some("Restore account sign-in".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(devices.sync(1).uploaded, 1);
    let (_, saved) = devices.desks.file(&key);
    let saved = SyncRecord::parse(std::str::from_utf8(&saved).unwrap()).unwrap();
    assert_eq!(
        saved.fields["project_status"],
        SyncValue::Text(legacy.clone())
    );

    let type_key = RemoteKey::new(RemoteKind::TicketType, &bug);
    let (version, bytes) = devices.desks.file(&type_key);
    let mut type_record = SyncRecord::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
    type_record.fields.remove("workflow");
    devices
        .remote
        .write(
            &devices.folder,
            &type_key,
            "Bug.md",
            Some(&version),
            &mut Cursor::new(type_record.to_markdown()),
        )
        .unwrap();
    assert_eq!(devices.sync(1).uploaded, 0);
    assert_eq!(
        devices.workspaces[1]
            .show_ticket(&ticket.reference)
            .unwrap()
            .project_status
            .unwrap()
            .id,
        legacy
    );
    assert!(devices.workspaces[1].dirty_records().unwrap().is_empty());
    assert_eq!(devices.sync(1).uploaded, 0);
}
