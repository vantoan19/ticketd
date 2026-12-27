//! A Project's own statuses: the kind rules read, and the status a ticket shows.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use serde_json::json;
use ticketd_core::{
    Automation, AutomationDefinition, BatchOperation, Error, ProjectStatusEdit, RecordKind, Status,
    StatusPlace, Step, StepAction, Ticket, TicketPatch, TicketTagColor, Trigger, Workspace,
    WriteRequest, WriteResult,
};

use crate::support::sync_desks::Devices;

/// A Project whose work goes through Drafting and Editing (In progress), is reviewed,
/// and ends Published or Released.
struct World {
    _dir: tempfile::TempDir,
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
        _dir: dir,
        workspace,
        project,
    }
}

impl World {
    fn add(&mut self, name: &str, kind: Status) {
        self.workspace
            .add_project_status(&self.project, name, kind, TicketTagColor::Teal, None)
            .unwrap();
    }

    fn edit(&mut self, status: &str, edit: ProjectStatusEdit) -> Result<(), Error> {
        self.workspace
            .edit_project_status(&self.project, status, edit)
            .map(drop)
    }

    fn create(&mut self, title: &str) -> String {
        self.workspace
            .create_ticket_in_project(title, Some(&self.project))
            .unwrap()
            .reference
    }

    fn to(&mut self, reference: &str, status: &str) -> Ticket {
        self.workspace
            .change_ticket(reference, named(status))
            .unwrap()
    }

    fn ticket(&self, reference: &str) -> Ticket {
        self.workspace.show_ticket(reference).unwrap()
    }

    fn shown(&self, reference: &str) -> (Status, Option<String>) {
        shown(&self.ticket(reference))
    }
}

fn shown(ticket: &Ticket) -> (Status, Option<String>) {
    (
        ticket.status,
        ticket.project_status.as_ref().map(|own| own.name.clone()),
    )
}

fn is(kind: Status, name: &str) -> (Status, Option<String>) {
    (kind, Some(name.into()))
}

fn named(status: &str) -> TicketPatch {
    TicketPatch {
        project_status: Some(status.into()),
        ..Default::default()
    }
}

fn kind(status: Status) -> TicketPatch {
    TicketPatch {
        status: Some(status),
        ..Default::default()
    }
}

fn default() -> ProjectStatusEdit {
    ProjectStatusEdit {
        default: true,
        ..Default::default()
    }
}

#[test]
fn a_project_adds_orders_renames_and_colors_statuses_and_keeps_todo_and_done() {
    let mut world = world();
    let names = |world: &World| {
        world
            .workspace
            .project_statuses(&world.project)
            .unwrap()
            .statuses
            .into_iter()
            .map(|status| status.name)
            .collect::<Vec<_>>()
    };
    let built_in = ["Todo", "In progress", "In review", "Done", "Canceled"];
    assert!(
        !world
            .workspace
            .project_statuses(&world.project)
            .unwrap()
            .own
    );
    assert_eq!(names(&world), built_in);

    world.add("Drafting", Status::InProgress);
    world
        .workspace
        .move_project_status(&world.project, "drafting", StatusPlace::Before("todo"))
        .unwrap();
    world
        .edit(
            "Drafting",
            ProjectStatusEdit {
                name: Some("Writing".into()),
                color: Some(TicketTagColor::Red),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        names(&world),
        [
            "Writing",
            "Todo",
            "In progress",
            "In review",
            "Done",
            "Canceled"
        ]
    );
    // Repeated moves into one gap renumber instead of failing.
    for _ in 0..12 {
        for status in ["In review", "Done"] {
            world
                .workspace
                .move_project_status(&world.project, status, StatusPlace::After("Writing"))
                .unwrap();
        }
    }
    assert_eq!(names(&world)[..3], ["Writing", "Done", "In review"]);

    for (name, status_kind) in [
        ("", Status::Todo),
        ("two\nlines", Status::Todo),
        (&"x".repeat(81), Status::Todo),
        ("writing", Status::Done),
        ("in-review", Status::Done),
        ("Duplicate", Status::Done),
        ("Twice", Status::Duplicate),
    ] {
        let refused = world.workspace.add_project_status(
            &world.project,
            name,
            status_kind,
            TicketTagColor::Neutral,
            None,
        );
        assert!(matches!(refused, Err(Error::ProjectStatus(_))), "{name}");
    }
    // A status may have its own kind's name, but not after it changes kind.
    for edit in [
        ("Done", Status::Canceled),
        ("Todo", Status::InProgress),
        ("In progress", Status::Done),
    ] {
        let refused = world.edit(
            edit.0,
            ProjectStatusEdit {
                kind: Some(edit.1),
                ..Default::default()
            },
        );
        assert!(matches!(refused, Err(Error::ProjectStatus(_))), "{edit:?}");
    }

    let reference = world.create("Film the reel");
    let unknown = world
        .workspace
        .change_ticket(&reference, named("Nope"))
        .unwrap_err()
        .to_string();
    assert_eq!(
        unknown,
        "'Nope' is not a status; choose one of: Writing, Done, In review, Todo, In progress, \
         Canceled, Duplicate"
    );
}

#[test]
fn a_ticket_takes_a_status_by_name_and_an_unchanged_project_reads_as_before() {
    let mut world = world();
    let old = world.create("Old");
    let plain = serde_json::to_value(world.ticket(&old)).unwrap();
    assert!(plain.get("project_status").is_none());

    world.add("Drafting", Status::InProgress);
    let new = world.create("New");
    assert_eq!(world.shown(&new), is(Status::Todo, "Todo"));
    // The old ticket was not rewritten, and shows the default of its kind.
    assert_eq!(world.shown(&old), is(Status::Todo, "Todo"));

    assert_eq!(
        shown(&world.to(&new, "drafting")),
        is(Status::InProgress, "Drafting")
    );
    let batched = world
        .workspace
        .apply_batch(vec![BatchOperation::Change {
            ticket: old.clone(),
            change: Box::new(serde_json::from_value(json!({ "status": "Drafting" })).unwrap()),
        }])
        .unwrap();
    assert_eq!(shown(&batched[0]), is(Status::InProgress, "Drafting"));
    let request: WriteRequest = serde_json::from_value(json!({
        "operation": "change_ticket",
        "reference": new,
        "patch": { "status": "Todo" },
    }))
    .unwrap();
    // A kind is still written as before, so stored requests keep replaying.
    assert_eq!(
        serde_json::to_value(&request).unwrap()["patch"]["status"],
        "Todo"
    );
    let WriteResult::Ticket(written) = world.workspace.write(None, request).unwrap() else {
        panic!("a ticket");
    };
    assert_eq!(shown(&written), is(Status::Todo, "Todo"));

    // Naming only a kind leaves a ticket of that kind alone.
    world.to(&new, "Drafting");
    let kept = world
        .workspace
        .change_ticket(&new, kind(Status::InProgress))
        .unwrap();
    assert_eq!(shown(&kept), is(Status::InProgress, "Drafting"));
    // A command looks a name up first, then a kind.
    world.workspace.act_from_command_line().unwrap();
    let commanded = world
        .workspace
        .change_ticket(&new, kind(Status::InProgress))
        .unwrap();
    assert_eq!(shown(&commanded), is(Status::InProgress, "In progress"));

    // Without a Project, the built-in statuses apply.
    let unlinked = world.workspace.create_ticket("Unlinked").unwrap().reference;
    assert_eq!(world.shown(&unlinked), (Status::Todo, None));
    assert!(
        world
            .workspace
            .change_ticket(&unlinked, named("Drafting"))
            .is_err()
    );
}

#[test]
fn defaults_kind_changes_and_other_writers_keep_the_pair_valid() {
    let mut world = world();
    world.add("Drafting", Status::InProgress);
    world.add("Editing", Status::InProgress);
    let by_default = world.create("Shows the default");
    world
        .workspace
        .change_ticket(&by_default, kind(Status::InProgress))
        .unwrap();
    let old = {
        let unlinked = world.workspace.create_ticket("Moved in").unwrap().reference;
        world
            .workspace
            .change_ticket(&unlinked, kind(Status::InProgress))
            .unwrap();
        unlinked
    };
    // A Project move takes the default of the kind, and moving out drops the status.
    let moved = world
        .workspace
        .change_ticket(
            &old,
            TicketPatch {
                project_id: Some(Some(world.project.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(shown(&moved), is(Status::InProgress, "In progress"));

    world.edit("Editing", default()).unwrap();
    assert_eq!(
        world.shown(&by_default),
        is(Status::InProgress, "In progress")
    );
    assert_eq!(world.shown(&old), is(Status::InProgress, "In progress"));

    // A new kind moves every ticket showing the status, with history.
    world
        .edit(
            "In progress",
            ProjectStatusEdit {
                name: Some("Waiting".into()),
                kind: Some(Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(world.shown(&by_default), is(Status::Todo, "Waiting"));
    let last = world
        .workspace
        .ticket_history(&by_default)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(
        (last.from_value.as_str(), last.to_value.as_str()),
        ("In progress", "Todo")
    );

    // Duplicates and removing one leave the default of the kind.
    let canonical = world.create("Canonical");
    world.to(&by_default, "Editing");
    let marked = world
        .workspace
        .mark_duplicate(&by_default, &canonical, None)
        .unwrap();
    assert_eq!(shown(&marked), (Status::Duplicate, None));
    let restored = world.workspace.remove_duplicate(&by_default, None).unwrap();
    assert_eq!(shown(&restored), is(Status::InProgress, "Editing"));

    let left = world
        .workspace
        .change_ticket(
            &by_default,
            TicketPatch {
                project_id: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(shown(&left), (Status::InProgress, None));
}

#[test]
fn a_move_within_a_kind_is_history_and_a_version_but_starts_nothing_that_waits_for_the_kind() {
    let mut world = world();
    world.add("Client approval", Status::InReview);
    let reference = world.create("Film the reel");
    let automation = review_automation(&mut world.workspace);
    world.workspace.set_following(&reference, true).unwrap();
    world.to(&reference, "In review");
    let started = |workspace: &mut Workspace| {
        workspace.queue_automation_runs().unwrap();
        workspace.automation_runs(&automation.id).unwrap().len()
    };
    assert_eq!(started(&mut world.workspace), 1);
    let entries = world.workspace.inbox(100, 0).unwrap();
    let number = world.ticket(&reference).status_history_number.unwrap();
    let entry = world.workspace.inbox_attention().unwrap().reviews[0].current_review_entry_id;
    world
        .workspace
        .add_activity(&reference, "Ready for the client", Some("folio"))
        .unwrap();
    let cursor = world.workspace.workspace_event_head().unwrap();

    let moved = world.to(&reference, "Client approval");
    assert_eq!(shown(&moved), is(Status::InReview, "Client approval"));
    assert_eq!(started(&mut world.workspace), 1);
    // No second review request, and the first one is still the current one.
    let statuses = |entries: &[ticketd_core::InboxEntry]| {
        entries
            .iter()
            .filter(|entry| entry.kind == "status")
            .count()
    };
    assert_eq!(
        statuses(&world.workspace.inbox(100, 0).unwrap()),
        statuses(&entries)
    );
    let review = world.workspace.inbox_attention().unwrap().reviews.remove(0);
    assert_eq!(review.current_review_entry_id, entry);
    assert_eq!(review.status_history_number, Some(number + 1));
    assert_eq!(review.project_status.unwrap().name, "Client approval");
    assert!(
        world
            .workspace
            .inbox_review_report(&reference, number + 1)
            .unwrap()
            .is_some()
    );

    let history = world.workspace.ticket_history(&reference).unwrap();
    let last = history.last().unwrap();
    assert_eq!(
        (
            last.from_value.as_str(),
            last.to_value.as_str(),
            last.from_project_status.as_ref().unwrap().name.as_str(),
            last.to_project_status.as_ref().unwrap().name.as_str(),
        ),
        ("In review", "In review", "In review", "Client approval")
    );
    let events = world.workspace.workspace_events_after(cursor, 100).unwrap();
    let [event] = &events[..] else {
        panic!("one event: {events:?}");
    };
    let id = |value: &Option<serde_json::Value>| value.as_ref().unwrap()["project_status"].clone();
    assert_ne!(id(&event.previous), id(&event.current));

    // A save based on the older status is refused, inside one kind too.
    let stale = world.workspace.change_ticket(
        &reference,
        TicketPatch {
            expected_status: Some(Status::InReview),
            expected_project_status: Some(last.from_project_status.as_ref().unwrap().id.clone()),
            ..named("Done")
        },
    );
    assert!(matches!(stale, Err(Error::TicketChanged(_))), "{stale:?}");

    // Versions keep the status and bring it back.
    let version = world
        .workspace
        .versions(RecordKind::Ticket, &reference)
        .unwrap()
        .remove(0);
    assert_eq!(version.changed, ["status"]);
    world.workspace.restore_version(version.id).unwrap();
    assert_eq!(world.shown(&reference), is(Status::InReview, "In review"));

    // Both Undos of a review decision return to the status the ticket left.
    world.to(&reference, "Client approval");
    let number = world.ticket(&reference).status_history_number.unwrap();
    let done = world
        .workspace
        .change_ticket(
            &reference,
            TicketPatch {
                expected_status_history_number: Some(number),
                ..kind(Status::Done)
            },
        )
        .unwrap();
    let undone = world
        .workspace
        .change_ticket(
            &reference,
            TicketPatch {
                expected_status: Some(Status::Done),
                expected_status_history_number: done.status_history_number,
                ..kind(Status::InReview)
            },
        )
        .unwrap();
    assert_eq!(shown(&undone), is(Status::InReview, "Client approval"));
    let send = WriteRequest::SendBack {
        reference: reference.clone(),
        brief: "Shorten it".into(),
        expected_status_history_number: undone.status_history_number.unwrap(),
    };
    world.workspace.write(Some("send"), send).unwrap();
    assert_eq!(
        world.shown(&reference),
        is(Status::InProgress, "In progress")
    );
    world
        .workspace
        .write(
            Some("undo"),
            WriteRequest::UndoSendBack {
                reference: reference.clone(),
                send_request_id: "send".into(),
            },
        )
        .unwrap();
    assert_eq!(
        world.shown(&reference),
        is(Status::InReview, "Client approval")
    );
}

/// An Automation that waits for In review.
fn review_automation(workspace: &mut Workspace) -> Automation {
    let agent = workspace
        .create_automation_agent(Default::default())
        .unwrap();
    let automation = workspace
        .create_automation(AutomationDefinition {
            name: "Review".into(),
            trigger: Some(Trigger::StatusChanged {
                to: Some(Status::InReview),
                from: None,
            }),
            conditions: Vec::new(),
            steps: vec![Step {
                id: "review".into(),
                action: StepAction::RunAgent {
                    agent_id: Some(agent.id),
                    execution_folder: Some("/work/app".into()),
                    on_failure: None,
                },
            }],
        })
        .unwrap();
    workspace
        .set_automation_enabled(&automation.id, true)
        .unwrap()
}

#[test]
fn readiness_and_plan_progress_read_the_kind() {
    let mut world = world();
    world.add("Released", Status::Done);
    world.add("QA", Status::InReview);
    let plan = world.workspace.create_plan("Launch").unwrap().id;
    let blocker = world.create("Blocker");
    let dependent = world.create("Dependent");
    world
        .workspace
        .add_dependency(&blocker, &dependent, None)
        .unwrap();
    world
        .workspace
        .set_plan(&blocker, Some(&plan), None)
        .unwrap();

    world.to(&blocker, "QA");
    let waiting = world.ticket(&dependent);
    assert_eq!(waiting.availability.as_deref(), Some("Blocked"));
    assert_eq!(
        waiting.prerequisites[0]
            .project_status
            .as_ref()
            .unwrap()
            .name,
        "QA"
    );
    world.to(&blocker, "Released");
    assert_eq!(
        world.ticket(&dependent).availability.as_deref(),
        Some("Ready")
    );
    let context = world.workspace.plan_context(&plan, false).unwrap();
    let context = serde_json::to_value(context).unwrap();
    assert_eq!(context["counts"]["done"], 1);
    assert_eq!(context["tickets"][0]["project_status"]["name"], "Released");
}

#[test]
fn an_existing_workspace_upgrades_and_rewrites_no_ticket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 135).unwrap();
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(
        "INSERT INTO projects (id, name, path) VALUES ('press-kit', 'Press kit', '');
         INSERT INTO tickets (id, reference, title, status, project_id)
         VALUES ('t-1', 'T-UP1', 'Film the reel', 'In progress', 'press-kit');
         INSERT INTO ticket_history (ticket_id, kind, from_value, to_value)
         VALUES ('t-1', 'status', 'Todo', 'In progress');",
    )
    .unwrap();
    drop(old);

    let mut workspace = Workspace::open(&path).unwrap();
    assert!(
        workspace
            .show_ticket("T-UP1")
            .unwrap()
            .project_status
            .is_none()
    );
    assert_eq!(workspace.ticket_history("T-UP1").unwrap().len(), 1);
    workspace
        .add_project_status(
            "press-kit",
            "Drafting",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
    assert_eq!(
        shown(&workspace.show_ticket("T-UP1").unwrap()),
        is(Status::InProgress, "In progress")
    );
    let stored: Option<String> = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("SELECT project_status_id FROM tickets", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stored, None);
}

#[test]
fn statuses_stay_on_their_computer_and_a_synced_kind_keeps_the_pair_valid() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let checkout = tempfile::tempdir().unwrap();
    let desk = &mut devices.workspaces[0];
    let project = desk
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let reference = desk
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    desk.change_ticket(&reference, kind(Status::InProgress))
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let desk = &mut devices.workspaces[0];
    desk.add_project_status(
        &project,
        "Drafting",
        Status::InProgress,
        TicketTagColor::Teal,
        None,
    )
    .unwrap();
    desk.change_ticket(&reference, named("Drafting")).unwrap();
    // The move inside one kind gives the other desktop nothing it would refuse.
    devices.sync(0);
    devices.sync(1);
    assert_eq!(devices.workspaces[1].sync_notices().unwrap(), []);

    devices.workspaces[1]
        .change_ticket(&reference, kind(Status::Done))
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    let arrived = devices.workspaces[0].show_ticket(&reference).unwrap();
    assert_eq!(shown(&arrived), is(Status::Done, "Done"));
}
