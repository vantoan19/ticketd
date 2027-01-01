//! What a Board reads of a Project's own statuses: its columns, their counts and their pages.

#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use ticketd_core::{
    ProjectStatusEdit, RecordKind, Status, TicketFilter, TicketOrder, TicketPatch, TicketTagColor,
    Workspace, WriteRequest, WriteResult,
};

struct World {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    project: String,
}

/// Todo, Drafting and Scheduled (In progress, Drafting its default), In review, Done.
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
    fn add(&mut self, name: &str, kind: Status) -> String {
        self.workspace
            .add_project_status(&self.project, name, kind, TicketTagColor::Teal, None)
            .unwrap()
            .statuses
            .into_iter()
            .find(|status| status.name == name)
            .unwrap()
            .id
            .unwrap()
    }

    fn create(&mut self, title: &str, project: bool) -> String {
        let project = project.then_some(self.project.as_str());
        self.workspace
            .create_ticket_in_project(title, project)
            .unwrap()
            .reference
    }

    fn set(&mut self, reference: &str, patch: TicketPatch) {
        self.workspace.change_ticket(reference, patch).unwrap();
    }

    fn page(&self, status: Option<Status>, ids: &[&str]) -> Vec<String> {
        self.workspace
            .find_ticket_rows(&TicketFilter {
                status,
                project_statuses: ids.iter().map(ToString::to_string).collect(),
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|row| row.title)
            .collect()
    }
}

fn kind(status: Status) -> TicketPatch {
    TicketPatch {
        status: Some(status),
        ..Default::default()
    }
}

#[test]
fn workspace_editor_samples_omit_private_projects_even_before_the_first_edit() {
    let mut world = world();
    let unlinked = world.create("Still shared", false);
    world.create("The Project's ticket", true);
    let filter = TicketFilter {
        workspace_status_scope: true,
        status: Some(Status::Todo),
        ..Default::default()
    };
    assert_eq!(world.workspace.find_ticket_rows(&filter).unwrap().len(), 2);
    world.add("Local", Status::InProgress);
    let rows = world.workspace.find_ticket_rows(&filter).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reference, unlinked);
}

#[test]
#[allow(clippy::panic)] // Report an unexpected preview outcome.
fn the_workspace_editor_rechecks_impact_before_changing_or_removing_a_status() {
    use ticketd_core::StatusChange;
    let mut world = world();
    world
        .workspace
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let change = || ProjectStatusEdit {
        kind: Some(Status::InReview),
        ..Default::default()
    };
    let before = world
        .workspace
        .preview_workspace_status_edit("Drafting", &change())
        .unwrap();
    let ticket = world.create("A shared draft", true);
    let drafting = || TicketPatch {
        project_status: Some("Drafting".into()),
        ..Default::default()
    };
    world.set(&ticket, drafting());
    let edited = world
        .workspace
        .edit_workspace_status_if_unchanged("Drafting", change(), Some(&before))
        .unwrap();
    let StatusChange::Changed(now) = edited else {
        panic!("a changed preview must not write")
    };
    assert_eq!(now.tickets, 1);
    assert_eq!(now.projects[0].id, world.project);
    assert_eq!(
        world.workspace.show_ticket(&ticket).unwrap().status,
        Status::InProgress
    );
    assert!(matches!(
        world
            .workspace
            .edit_workspace_status_if_unchanged("Drafting", change(), Some(&now))
            .unwrap(),
        StatusChange::Applied(_)
    ));
    assert_eq!(
        world.workspace.show_ticket(&ticket).unwrap().status,
        Status::InReview
    );
    let preview = world
        .workspace
        .preview_workspace_status_delete("Drafting", Some("Done"))
        .unwrap();
    let other = world.create("Another draft", false);
    world.set(&other, drafting());
    let removed = world
        .workspace
        .delete_workspace_status_if_unchanged("Drafting", Some("Done"), &preview)
        .unwrap();
    let StatusChange::Changed(updated) = removed else {
        panic!("an unconfirmed deletion moved tickets")
    };
    assert_eq!(updated.tickets, 2);
    assert_eq!(
        world.workspace.show_ticket(&other).unwrap().status,
        Status::InReview
    );
    let removed = world
        .workspace
        .delete_workspace_status_if_unchanged("Drafting", Some("Done"), &updated)
        .unwrap();
    let StatusChange::Applied(receipt) = removed else {
        panic!("a fresh confirmation should apply")
    };
    assert_eq!(
        world.workspace.show_ticket(&ticket).unwrap().status,
        Status::Done
    );
    world
        .workspace
        .undo_workspace_status_removal(&receipt)
        .unwrap();
    for reference in [ticket, other] {
        assert_eq!(
            world
                .workspace
                .show_ticket(&reference)
                .unwrap()
                .project_status
                .unwrap()
                .name,
            "Drafting"
        );
    }
}

#[test]
fn an_unconfigured_project_uses_the_workspace_status_ids_and_filters() {
    let mut world = world();
    let ticket = world.create("Film the reel", true);
    let workspace = world
        .workspace
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let draft = workspace
        .statuses
        .into_iter()
        .find(|status| status.name == "Drafting")
        .unwrap()
        .id
        .unwrap();
    let project = world.workspace.project_statuses(&world.project).unwrap();
    assert!(!project.own);
    assert_eq!(
        project
            .statuses
            .iter()
            .find(|status| status.name == "Drafting")
            .and_then(|status| status.id.as_deref()),
        Some(draft.as_str())
    );
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some("drafting".into()),
            ..Default::default()
        },
    );
    let mut filter = TicketFilter {
        project: Some(world.project.clone()),
        ..Default::default()
    };
    world
        .workspace
        .filter_status(&mut filter, "Drafting")
        .unwrap();
    assert_eq!(
        world.workspace.find_ticket_rows(&filter).unwrap()[0].reference,
        ticket
    );
    let (kinds, named) = world.workspace.count_board(&filter).unwrap();
    assert_eq!(kinds.in_progress, 1);
    assert_eq!(named.get(&draft), Some(&1));
}

#[test]
fn workspace_statuses_show_on_unlinked_tickets_and_can_be_filtered() {
    let mut world = world();
    let ticket = world.create("Outside", false);
    world.set(&ticket, kind(Status::InProgress));
    let before = world.workspace.show_ticket(&ticket).unwrap();
    let statuses = world
        .workspace
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let drafting = statuses
        .statuses
        .iter()
        .find(|status| status.name == "Drafting")
        .unwrap();
    let shown = world.workspace.show_ticket(&ticket).unwrap();
    assert_eq!(shown.updated_at, before.updated_at);
    assert_eq!(shown.project_status.unwrap().name, "In progress");
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some("dRaFtInG".into()),
            ..Default::default()
        },
    );

    let mut filter = TicketFilter {
        unlinked: true,
        ..Default::default()
    };
    world
        .workspace
        .filter_status(&mut filter, "Drafting")
        .unwrap();
    assert_eq!(
        world.workspace.find_ticket_rows(&filter).unwrap()[0].reference,
        ticket
    );
    let (counts, by_status) = world.workspace.count_board(&filter).unwrap();
    assert_eq!(counts.in_progress, 1);
    assert_eq!(by_status.get(drafting.id.as_ref().unwrap()), Some(&1));
}

#[test]
fn workspace_statuses_carry_by_name_across_scopes_and_return_after_restoring() {
    let mut world = world();
    let project_id = world.add("Drafting", Status::InProgress);
    let workspace_id = world
        .workspace
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Drafting")
        .unwrap()
        .id
        .unwrap();
    let ticket = world.create("Film the reel", false);
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some(workspace_id.clone()),
            ..Default::default()
        },
    );
    let shown = |world: &World| {
        world
            .workspace
            .show_ticket(&ticket)
            .unwrap()
            .project_status
            .unwrap()
            .id
    };
    let project = world.project.clone();
    world.set(
        &ticket,
        TicketPatch {
            project_id: Some(Some(project)),
            ..Default::default()
        },
    );
    assert_eq!(shown(&world), project_id);
    world.set(
        &ticket,
        TicketPatch {
            project_id: Some(None),
            ..Default::default()
        },
    );
    assert_eq!(shown(&world), workspace_id);

    world.set(&ticket, kind(Status::Done));
    let versions = world
        .workspace
        .versions(RecordKind::Ticket, &ticket)
        .unwrap();
    world.workspace.restore_version(versions[0].id).unwrap();
    assert_eq!(shown(&world), workspace_id);
    let canonical = world.create("Film the reel from the brief", false);
    world
        .workspace
        .mark_duplicate(&ticket, &canonical, None)
        .unwrap();
    assert_eq!(
        world.workspace.show_ticket(&ticket).unwrap().status,
        Status::Duplicate
    );
    world.workspace.remove_duplicate(&ticket, None).unwrap();
    assert_eq!(shown(&world), workspace_id);
}

#[test]
fn sharing_projects_keep_exact_ids_across_moves_and_in_workspace_impact() {
    use ticketd_core::ProjectStatusSource;

    let mut world = world();
    let other_path = world._dir.path().join("Second checkout");
    std::fs::create_dir(&other_path).unwrap();
    let other = world
        .workspace
        .create_project("Edit room", other_path.to_str().unwrap())
        .unwrap()
        .id;
    let statuses = world
        .workspace
        .add_workspace_status("Drafting", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let id = statuses
        .statuses
        .into_iter()
        .find(|status| status.name == "Drafting")
        .unwrap()
        .id
        .unwrap();
    world
        .workspace
        .add_workspace_status("Editing", Status::InProgress, TicketTagColor::Purple, None)
        .unwrap();
    let catalog = world.workspace.project_status_catalog().unwrap();
    assert_eq!(
        catalog.project_sources[&world.project],
        ProjectStatusSource::Workspace
    );
    assert_eq!(
        catalog.project_sources[&other],
        ProjectStatusSource::Workspace
    );
    assert!(catalog.project_statuses.is_empty());

    let ticket = world.create("Film the reel", true);
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some("Drafting".into()),
            ..Default::default()
        },
    );
    for project in [Some(other.clone()), None, Some(world.project.clone())] {
        world.set(
            &ticket,
            TicketPatch {
                project_id: Some(project),
                ..Default::default()
            },
        );
        assert_eq!(
            world
                .workspace
                .show_ticket(&ticket)
                .unwrap()
                .project_status
                .unwrap()
                .id,
            id
        );
    }
    let archived = world
        .workspace
        .create_ticket_in_project("Archive the footage", Some(&other))
        .unwrap()
        .reference;
    world.set(
        &archived,
        TicketPatch {
            project_status: Some("Drafting".into()),
            ..Default::default()
        },
    );
    world.workspace.set_trashed(&archived, true, None).unwrap();
    world.workspace.set_project_archived(&other, true).unwrap();

    let preview = world
        .workspace
        .preview_workspace_status_delete("Drafting", Some("Editing"))
        .unwrap();
    assert_eq!((preview.tickets, preview.trashed_tickets), (2, 1));
    assert!(
        preview
            .projects
            .iter()
            .any(|project| project.id == other && project.trashed_tickets == 1)
    );
    assert!(
        preview
            .projects
            .iter()
            .any(|project| project.id == world.project && project.tickets == 1)
    );
    let removal = world
        .workspace
        .delete_workspace_status("Drafting", Some("Editing"), None)
        .unwrap();
    assert_eq!(removal.tickets.len(), 2);
    assert_eq!(
        world
            .workspace
            .show_ticket(&ticket)
            .unwrap()
            .project_status
            .unwrap()
            .name,
        "Editing"
    );
    assert!(
        world
            .workspace
            .undo_workspace_status_removal(&removal)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        world
            .workspace
            .show_ticket(&ticket)
            .unwrap()
            .project_status
            .unwrap()
            .id,
        id
    );
}

#[test]
fn workspace_default_pins_existing_tickets_and_deletion_moves_trash_too() {
    let mut world = world();
    world.add("Private status", Status::InProgress);
    let shared_path = world._dir.path().join("Shared checkout");
    std::fs::create_dir(&shared_path).unwrap();
    let shared = world
        .workspace
        .create_project("Shared project", shared_path.to_str().unwrap())
        .unwrap()
        .id;
    let linked = world
        .workspace
        .create_ticket_in_project("Earlier project ticket", Some(&shared))
        .unwrap()
        .reference;
    let earlier = world.create("Earlier", false);
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    world
        .workspace
        .edit_workspace_status(
            "Next",
            ProjectStatusEdit {
                default: true,
                ..Default::default()
            },
        )
        .unwrap();
    let next = world.create("Next ticket", false);
    let shown = |world: &World, reference: &str| {
        world
            .workspace
            .show_ticket(reference)
            .unwrap()
            .project_status
            .unwrap()
            .name
    };
    assert_eq!(shown(&world, &earlier), "Todo");
    assert_eq!(shown(&world, &linked), "Todo");
    assert_eq!(shown(&world, &next), "Next");
    world.workspace.set_trashed(&next, true, None).unwrap();
    let preview = world
        .workspace
        .preview_workspace_status_delete("Next", Some("Todo"))
        .unwrap();
    assert_eq!((preview.tickets, preview.trashed_tickets), (1, 1));
    let removal = world
        .workspace
        .delete_workspace_status("Next", Some("Todo"), None)
        .unwrap();
    assert!(
        world
            .workspace
            .undo_workspace_status_removal(&removal)
            .unwrap()
            .is_empty()
    );
    world.workspace.set_trashed(&next, false, None).unwrap();
    assert_eq!(shown(&world, &next), "Next");
}

#[test]
fn a_column_pages_and_counts_the_tickets_that_show_its_status() {
    let mut world = world();
    // In progress already, before the Project has statuses: it names only its kind.
    let early = world.create("Early", true);
    world.set(&early, kind(Status::InProgress));
    let local = world.create("Outside", false);
    world.set(&local, kind(Status::InProgress));
    let drafting = world.add("Drafting", Status::InProgress);
    let scheduled = world.add("Scheduled", Status::InProgress);
    // Drafting came after the built-in-named first status, which stays the default.
    let columns = world.workspace.project_status_columns().unwrap();
    let columns = &columns[&world.project];
    let names: Vec<_> = columns
        .iter()
        .map(|c| (c.name.as_str(), c.default))
        .collect();
    assert_eq!(
        names,
        [
            ("Todo", true),
            ("In progress", true),
            ("In review", true),
            ("Done", true),
            ("Drafting", false),
            ("Scheduled", false)
        ]
    );
    let progress = columns[1].id.clone();
    let later = world.create("Later", true);
    world.set(
        &later,
        TicketPatch {
            project_status: Some("Scheduled".into()),
            ..Default::default()
        },
    );

    assert_eq!(world.page(None, &[&progress]), ["Early"]);
    assert_eq!(world.page(None, &[&scheduled]), ["Later"]);
    assert_eq!(world.page(None, &[&drafting]), [""; 0]);
    // Either list lets a ticket in.
    assert_eq!(
        world.page(Some(Status::InProgress), &[&drafting]),
        ["Later", "Outside", "Early"]
    );
    // A status that was deleted meanwhile shows nothing, not everything.
    assert_eq!(world.page(None, &["gone"]), [""; 0]);

    let board = TicketFilter {
        project: Some(world.project.clone()),
        ..Default::default()
    };
    let (counts, by_status) = world.workspace.count_board(&board).unwrap();
    assert_eq!(counts.in_progress, 2);
    assert_eq!(by_status.get(&progress), Some(&1));
    assert_eq!(by_status.get(&scheduled), Some(&1));
    assert_eq!(by_status.get(&drafting), None);
    // Without one chosen Project there are no columns of its own to count.
    let all = world
        .workspace
        .count_board(&TicketFilter::default())
        .unwrap();
    assert!(all.1.is_empty());
}

#[test]
fn renaming_or_moving_a_status_moves_the_change_token_the_desktop_watches() {
    let mut world = world();
    let scheduled = world.add("Scheduled", Status::InProgress);
    let before = world.workspace.change_token().unwrap();
    world
        .workspace
        .move_project_status(
            &world.project,
            &scheduled,
            ticketd_core::StatusPlace::Before("Todo"),
        )
        .unwrap();
    assert_ne!(world.workspace.change_token().unwrap(), before);
    let columns = world.workspace.project_status_columns().unwrap();
    assert_eq!(columns[&world.project][0].name, "Scheduled");
}

#[test]
fn a_status_name_finds_its_tickets_in_one_project_or_all_and_a_kind_covers_all() {
    let mut world = world();
    let scheduled = world.add("Scheduled", Status::InProgress);
    let ticket = world.create("Later", true);
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some(scheduled),
            ..Default::default()
        },
    );
    let outside = world.create("Outside", false);
    world.set(&outside, kind(Status::InProgress));

    let find = |world: &World, project: Option<&str>, text: &str| {
        let mut filter = TicketFilter {
            project: project.map(str::to_owned),
            ..Default::default()
        };
        world.workspace.filter_status(&mut filter, text)?;
        Ok::<_, ticketd_core::Error>(
            world
                .workspace
                .find_ticket_rows(&filter)?
                .into_iter()
                .map(|row| row.title)
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(find(&world, None, "scheduled").unwrap(), ["Later"]);
    assert_eq!(
        find(&world, Some(&world.project), "Scheduled").unwrap(),
        ["Later"]
    );
    assert_eq!(
        find(&world, None, "in-progress").unwrap(),
        ["Outside", "Later"]
    );
    let error = find(&world, None, "Shipped").unwrap_err().to_string();
    assert!(
        error.contains("Scheduled") && error.contains("Canceled"),
        "{error}"
    );
}

#[test]
fn a_new_ticket_can_start_in_a_status_and_an_unchanged_request_reads_as_before() {
    let mut world = world();
    let scheduled = world.add("Scheduled", Status::InProgress);
    let request = |project_status: Option<String>| WriteRequest::CreateTicketWithContent {
        ticket_type: None,
        fields: Default::default(),
        title: "Plan the sale".into(),
        body: String::new(),
        status: Status::InProgress,
        project_id: Some(world.project.clone()),
        plan_id: None,
        tags: Vec::new(),
        follow: false,
        blockers: Vec::new(),
        project_status,
    };
    let unchanged = serde_json::to_string(&request(None)).unwrap();
    assert!(!unchanged.contains("project_status"), "{unchanged}");
    let request = request(Some(scheduled));
    let WriteResult::Ticket(ticket) = world.workspace.write(None, request).unwrap() else {
        panic!("a new ticket was expected");
    };
    assert_eq!(ticket.project_status.unwrap().name, "Scheduled");
}

#[test]
fn one_projects_list_pages_its_statuses_in_their_order_inside_each_kind() {
    let mut world = world();
    let early = world.create("Early", true);
    world.set(&early, kind(Status::InProgress));
    world.add("Drafting", Status::InProgress);
    world.add("Scheduled", Status::InProgress);
    for (title, status) in [("Draft", "Drafting"), ("Later", "Scheduled")] {
        let reference = world.create(title, true);
        world.set(
            &reference,
            TicketPatch {
                project_status: Some(status.into()),
                ..Default::default()
            },
        );
    }
    world.create("Waiting", true);
    let titles = |project: Option<&str>, offset: u32| -> Vec<String> {
        world
            .workspace
            .find_ticket_rows(&TicketFilter {
                project: project.map(Into::into),
                order: TicketOrder::Workflow,
                limit: 2,
                offset,
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|row| row.title)
            .collect()
    };
    let one = Some(world.project.as_str());
    assert_eq!(titles(one, 0), ["Early", "Draft"]);
    assert_eq!(titles(one, 2), ["Later", "Waiting"]);
    // Every other list keeps today's order: newest first inside a kind.
    assert_eq!(titles(None, 0), ["Later", "Draft"]);
}

#[test]
fn a_private_copy_keeps_explicit_choices_and_workspace_cannot_rename_them() {
    use ticketd_core::{ProjectStatusSource, ProjectStatusSourceOutcome};
    let mut world = world();
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    let ticket = world.create("Ticket", true);
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some("Next".into()),
            ..Default::default()
        },
    );
    let before = world
        .workspace
        .show_ticket(&ticket)
        .unwrap()
        .project_status
        .unwrap();
    let source = ProjectStatusSource::Private;
    let preview = world
        .workspace
        .preview_project_status_source(&world.project, source)
        .unwrap();
    assert_eq!((preview.affected_tickets, preview.remapped_tickets), (0, 1));
    assert!(matches!(
        world
            .workspace
            .change_project_status_source(&world.project, source, &preview)
            .unwrap(),
        ProjectStatusSourceOutcome::Applied(_)
    ));
    world
        .workspace
        .edit_workspace_status(
            "Next",
            ProjectStatusEdit {
                name: Some("Waiting".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let after = world
        .workspace
        .show_ticket(&ticket)
        .unwrap()
        .project_status
        .unwrap();
    assert_eq!(after.name, "Next");
    assert_ne!(before.id, after.id);
}

#[test]
#[allow(clippy::panic)]
fn returning_to_the_workspace_previews_trash_and_undo_preserves_later_status_edits() {
    use ticketd_core::{ProjectStatusSource, ProjectStatusSourceOutcome};

    let mut world = world();
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    world.add("Waiting", Status::Todo);
    let untouched = world.create("Wait here", true);
    let edited = world.create("Keep doing this", true);
    let trashed = world.create("Discarded", true);
    for ticket in [&untouched, &edited, &trashed] {
        world.set(
            ticket,
            TicketPatch {
                project_status: Some("Waiting".into()),
                ..Default::default()
            },
        );
    }
    world.workspace.set_trashed(&trashed, true, None).unwrap();
    let source = ProjectStatusSource::Workspace;
    let preview = world
        .workspace
        .preview_project_status_source(&world.project, source)
        .unwrap();
    assert_eq!(
        (preview.affected_tickets, preview.affected_trashed_tickets),
        (3, 1)
    );
    assert_eq!(
        (&*preview.samples[0].from, &*preview.samples[0].to),
        ("Waiting", "Todo")
    );

    world.set(
        &edited,
        TicketPatch {
            project_status: Some("Next".into()),
            ..Default::default()
        },
    );
    let outcome = world
        .workspace
        .change_project_status_source(&world.project, source, &preview)
        .unwrap();
    let ProjectStatusSourceOutcome::Changed(preview) = outcome else {
        panic!("the preview should be stale");
    };
    assert_eq!(preview.affected_tickets, 2);
    let outcome = world
        .workspace
        .change_project_status_source(&world.project, source, &preview)
        .unwrap();
    let ProjectStatusSourceOutcome::Applied(change) = outcome else {
        panic!("the reviewed choice should apply");
    };
    let catalog = world.workspace.project_status_catalog().unwrap();
    assert!(!catalog.project_statuses.contains_key(&world.project));
    assert!(
        catalog.retained_status_names[&world.project]
            .values()
            .any(|name| name == "Waiting")
    );

    let mut forged = serde_json::to_value(&change).unwrap();
    let mut receipt: serde_json::Value =
        serde_json::from_str(forged["receipt"].as_str().unwrap()).unwrap();
    receipt["previous_mode"] = serde_json::json!("built_in");
    forged["receipt"] = serde_json::json!(receipt.to_string());
    assert!(
        world
            .workspace
            .undo_project_status_source(&serde_json::from_value(forged).unwrap())
            .is_err()
    );

    let latest = world
        .workspace
        .versions(RecordKind::Ticket, &untouched)
        .unwrap()[0]
        .id;
    assert_eq!(
        world
            .workspace
            .version(latest)
            .unwrap()
            .project_status
            .unwrap()
            .name,
        "Waiting"
    );
    world.set(&edited, kind(Status::InReview));
    let cursor = world.workspace.workspace_event_head().unwrap();
    world.workspace.undo_project_status_source(&change).unwrap();
    let events = world.workspace.workspace_events_after(cursor, 100).unwrap();
    assert!(!events.is_empty());
    assert!(
        events
            .iter()
            .all(|event| event.actor == ticketd_core::WorkspaceActor::StatusSetup)
    );
    assert_eq!(
        world
            .workspace
            .show_ticket(&untouched)
            .unwrap()
            .project_status
            .unwrap()
            .name,
        "Waiting"
    );
    assert_eq!(
        world.workspace.show_ticket(&edited).unwrap().status,
        Status::InReview
    );
    assert_eq!(
        world.workspace.list_trash().unwrap()[0]
            .project_status
            .as_ref()
            .unwrap()
            .name,
        "Waiting"
    );
    assert!(world.workspace.undo_project_status_source(&change).is_err());
}

#[test]
fn a_project_keeping_built_in_statuses_copies_those_names() {
    use ticketd_core::{ProjectStatusSource, ProjectStatusSourceOutcome};

    let mut world = world();
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    world
        .workspace
        .edit_workspace_status(
            "Next",
            ProjectStatusEdit {
                default: true,
                ..Default::default()
            },
        )
        .unwrap();
    let ticket = world.create("Ticket", true);
    let source = ProjectStatusSource::BuiltIn;
    let preview = world
        .workspace
        .preview_project_status_source(&world.project, source)
        .unwrap();
    assert!(matches!(
        world
            .workspace
            .change_project_status_source(&world.project, source, &preview)
            .unwrap(),
        ProjectStatusSourceOutcome::Applied(_)
    ));
    assert!(
        world
            .workspace
            .show_ticket(&ticket)
            .unwrap()
            .project_status
            .is_none()
    );

    let source = ProjectStatusSource::Private;
    let preview = world
        .workspace
        .preview_project_status_source(&world.project, source)
        .unwrap();
    assert_eq!(preview.affected_tickets, 0);
    assert!(matches!(
        world
            .workspace
            .change_project_status_source(&world.project, source, &preview)
            .unwrap(),
        ProjectStatusSourceOutcome::Applied(_)
    ));
    let status = world
        .workspace
        .show_ticket(&ticket)
        .unwrap()
        .project_status
        .unwrap();
    assert_eq!(status.name, "Todo");
    assert_eq!(status.color, TicketTagColor::Neutral);
}

#[test]
fn a_multi_project_board_uses_the_shared_statuses_until_a_project_chooses_its_own() {
    use ticketd_core::{BoardStatusScope, ProjectStatusSource, ProjectStatusSourceOutcome};

    let mut world = world();
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    let another_path = world._dir.path().join("Another checkout");
    std::fs::create_dir(&another_path).unwrap();
    let another = world
        .workspace
        .create_project("Another", another_path.to_str().unwrap())
        .unwrap()
        .id;
    let first = world.create("Shared first", true);
    let second = world
        .workspace
        .create_ticket_in_project("Shared second", Some(&another))
        .unwrap()
        .reference;
    for reference in [&first, &second] {
        world.set(
            reference,
            TicketPatch {
                project_status: Some("Next".into()),
                ..Default::default()
            },
        );
    }
    let all = TicketFilter {
        limit: 1,
        ..Default::default()
    };
    let layout = world.workspace.board_status_layout(&all).unwrap();
    assert_eq!(layout.scope, BoardStatusScope::Workspace);
    let next = layout
        .columns
        .iter()
        .find(|status| status.name == "Next")
        .unwrap()
        .id
        .clone();
    assert_eq!(world.workspace.count_board(&all).unwrap().1[&next], 2);
    let page = world.workspace.find_ticket_row_page(&all).unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.next_offset, Some(1));

    let project = TicketFilter {
        project: Some(world.project.clone()),
        ..all.clone()
    };
    let source = ProjectStatusSource::BuiltIn;
    let preview = world
        .workspace
        .preview_project_status_source(&another, source)
        .unwrap();
    assert!(matches!(
        world
            .workspace
            .change_project_status_source(&another, source, &preview)
            .unwrap(),
        ProjectStatusSourceOutcome::Applied(_)
    ));
    assert_eq!(
        world.workspace.board_status_layout(&all).unwrap().scope,
        BoardStatusScope::Kinds
    );
    assert!(world.workspace.count_board(&all).unwrap().1.is_empty());
    world.workspace.add_tag(&first, "newsletter").unwrap();
    let tagged = TicketFilter {
        tags: vec!["newsletter".to_owned()],
        ..all.clone()
    };
    assert_eq!(
        world.workspace.board_status_layout(&tagged).unwrap().scope,
        BoardStatusScope::Workspace
    );
    assert_eq!(world.workspace.count_board(&tagged).unwrap().1[&next], 1);
    world.workspace.add_tag(&second, "newsletter").unwrap();
    assert_eq!(
        world.workspace.board_status_layout(&tagged).unwrap().scope,
        BoardStatusScope::Kinds
    );

    assert_eq!(
        world.workspace.board_status_layout(&project).unwrap().scope,
        BoardStatusScope::Workspace
    );
    assert_eq!(world.workspace.count_board(&project).unwrap().1[&next], 1);
}

#[test]
fn archived_private_tickets_keep_their_cards_and_their_own_fallback_totals() {
    use ticketd_core::BoardStatusScope;

    let mut world = world();
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    let shared = world.create("Shared", false);
    world.set(
        &shared,
        TicketPatch {
            project_status: Some("Next".into()),
            ..Default::default()
        },
    );
    world.add("Local", Status::Todo);
    let archived = world.create("Archived", true);
    world.set(
        &archived,
        TicketPatch {
            project_status: Some("Local".into()),
            ..Default::default()
        },
    );
    world
        .workspace
        .set_project_archived(&world.project, true)
        .unwrap();

    let all = TicketFilter {
        order: TicketOrder::Workflow,
        limit: 1,
        ..Default::default()
    };
    let summary = world.workspace.count_board_with_layout(&all).unwrap();
    assert_eq!(summary.layout.scope, BoardStatusScope::Workspace);
    assert_eq!(summary.counts.todo, 2);
    assert_eq!(summary.unmapped_statuses.todo, 1);
    let next = summary
        .layout
        .columns
        .iter()
        .find(|status| status.name == "Next")
        .unwrap()
        .id
        .clone();
    assert_eq!(summary.project_statuses[&next], 1);
    let head = world.workspace.find_ticket_row_page(&all).unwrap();
    assert_eq!(head.rows[0].reference, shared);
    assert_eq!(head.next_offset, Some(1));

    let fallback = TicketFilter {
        status: Some(Status::Todo),
        board_unmapped_status: true,
        ..all.clone()
    };
    let page = world.workspace.find_ticket_row_page(&fallback).unwrap();
    assert_eq!(page.rows[0].reference, archived);
    assert_eq!(page.rows[0].project_status.as_ref().unwrap().name, "Local");
    assert_eq!(page.next_offset, None);
    assert_eq!(
        world
            .workspace
            .count_board_with_layout(&fallback)
            .unwrap()
            .counts
            .todo,
        1
    );
    let exact = TicketFilter {
        project_statuses: vec![next],
        ..all
    };
    assert_eq!(
        world.workspace.find_ticket_rows(&exact).unwrap()[0].reference,
        shared
    );
}

#[test]
fn a_plan_chooses_its_layout_from_every_non_trashed_member_even_off_the_page() {
    use ticketd_core::BoardStatusScope;

    let mut world = world();
    world
        .workspace
        .add_workspace_status("Next", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    world.add("Local", Status::Todo);
    let private = world.create("Private Plan member", true);
    let shared = world.create("Visible member", false);
    world.set(
        &shared,
        TicketPatch {
            project_status: Some("Next".into()),
            ..Default::default()
        },
    );
    let plan = world.workspace.create_plan("Delivery").unwrap();
    world
        .workspace
        .set_plan(&private, Some(&plan.id), None)
        .unwrap();
    world
        .workspace
        .set_plan(&shared, Some(&plan.id), None)
        .unwrap();

    let filter = TicketFilter {
        plan: Some(plan.id),
        query: "Visible".into(),
        limit: 1,
        ..Default::default()
    };
    let summary = world.workspace.count_board_with_layout(&filter).unwrap();
    assert_eq!(summary.layout.scope, BoardStatusScope::Kinds);
    assert_eq!(summary.counts.total(), 1);
    assert!(summary.project_statuses.is_empty());
    world.workspace.set_trashed(&private, true, None).unwrap();
    let summary = world.workspace.count_board_with_layout(&filter).unwrap();
    assert_eq!(summary.layout.scope, BoardStatusScope::Workspace);
    assert_eq!(summary.counts.total(), 1);
    assert_eq!(summary.project_statuses.values().sum::<u64>(), 1);
    assert_eq!(
        world.workspace.find_ticket_rows(&filter).unwrap()[0].reference,
        shared
    );
}

#[test]
fn a_tag_that_isolates_a_private_project_uses_its_board_columns() {
    use ticketd_core::BoardStatusScope;

    let mut world = world();
    let drafting = world.add("Drafting", Status::InProgress);
    let ticket = world.create("Press notes", true);
    world.set(
        &ticket,
        TicketPatch {
            project_status: Some("Drafting".into()),
            ..Default::default()
        },
    );
    world.workspace.add_tag(&ticket, "newsletter").unwrap();
    let filter = TicketFilter {
        tags: vec!["newsletter".to_owned()],
        ..Default::default()
    };
    let summary = world.workspace.count_board_with_layout(&filter).unwrap();
    assert_eq!(summary.layout.scope, BoardStatusScope::Project);
    assert_eq!(summary.project_statuses[&drafting], 1);
    assert_eq!(summary.unmapped_statuses.in_progress, 0);
    let unmapped = TicketFilter {
        status: Some(Status::InProgress),
        board_unmapped_status: true,
        ..filter
    };
    assert!(
        world
            .workspace
            .find_ticket_rows(&unmapped)
            .unwrap()
            .is_empty()
    );
}
