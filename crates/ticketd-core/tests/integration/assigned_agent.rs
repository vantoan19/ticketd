//! The Agent assigned to a ticket: chosen, shown and carried, and never started.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    AgentChanges, Automation, AutomationDefinition, Error, MarkdownExportSource, Step, StepAction,
    SyncKind, TicketFilter, TicketPatch, Trigger, Workspace, WorkspaceActor, WorkspaceEventType,
};

use crate::support::sync_desks::Devices;

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    (dir, workspace)
}

fn agent(workspace: &mut Workspace, name: &str) -> String {
    workspace
        .create_agent(AgentChanges {
            name: Some(name.into()),
            ..Default::default()
        })
        .unwrap()
        .agent
        .id
}

fn assign(agent: Option<&str>) -> TicketPatch {
    TicketPatch {
        assigned_agent: Some(agent.map(Into::into)),
        ..Default::default()
    }
}

/// An Automation that runs `agent` whenever a ticket's content or place changes.
fn automation(workspace: &mut Workspace, agent: &str, trigger: Trigger) -> Automation {
    let automation = workspace
        .create_automation(AutomationDefinition {
            name: "Draft".into(),
            trigger: Some(trigger),
            conditions: Vec::new(),
            steps: vec![Step {
                id: "draft".into(),
                action: StepAction::RunAgent {
                    agent_id: Some(agent.into()),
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

fn runs(workspace: &mut Workspace, automation: &Automation) -> usize {
    workspace.queue_automation_runs().unwrap();
    workspace.automation_runs(&automation.id).unwrap().len()
}

#[test]
fn an_agent_is_assigned_by_name_handle_or_id_and_history_names_each_one() {
    let (_dir, mut workspace) = workspace();
    let folio = agent(&mut workspace, "Folio");
    let reviewer = agent(&mut workspace, "Reviewer");
    let reference = workspace.create_ticket("Film the reel").unwrap().reference;
    assert_eq!(
        workspace.show_ticket(&reference).unwrap().assigned_agent,
        None
    );

    let ticket = workspace
        .change_ticket(&reference, assign(Some("@folio")))
        .unwrap();
    let assigned = ticket.assigned_agent.unwrap();
    assert_eq!(
        (
            assigned.id.as_str(),
            assigned.name.as_str(),
            assigned.available
        ),
        (folio.as_str(), "Folio", true)
    );
    let row = workspace
        .find_ticket_rows(&TicketFilter::default())
        .unwrap()
        .remove(0);
    assert_eq!(row.assigned_agent.unwrap().handle, "folio");

    // A save based on an older assignment is refused.
    let stale = workspace.change_ticket(
        &reference,
        TicketPatch {
            expected_assigned_agent: Some(None),
            ..assign(Some(&reviewer))
        },
    );
    assert!(matches!(stale, Err(Error::TicketChanged(_))), "{stale:?}");

    workspace
        .change_ticket(&reference, assign(Some("REVIEWER")))
        .unwrap();
    // Assigning the same Agent again changes nothing.
    workspace
        .change_ticket(&reference, assign(Some(&reviewer)))
        .unwrap();
    let cleared = workspace.change_ticket(&reference, assign(None)).unwrap();
    assert_eq!(cleared.assigned_agent, None);
    let history: Vec<_> = workspace
        .ticket_history(&reference)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.kind == "assigned_agent")
        .map(|entry| (entry.from_agent, entry.to_agent))
        .collect();
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(
        history,
        [
            (None, named("Folio")),
            (named("Folio"), named("Reviewer")),
            (named("Reviewer"), None),
        ]
    );

    let unknown = workspace
        .change_ticket(&reference, assign(Some("Nobody")))
        .unwrap_err()
        .to_string();
    assert!(
        unknown.contains("Folio") && unknown.contains("Reviewer"),
        "{unknown}"
    );
    agent(&mut workspace, "Folio");
    let two = workspace
        .change_ticket(&reference, assign(Some("Folio")))
        .unwrap_err()
        .to_string();
    assert!(two.contains(&folio), "{two}");
}

#[test]
fn a_removed_agent_stays_named_and_unavailable_and_undo_can_write_it_back() {
    let (_dir, mut workspace) = workspace();
    let folio = agent(&mut workspace, "Folio");
    let reviewer = agent(&mut workspace, "Reviewer");
    let reference = workspace.create_ticket("Film the reel").unwrap().reference;
    workspace
        .change_ticket(&reference, assign(Some(&folio)))
        .unwrap();
    workspace.delete_automation_agent(&folio).unwrap();

    let gone = workspace
        .show_ticket(&reference)
        .unwrap()
        .assigned_agent
        .unwrap();
    assert_eq!((gone.name.as_str(), gone.available), ("Folio", false));
    let other = workspace.create_ticket("Frame it").unwrap().reference;
    assert!(
        workspace
            .change_ticket(&other, assign(Some(&folio)))
            .is_err()
    );

    workspace
        .change_ticket(&reference, assign(Some(&reviewer)))
        .unwrap();
    let back = workspace
        .change_ticket(&reference, assign(Some(&folio)))
        .unwrap();
    assert_eq!(back.assigned_agent.unwrap().id, folio);
}

#[test]
fn a_filter_name_that_two_saved_agents_have_stays_ambiguous() {
    let (_dir, mut workspace) = workspace();
    let gone = agent(&mut workspace, "Folio");
    let reference = workspace.create_ticket("Film the reel").unwrap().reference;
    workspace
        .change_ticket(&reference, assign(Some(&gone)))
        .unwrap();
    workspace.delete_automation_agent(&gone).unwrap();
    agent(&mut workspace, "Folio");
    agent(&mut workspace, "Folio");

    let refused = workspace
        .filter_assigned_agent(&mut TicketFilter::default(), Some("Folio"))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("fits more than one Agent"), "{refused}");
}

#[test]
fn the_project_lists_the_agents_its_tickets_and_automations_use() {
    let (dir, mut workspace) = workspace();
    let project = workspace
        .create_project("Press kit", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    let [folio, reviewer, _unused] =
        ["Folio", "Reviewer", "Designer"].map(|name| agent(&mut workspace, name));
    let reference = workspace
        .create_ticket_in_project("Film the reel", Some(&project))
        .unwrap()
        .reference;
    workspace
        .change_ticket(&reference, assign(Some(&folio)))
        .unwrap();
    automation(&mut workspace, &reviewer, Trigger::TicketCreated);
    let mut listed = workspace.project_agents(Some(&project)).unwrap();
    listed.sort();
    let mut expected = vec![folio, reviewer];
    expected.sort();
    assert_eq!(listed, expected);
}

#[test]
fn assigning_starts_nothing_on_this_desktop_or_the_next() {
    let mut devices = Devices::new(&["desk", "laptop"]);
    let desk = &mut devices.workspaces[0];
    let folio = agent(desk, "Folio");
    let ticket = desk.create_ticket("Film the reel").unwrap();
    let reference = ticket.reference;
    devices.sync(0);
    devices.sync(1);
    let watching = [0, 1].map(|device| {
        let workspace = &mut devices.workspaces[device];
        let started = automation(workspace, &folio, Trigger::TicketUpdated);
        let before = runs(workspace, &started);
        (started, before, workspace.workspace_event_head().unwrap())
    });

    devices.workspaces[0]
        .change_ticket(&reference, assign(Some("Folio")))
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let arrived = devices.workspaces[1]
        .show_ticket(&reference)
        .unwrap()
        .assigned_agent
        .unwrap();
    // The ticket's file names the Agent beside its ID.
    let desk = &mut devices.workspaces[0];
    let record = desk
        .export_sync_record(SyncKind::Ticket, &ticket.id)
        .unwrap();
    let file = desk.sync_file_text(&record).unwrap();
    assert!(file.contains(&format!("\"{folio}\" # Folio")), "{file}");
    assert_eq!(
        (arrived.id, arrived.name.as_str()),
        (folio.clone(), "Folio")
    );
    for (device, (started, before, cursor)) in watching.into_iter().enumerate() {
        let workspace = &mut devices.workspaces[device];
        assert_eq!(runs(workspace, &started), before, "desktop {device}");
        // An assignment only, and the other desktop knows it came through Workspace sync.
        let events: Vec<_> = workspace
            .workspace_events_after(cursor, 100)
            .unwrap()
            .into_iter()
            .map(|event| (event.kind, event.actor))
            .collect();
        let actor = [WorkspaceActor::Person, WorkspaceActor::WorkspaceSync][device];
        assert_eq!(
            events,
            [(WorkspaceEventType::TicketAssigned, actor)],
            "desktop {device}"
        );
    }
}

#[test]
fn an_existing_workspace_upgrades_with_nobody_assigned() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 135).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO tickets (id, reference, title, status)
             VALUES ('t-1', 'T-UP1', 'Film the reel', 'Todo');",
        )
        .unwrap();

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.show_ticket("T-UP1").unwrap().assigned_agent, None);
    let folio = agent(&mut workspace, "Folio");
    let assigned = workspace
        .change_ticket("T-UP1", assign(Some(&folio)))
        .unwrap();
    assert!(assigned.assigned_agent.unwrap().available);
}

#[test]
fn an_export_with_files_names_the_agent() {
    let (dir, mut workspace) = workspace();
    let folio = agent(&mut workspace, "Folio");
    let reference = workspace.create_ticket("Film the reel").unwrap().reference;
    workspace
        .change_ticket(&reference, assign(Some(&folio)))
        .unwrap();
    let export = workspace
        .export_markdown_with_files(MarkdownExportSource::Ticket { reference }, dir.path())
        .unwrap();
    let written = std::fs::read_to_string(export.directory.join("content.md")).unwrap();
    assert!(
        written.starts_with("---\nassigned_agent: \"Folio\"\n---\n\n# "),
        "{written}"
    );
}
