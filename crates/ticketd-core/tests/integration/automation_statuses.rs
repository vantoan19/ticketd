//! Automations and a Project's own statuses: matched, checked, set and synced by ID.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    AgentChanges, Automation, AutomationDefinition, Check, RunAction, Status, Step, StepAction,
    StepChange, SyncKind, TicketPatch, TicketTagColor, Trigger, Workspace, WorkspaceEventType,
};

use crate::support::sync_desks::Devices;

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

/// Add an In progress status and return its ID.
fn add(workspace: &mut Workspace, project: &str, name: &str) -> String {
    workspace
        .add_project_status(
            project,
            name,
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == name)
        .and_then(|status| status.id)
        .unwrap()
}

fn create(world: &mut World, title: &str) -> String {
    world
        .workspace
        .create_ticket_in_project(title, Some(&world.project))
        .unwrap()
        .reference
}

fn to(workspace: &mut Workspace, reference: &str, status: &str) {
    workspace
        .change_ticket(
            reference,
            TicketPatch {
                project_status: Some(status.into()),
                ..Default::default()
            },
        )
        .unwrap();
}

/// A trigger on the status `id`, of kind In progress.
fn reaches(id: &str) -> Trigger {
    Trigger::StatusChanged {
        to: Some(Status::InProgress),
        from: None,
        to_project_status: Some(id.into()),
        from_project_status: None,
    }
}

fn reaches_kind(kind: Status) -> Trigger {
    Trigger::StatusChanged {
        to: Some(kind),
        from: None,
        to_project_status: None,
        from_project_status: None,
    }
}

fn step(id: &str, action: StepAction) -> Step {
    Step {
        id: id.into(),
        action,
    }
}

fn notify(id: &str) -> Step {
    step(
        id,
        StepAction::Notify {
            text: "Ready".into(),
            opens: ticketd_core::NotifyTarget::Ticket,
            on_failure: None,
        },
    )
}

fn definition(trigger: Trigger, steps: Vec<Step>) -> AutomationDefinition {
    AutomationDefinition {
        name: "Watch".into(),
        trigger: Some(trigger),
        conditions: Vec::new(),
        steps,
    }
}

fn on(workspace: &mut Workspace, trigger: Trigger) -> Automation {
    let automation = workspace
        .create_automation(definition(trigger, vec![notify("tell")]))
        .unwrap();
    workspace
        .set_automation_enabled(&automation.id, true)
        .unwrap()
}

/// The tickets the Automation has started for, oldest first.
fn started(workspace: &mut Workspace, automation: &Automation) -> Vec<String> {
    workspace.queue_automation_runs().unwrap();
    let mut runs = workspace.automation_runs(&automation.id).unwrap();
    runs.sort_by_key(|run| run.event.as_ref().map(|event| event.id));
    runs.into_iter()
        .map(|run| run.ticket.unwrap().reference)
        .collect()
}

#[test]
fn workspace_triggers_follow_identity_and_conditions_across_source_changes() {
    use ticketd_core::{Condition, ProjectStatusSource, ProjectStatusSourceOutcome};
    let mut world = world();
    let project = world.project.clone();
    let w = &mut world.workspace;
    let id = w
        .add_workspace_status("Editing", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|row| row.name == "Editing")
        .unwrap()
        .id
        .unwrap();
    let unlinked = w.create_ticket("Brief").unwrap().reference;
    let shared = w
        .create_ticket_in_project("Cover", Some(&project))
        .unwrap()
        .reference;
    let exact = on(w, reaches(&id));
    let kind = on(w, reaches_kind(Status::InProgress));
    let mut limited = definition(reaches(&id), vec![notify("tell")]);
    limited.name = "Watch Press kit".into();
    limited.conditions.push(Condition::Project {
        any_of: vec![project.clone()],
    });
    let limited = w.create_automation(limited).unwrap();
    w.set_automation_enabled(&limited.id, true).unwrap();
    to(w, &unlinked, &id);
    to(w, &shared, &id);
    assert_eq!(started(w, &exact), [unlinked.clone(), shared.clone()]);
    assert_eq!(started(w, &limited), [shared.as_str()]);
    let source = ProjectStatusSource::Private;
    let preview = w.preview_project_status_source(&project, source).unwrap();
    assert_eq!(preview.automations, 2);
    assert!(
        preview
            .automation_names
            .iter()
            .any(|name| name == "Watch Press kit")
    );
    let ProjectStatusSourceOutcome::Applied(receipt) = w
        .change_project_status_source(&project, source, &preview)
        .unwrap()
    else {
        panic!("unchanged preview was refused")
    };
    let private = w
        .create_ticket_in_project("Illustration", Some(&project))
        .unwrap()
        .reference;
    to(w, &private, "Editing");
    assert_eq!(
        started(w, &kind),
        [unlinked.clone(), shared.clone(), private]
    );
    assert_eq!(started(w, &exact), [unlinked.clone(), shared.clone()]);
    w.undo_project_status_source(&receipt).unwrap();
    assert_eq!(started(w, &exact), [unlinked, shared.clone()]);
    assert_eq!(started(w, &limited), [shared]);
}

#[test]
fn a_move_within_a_kind_starts_what_names_the_status_once_and_not_what_names_the_kind() {
    let mut world = world();
    let drafting = add(&mut world.workspace, &world.project, "Drafting");
    let editing = add(&mut world.workspace, &world.project, "Editing");
    let reference = create(&mut world, "Film the reel");
    to(&mut world.workspace, &reference, &drafting);
    let named = on(&mut world.workspace, reaches(&editing));
    let kind = on(&mut world.workspace, reaches_kind(Status::InProgress));
    // A ticket that shows a status as its kind's default is in it too.
    let todo = world
        .workspace
        .project_statuses(&world.project)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Todo")
        .and_then(|status| status.id)
        .unwrap();
    let out_of_todo = on(
        &mut world.workspace,
        Trigger::StatusChanged {
            to: Some(Status::InProgress),
            from: Some(Status::Todo),
            to_project_status: Some(editing.clone()),
            from_project_status: Some(todo),
        },
    );

    to(&mut world.workspace, &reference, &editing);
    to(&mut world.workspace, &reference, &editing);

    assert_eq!(started(&mut world.workspace, &named), [reference.as_str()]);
    assert!(started(&mut world.workspace, &kind).is_empty());
    assert!(started(&mut world.workspace, &out_of_todo).is_empty());
    let fresh = create(&mut world, "Write the notes");
    to(&mut world.workspace, &fresh, &editing);
    assert_eq!(
        started(&mut world.workspace, &out_of_todo),
        [fresh.as_str()]
    );
}

#[test]
fn a_check_and_a_change_name_a_status_and_follow_it_into_another_project() {
    let mut world = world();
    let editing = add(&mut world.workspace, &world.project, "Editing");
    let here = create(&mut world, "Film the reel");
    check_and_change(world, editing, vec![here]);
}

#[test]
fn a_workspace_action_and_check_use_the_same_id_with_and_without_a_project() {
    let mut world = world();
    let editing = world
        .workspace
        .add_workspace_status("Editing", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Editing")
        .unwrap()
        .id
        .unwrap();
    let shared = create(&mut world, "Film the reel");
    let unlinked = world
        .workspace
        .create_ticket("Prepare the brief")
        .unwrap()
        .reference;
    check_and_change(world, editing, vec![shared, unlinked]);
}

#[allow(clippy::panic)] // Report the unexpected action when a test run misses its notification.
fn check_and_change(mut world: World, editing: String, here: Vec<String>) {
    let other_dir = tempfile::tempdir().unwrap();
    let other = world
        .workspace
        .create_project("Website", other_dir.path().to_str().unwrap())
        .unwrap()
        .id;
    add(&mut world.workspace, &other, "Building");
    // A private copy already includes Editing when the Workspace owns it.
    if !world
        .workspace
        .project_statuses(&other)
        .unwrap()
        .statuses
        .iter()
        .any(|s| s.name == "Editing")
    {
        add(&mut world.workspace, &other, "editing");
    }
    let there = world
        .workspace
        .create_ticket_in_project("Ship the page", Some(&other))
        .unwrap()
        .reference;
    let automation = world
        .workspace
        .create_automation(definition(
            Trigger::TagAdded { tag: "go".into() },
            vec![
                step(
                    "move",
                    StepAction::ChangeTicket {
                        change: Some(StepChange::SetStatus {
                            status: Status::InProgress,
                            project_status: Some(editing.clone()),
                        }),
                        on_failure: None,
                    },
                ),
                step(
                    "check",
                    StepAction::If {
                        checks: vec![Check::Status {
                            status: Some(Status::InProgress),
                            project_status: Some(editing),
                            is: true,
                        }],
                        yes: vec![notify("yes")],
                        no: vec![notify("no")],
                    },
                ),
            ],
        ))
        .unwrap();
    world
        .workspace
        .set_automation_enabled(&automation.id, true)
        .unwrap();
    for reference in &here {
        world.workspace.add_tag(reference, "go").unwrap();
    }
    world.workspace.add_tag(&there, "go").unwrap();
    world.workspace.queue_automation_runs().unwrap();
    // The other Project has the same name, with its own ID.
    let mut answers = Vec::new();
    for run in world.workspace.start_automation_runs(3).unwrap() {
        let action = world
            .workspace
            .advance_automation_run(&run.id, None)
            .unwrap();
        let RunAction::Notify { step_id, .. } = action else {
            panic!("no answer: {action:?}");
        };
        answers.push((run.ticket.unwrap().reference, step_id));
    }
    answers.sort();
    let mut expected = here
        .iter()
        .map(|reference| (reference.clone(), "yes".to_owned()))
        .collect::<Vec<_>>();
    expected.push((there.clone(), "no".to_owned()));
    expected.sort();
    assert_eq!(answers, expected);

    for reference in here.iter().chain([&there]) {
        let shown = world.workspace.show_ticket(reference).unwrap();
        assert_eq!(
            shown.project_status.unwrap().name.to_lowercase(),
            "editing",
            "{reference}"
        );
    }
}

#[test]
fn only_an_automation_that_names_a_status_needs_a_newer_ticketd() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let desk = &mut devices.workspaces[0];
    let dir = tempfile::tempdir().unwrap();
    let project = desk
        .create_project("Press kit", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    let editing = add(desk, &project, "Editing");
    let plain = desk
        .create_automation(definition(reaches_kind(Status::Done), vec![notify("tell")]))
        .unwrap();
    let named = desk
        .create_automation(definition(reaches(&editing), vec![notify("tell")]))
        .unwrap();
    let text = |workspace: &mut Workspace, id: &str| {
        let record = workspace
            .export_sync_record(SyncKind::Automation, id)
            .unwrap();
        workspace.sync_file_text(&record).unwrap()
    };
    // As stored and synced before this shape existed.
    let before = text(desk, &plain.id);
    assert!(before.contains("\nformat: 1\n"), "{before}");
    assert!(before.contains("\"schema_version\": 1"), "{before}");
    assert!(!before.contains("project_status"), "{before}");
    let after = text(desk, &named.id);
    assert!(after.contains("\nformat: 20\n"), "{after}");
    assert!(after.contains("\"schema_version\": 2"), "{after}");

    devices.sync(0);
    devices.sync(1);
    let arrived = devices.workspaces[1].automation(&named.id).unwrap();
    assert_eq!(arrived.definition, named.definition);
    assert!(arrived.problems.is_empty(), "{:?}", arrived.problems);
}

#[test]
fn deleting_a_status_pauses_what_names_it_and_its_moves_start_nothing_until_after_undo() {
    let mut world = world();
    let drafting = add(&mut world.workspace, &world.project, "Drafting");
    let editing = add(&mut world.workspace, &world.project, "Editing");
    let reference = create(&mut world, "Film the reel");
    to(&mut world.workspace, &reference, &drafting);
    let named = on(&mut world.workspace, reaches(&drafting));
    let arriving = on(&mut world.workspace, reaches(&editing));
    let review = on(&mut world.workspace, reaches_kind(Status::InReview));
    assert_eq!(
        world
            .workspace
            .project_status_removal(&world.project, &drafting)
            .unwrap()
            .automations,
        1
    );

    let removal = world
        .workspace
        .delete_project_status(&world.project, &drafting, Some(&editing), None)
        .unwrap();

    let paused = world.workspace.automation(&named.id).unwrap();
    assert!(!paused.enabled);
    assert_eq!(
        paused.problems[0].message,
        "The status Drafting was deleted"
    );
    assert_eq!(removal.switched_off, std::slice::from_ref(&named.id));
    assert!(started(&mut world.workspace, &arriving).is_empty());
    assert!(started(&mut world.workspace, &review).is_empty());

    world
        .workspace
        .undo_project_status_removal(&removal)
        .unwrap();

    let back = world.workspace.automation(&named.id).unwrap();
    assert!(back.enabled, "{:?}", back.problems);
    assert!(started(&mut world.workspace, &named).is_empty());
    assert!(started(&mut world.workspace, &arriving).is_empty());
    to(&mut world.workspace, &reference, &editing);
    to(&mut world.workspace, &reference, &drafting);
    assert_eq!(started(&mut world.workspace, &named), [reference]);
}

#[test]
fn an_assignment_made_here_starts_what_waits_for_an_agent() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let desk = &mut devices.workspaces[0];
    let folio = desk
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id;
    let reference = desk.create_ticket("Film the reel").unwrap().reference;
    devices.sync(0);
    devices.sync(1);
    let watching = [0, 1].map(|device| on(&mut devices.workspaces[device], Trigger::AgentAssigned));
    let assign = |agent: Option<&str>| TicketPatch {
        assigned_agent: Some(agent.map(Into::into)),
        ..Default::default()
    };

    let desk = &mut devices.workspaces[0];
    desk.change_ticket(&reference, assign(Some(&folio)))
        .unwrap();
    assert_eq!(started(desk, &watching[0]), [reference.as_str()]);
    // The Automation asks for a newer ticketd, on the file too.
    let record = desk
        .export_sync_record(SyncKind::Automation, &watching[0].id)
        .unwrap();
    let file = desk.sync_file_text(&record).unwrap();
    assert!(file.contains("\nformat: 20\n"), "{file}");
    assert!(file.contains("\"schema_version\": 2"), "{file}");

    devices.sync(0);
    devices.sync(1);
    let laptop = &mut devices.workspaces[1];
    assert!(
        laptop
            .show_ticket(&reference)
            .unwrap()
            .assigned_agent
            .is_some()
    );
    assert!(started(laptop, &watching[1]).is_empty());

    // Clearing assigns nobody.
    let desk = &mut devices.workspaces[0];
    let before = desk.workspace_event_head().unwrap();
    let other = desk.create_ticket("Write the notes").unwrap().reference;
    desk.change_ticket(&other, assign(Some(&folio))).unwrap();
    desk.change_ticket(&other, assign(None)).unwrap();
    let assigned: Vec<_> = desk
        .workspace_events_after(before, 100)
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == WorkspaceEventType::TicketAssigned)
        .collect();
    assert_eq!(assigned.len(), 2);
}

#[test]
fn a_run_tells_its_agent_and_its_steps_the_projects_status_names() {
    let mut world = world();
    let drafting = add(&mut world.workspace, &world.project, "Drafting");
    let editing = add(&mut world.workspace, &world.project, "Editing");
    let reference = create(&mut world, "Film the reel");
    to(&mut world.workspace, &reference, &drafting);
    let agent = world
        .workspace
        .create_automation_agent(ticketd_core::AutomationAgentSettings::default())
        .unwrap();
    let automation = world
        .workspace
        .create_automation(definition(
            reaches(&editing),
            vec![step(
                "edit",
                StepAction::RunAgent {
                    agent_id: Some(agent.id),
                    execution_folder: Some(std::env::temp_dir().to_string_lossy().into_owned()),
                    on_failure: None,
                },
            )],
        ))
        .unwrap();
    world
        .workspace
        .set_automation_enabled(&automation.id, true)
        .unwrap();
    to(&mut world.workspace, &reference, &editing);
    world.workspace.queue_automation_runs().unwrap();
    let run = world.workspace.start_automation_runs(1).unwrap().remove(0);

    let RunAction::RunAgent(start) = world
        .workspace
        .advance_automation_run(&run.id, None)
        .unwrap()
    else {
        panic!("the run begins with its agent");
    };
    let ticketd_core::StartedBy::Ticket { data, .. } = start.started_by else {
        panic!("a ticket started the run");
    };
    assert!(
        data.to_string()
            .ends_with("What changed: Status changed from Drafting to Editing"),
        "{data}"
    );
    assert_eq!(
        world
            .workspace
            .preview_automation_text("Now {{ticket.status}}", None, true)
            .unwrap()
            .as_deref(),
        Some("Now Editing")
    );
}

#[test]
fn changing_a_statuss_kind_moves_its_tickets_and_starts_nothing() {
    let mut world = world();
    let drafting = add(&mut world.workspace, &world.project, "Drafting");
    for title in ["Film the reel", "Cut the reel"] {
        let reference = create(&mut world, title);
        to(&mut world.workspace, &reference, &drafting);
    }
    let review = on(&mut world.workspace, reaches_kind(Status::InReview));
    world
        .workspace
        .edit_project_status(
            &world.project,
            &drafting,
            ticketd_core::ProjectStatusEdit {
                kind: Some(Status::InReview),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(started(&mut world.workspace, &review).is_empty());
}

#[test]
fn deleting_a_status_that_only_a_step_names_switches_the_automation_off_until_undo() {
    let mut world = world();
    let editing = add(&mut world.workspace, &world.project, "Editing");
    let drafting = add(&mut world.workspace, &world.project, "Drafting");
    let set = || StepChange::SetStatus {
        status: Status::InProgress,
        project_status: Some(drafting.clone()),
    };
    let change = |change: StepChange, on_failure: Option<Vec<Step>>| {
        step(
            "move",
            StepAction::ChangeTicket {
                change: Some(change),
                on_failure,
            },
        )
    };
    let check = step(
        "check",
        StepAction::If {
            checks: vec![Check::Status {
                status: Some(Status::InProgress),
                project_status: Some(drafting.clone()),
                is: true,
            }],
            yes: vec![notify("tell")],
            no: Vec::new(),
        },
    );
    let failure = change(
        StepChange::AddTag { tag: "seen".into() },
        Some(vec![step(
            "back",
            StepAction::ChangeTicket {
                change: Some(set()),
                on_failure: None,
            },
        )]),
    );
    let automations = [check, change(set(), None), failure].map(|first| {
        let automation = world
            .workspace
            .create_automation(definition(
                Trigger::TagAdded { tag: "go".into() },
                vec![first],
            ))
            .unwrap();
        world
            .workspace
            .set_automation_enabled(&automation.id, true)
            .unwrap()
            .id
    });

    let removal = world
        .workspace
        .delete_project_status(&world.project, &drafting, Some(&editing), None)
        .unwrap();
    for id in &automations {
        assert!(!world.workspace.automation(id).unwrap().enabled, "{id}");
    }
    world
        .workspace
        .undo_project_status_removal(&removal)
        .unwrap();
    for id in &automations {
        assert!(world.workspace.automation(id).unwrap().enabled, "{id}");
    }
}

#[test]
fn resolving_a_project_status_source_conflict_remaps_tickets_without_starting_automations() {
    use ticketd_core::{
        ProjectStatusSource, ProjectStatusSourceOutcome,
        sync::{SyncChoice, SyncResolution},
    };

    let checkout = tempfile::tempdir().unwrap();
    let mut devices = Devices::new(&["Desk", "Laptop"]);
    let workspace = &mut devices.workspaces[0];
    let project = workspace
        .create_project("Press kit", checkout.path().to_str().unwrap())
        .unwrap()
        .id;
    let shared = workspace
        .add_workspace_status("Editing", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Editing")
        .unwrap()
        .id
        .unwrap();
    let choose = |workspace: &mut Workspace, source| {
        let preview = workspace
            .preview_project_status_source(&project, source)
            .unwrap();
        assert!(matches!(
            workspace
                .change_project_status_source(&project, source, &preview)
                .unwrap(),
            ProjectStatusSourceOutcome::Applied(_)
        ));
    };
    choose(workspace, ProjectStatusSource::BuiltIn);
    devices.sync(0);
    devices.sync(1);

    let workspace = &mut devices.workspaces[0];
    choose(workspace, ProjectStatusSource::Private);
    let private = add(workspace, &project, "Editing");
    let ticket = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    to(workspace, &ticket, &private);
    choose(&mut devices.workspaces[1], ProjectStatusSource::Workspace);
    devices.sync(1);
    devices.sync(0);

    let workspace = &mut devices.workspaces[0];
    let conflict = workspace
        .sync_conflicts()
        .unwrap()
        .into_iter()
        .find(|conflict| conflict.kind == SyncKind::Project && conflict.id == project)
        .unwrap();
    let source = conflict
        .fields
        .iter()
        .find(|field| field.field == "status_source")
        .unwrap();
    let automation = on(workspace, reaches(&shared));
    workspace
        .resolve_sync_conflict(
            SyncKind::Project,
            &project,
            &[SyncResolution {
                field: source.field.clone(),
                choice: SyncChoice::Remote,
                detected_at: source.detected_at.clone(),
            }],
        )
        .unwrap();

    assert_eq!(
        workspace.project_status_source(&project).unwrap(),
        ProjectStatusSource::Workspace
    );
    assert_eq!(
        workspace
            .show_ticket(&ticket)
            .unwrap()
            .project_status
            .unwrap()
            .id,
        shared
    );
    assert!(started(workspace, &automation).is_empty());
}
