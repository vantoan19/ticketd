//! A ticket's file edited by hand: names become ids, one status line carries the
//! other, and anything wrong leaves the whole ticket as it was.
#![allow(clippy::unwrap_used)] // Setup and sync runs that fail must fail the test.

use std::io::Cursor;

use serde_json::{Value, json};
use ticketd_core::{
    AgentChanges, FieldType, Status, SyncKind, SyncRecord, TicketPatch, TicketTagColor,
    sync::{
        SyncNoticeKind,
        remote::{RemoteKey, RemoteKind, RemoteStorage},
    },
};

use crate::support::sync_desks::Devices;

/// Two desktops that share the Project "Press kit", its statuses, one field of each
/// type, the Agent Folio and a ticket.
struct World {
    devices: Devices,
    project: String,
    reference: String,
    key: RemoteKey,
    _checkout: tempfile::TempDir,
}

fn world() -> World {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let ticket = desk
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap();
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let mut world = World {
        devices,
        project,
        reference: ticket.reference,
        key,
        _checkout: checkout,
    };
    world.settle();
    world
}

/// The statuses, fields and Agent, made on the desk.
fn configure(world: &mut World) {
    let project = world.project.clone();
    let desk = &mut world.devices.workspaces[0];
    for (name, kind) in [
        ("Drafting", Status::InProgress),
        ("Published", Status::Done),
    ] {
        desk.add_project_status(&project, name, kind, TicketTagColor::Teal, None)
            .unwrap();
    }
    for (name, kind) in [
        ("Publish date", FieldType::Date),
        ("Budget", FieldType::Number),
        ("Approved", FieldType::Checkbox),
        ("Notes", FieldType::Text),
        ("Brief", FieldType::Link),
        ("Channel", FieldType::Single),
        ("Topics", FieldType::Multiple),
    ] {
        desk.add_project_field(&project, name, kind, false, &[], None)
            .unwrap();
    }
    for (field, option) in [
        ("Channel", "Newsletter"),
        ("Topics", "paper"),
        ("Topics", "studio"),
    ] {
        desk.add_field_option(&project, field, option, TicketTagColor::Neutral, None)
            .unwrap();
    }
    agent(world, "Folio");
}

fn moved_to(status: &str) -> TicketPatch {
    TicketPatch {
        project_status: Some(status.into()),
        ..Default::default()
    }
}

fn agent(world: &mut World, name: &str) {
    world.devices.workspaces[0]
        .create_agent(AgentChanges {
            name: Some(name.into()),
            ..Default::default()
        })
        .unwrap();
}

const BY_HAND: &str = "assigned_agent: FOLIO\nfields:\n  publish date: 2026-12-04\n  \
     Budget: \"1200.0\"\n  Approved: yes\n  Notes: \"Golden hour\"\n  \
     Brief: \"https://example.com/brief\"\n  Channel: [newsletter]\n  Topics: [Paper, studio]\n";

/// The file with these lines added at the end of its header.
fn adding(file: &str, lines: &str) -> String {
    let end = file.match_indices("\n---\n").next().unwrap().0 + 1;
    format!("{}{lines}{}", &file[..end], &file[end..])
}

/// The file with the line of this entry replaced.
fn with_line(file: &str, entry: &str, value: &str) -> String {
    let start = format!("{entry}: ");
    let old = file.lines().find(|line| line.starts_with(&start)).unwrap();
    file.replacen(old, &format!("{start}{value}"), 1)
}

impl World {
    fn settle(&mut self) {
        for device in [0, 1, 0, 1] {
            self.devices.sync(device);
        }
    }

    fn file(&self) -> String {
        String::from_utf8(self.devices.desks.file(&self.key).1).unwrap()
    }

    fn version(&self) -> String {
        self.devices.desks.file(&self.key).0
    }

    /// Replace the ticket's file the way a person editing it in the storage would.
    fn hand_edit(&self, text: &str) {
        self.devices
            .remote
            .write(
                &self.devices.folder,
                &self.key,
                "edited by hand.md",
                Some(&self.version()),
                &mut Cursor::new(text.as_bytes()),
            )
            .unwrap();
    }

    /// The ticket's kind, status name, Agent name and field values by name.
    fn shown(&self, device: usize) -> Value {
        let ticket = self.devices.workspaces[device]
            .show_ticket(&self.reference)
            .unwrap();
        let fields: serde_json::Map<String, Value> = ticket
            .fields
            .into_iter()
            .map(|field| {
                let value = match field.value {
                    Value::Object(option) => option["name"].clone(),
                    Value::Array(options) => options.iter().map(|o| o["name"].clone()).collect(),
                    value => value,
                };
                (field.name, value)
            })
            .collect();
        json!({
            "kind": ticket.status.to_string(),
            "status": ticket.project_status.map(|status| status.name),
            "agent": ticket.assigned_agent.map(|agent| agent.name),
            "fields": fields,
        })
    }

    fn status(&self, device: usize) -> (Status, String) {
        let ticket = self.devices.workspaces[device]
            .show_ticket(&self.reference)
            .unwrap();
        (ticket.status, ticket.project_status.unwrap().name)
    }

    /// Why the laptop could not read the ticket's file, as last edited.
    fn reason(&self) -> String {
        // Each refused version of the file has its notice, the newest first.
        match &self.devices.workspaces[1].sync_notices().unwrap()[0].notice {
            SyncNoticeKind::UnreadableFile { reason, .. } => reason.clone(),
            other => format!("{other:?}"),
        }
    }
}

fn filled() -> Value {
    json!({
        "kind": "In progress",
        "status": "Drafting",
        "agent": "Folio",
        "fields": {
            "Publish date": "2026-12-04",
            "Budget": 1200,
            "Approved": true,
            "Notes": "Golden hour",
            "Brief": "https://example.com/brief",
            "Channel": "Newsletter",
            "Topics": ["paper", "studio"],
        },
    })
}

#[test]
fn names_that_arrive_in_the_same_run_work_and_the_ids_are_written_back_once() {
    let mut world = world();
    configure(&mut world);
    // The laptop has not seen any of what the file names.
    world.devices.sync(0);
    let edited = with_line(&world.file(), "status", "drafting");
    world.hand_edit(&adding(&edited, BY_HAND));
    let by_hand = world.version();

    world.devices.sync(1);

    assert_eq!(world.devices.workspaces[1].sync_notices().unwrap(), []);
    assert_eq!(world.shown(1), filled());
    let written = world.file();
    assert_ne!(world.version(), by_hand, "the ids are written back");
    assert!(
        !SyncRecord::parse(&written).unwrap().holds_names(),
        "{written}"
    );
    assert!(written.contains("# Publish date"), "{written}");

    let once = world.version();
    world.settle();
    assert_eq!(world.version(), once, "written once");
    for device in [0, 1] {
        assert_eq!(world.shown(device), filled());
        assert_eq!(world.devices.sync(device).pending, 0);
    }
}

#[test]
fn a_ticket_with_every_field_type_reads_back_as_the_same_ticket() {
    let mut world = world();
    configure(&mut world);
    world.settle();
    world.hand_edit(&adding(
        &with_line(&world.file(), "status", "Drafting"),
        BY_HAND,
    ));
    world.devices.sync(0);
    let desk = &world.devices.workspaces[0];
    let record = desk
        .export_sync_record(SyncKind::Ticket, &world.key.id)
        .unwrap();
    let read = SyncRecord::parse(&desk.sync_file_text(&record).unwrap()).unwrap();
    assert_eq!(read.fields, record.fields);
    world.devices.sync(1);
    assert_eq!(world.shown(1), filled());
}

#[test]
fn one_status_line_carries_the_other_and_two_that_disagree_leave_the_ticket() {
    let mut world = world();
    configure(&mut world);
    world.devices.workspaces[0]
        .change_ticket(&world.reference, moved_to("Drafting"))
        .unwrap();
    world.settle();

    world.hand_edit(&with_line(&world.file(), "project_status", "published"));
    world.devices.sync(1);
    assert_eq!(world.status(1), (Status::Done, "Published".into()));
    world.settle();

    world.hand_edit(&with_line(&world.file(), "status", "in-review"));
    world.devices.sync(1);
    assert_eq!(world.status(1), (Status::InReview, "In review".into()));
    world.settle();

    let synced = world.file();
    let edited = with_line(
        &with_line(&synced, "status", "Todo"),
        "project_status",
        "Published",
    );
    world.hand_edit(&adding(&edited, "fields:\n  Budget: 5\n"));
    let by_hand = world.version();
    world.devices.sync(1);
    assert!(world.reason().contains("disagree"), "{}", world.reason());
    assert_eq!(world.status(1), (Status::InReview, "In review".into()));
    assert_eq!(world.shown(1)["fields"], json!({}));
    assert_eq!(world.version(), by_hand, "the person's file is kept");

    world.hand_edit(&with_line(&edited, "status", "Done"));
    world.devices.sync(1);
    assert_eq!(world.status(1), (Status::Done, "Published".into()));
    assert_eq!(world.devices.workspaces[1].sync_notices().unwrap(), []);
}

#[test]
fn a_wrong_name_or_value_leaves_the_whole_ticket_and_says_what_to_fix() {
    let mut world = world();
    configure(&mut world);
    agent(&mut world, "Folio");
    world.settle();
    let synced = world.file();
    let before = world.shown(1);
    let budget = world.devices.workspaces[0]
        .project_fields(&world.project)
        .unwrap()
        .into_iter()
        .find(|field| field.name == "Budget")
        .unwrap()
        .id;
    let twice = format!("fields:\n  \"{budget}\": 1\n  budget: 2\n");
    let cases = [
        (
            with_line(&synced, "status", "Filming"),
            ["line 'status'", "Drafting"],
        ),
        (
            adding(&synced, "assigned_agent: Folio\n"),
            ["line 'assigned_agent'", "more than one"],
        ),
        (
            adding(&synced, "assigned_agent: nobody\n"),
            ["line 'assigned_agent'", "Choose one of"],
        ),
        (
            adding(&synced, "fields:\n  Budgie: 1\n"),
            ["line 'fields: Budgie'", "Budget"],
        ),
        (
            adding(&synced, "fields:\n  Publish date: tomorrow\n"),
            ["line 'fields: Publish date'", "it takes"],
        ),
        (
            adding(&synced, "fields:\n  Channel: Radio\n"),
            ["line 'fields: Channel'", "Newsletter"],
        ),
        (adding(&synced, &twice), ["line 'fields: budget'", "twice"]),
    ];
    for (file, words) in cases {
        // A line that is right beside the wrong one changes nothing either.
        world.hand_edit(&file.replace("Film the reel", "Cut the reel"));
        world.devices.sync(1);
        let reason = world.reason();
        for word in words {
            assert!(reason.contains(word), "{word}: {reason}");
        }
        assert_eq!(world.shown(1), before, "{reason}");
        let laptop = &world.devices.workspaces[1];
        assert_eq!(
            laptop.show_ticket(&world.reference).unwrap().title,
            "Film the reel"
        );
    }

    // The corrected file is taken, and the notices go.
    world.hand_edit(&adding(&synced, "fields:\n  Budget: 7\n"));
    world.devices.sync(1);
    assert_eq!(world.shown(1)["fields"], json!({ "Budget": 7 }));
    assert_eq!(world.devices.workspaces[1].sync_notices().unwrap(), []);
}

#[test]
fn a_status_whose_kind_changed_elsewhere_is_not_repaired() {
    let mut world = world();
    configure(&mut world);
    world.settle();
    world.devices.workspaces[0]
        .change_ticket(&world.reference, moved_to("Drafting"))
        .unwrap();
    world.settle();
    // As another desktop writes it after moving Drafting to In review, before the
    // status's own file arrives: a new kind, the same status and a new origin.
    let synced = world.file();
    let old = synced
        .lines()
        .find(|line| line.starts_with("# status origin: "))
        .unwrap();
    let new = "# status origin: 0f3a7c2e-1b0d-4c5e-8f21-6a9b4d2c7e10";
    world.hand_edit(&with_line(
        &synced.replacen(old, new, 1),
        "status",
        "\"In review\"",
    ));
    let written = world.version();
    world.devices.sync(1);
    let ticket = world.devices.workspaces[1]
        .show_ticket(&world.reference)
        .unwrap();
    assert_eq!(ticket.status, Status::InReview);
    assert_eq!(world.devices.workspaces[1].sync_notices().unwrap(), []);
    assert_eq!(world.version(), written, "nothing is repaired");
}
