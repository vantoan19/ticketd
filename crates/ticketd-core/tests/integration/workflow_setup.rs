use rusqlite::Connection;
use ticketd_core::Workspace;

#[test]
fn opening_a_workspace_adds_empty_ticket_type_storage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Untyped").unwrap();

    let connection = Connection::open(path).unwrap();
    let stored = connection
        .query_row(
            "SELECT chosen_type, type_id FROM tickets WHERE id = ?1",
            [&ticket.id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(stored, (None, None));
    let count: u32 = connection
        .query_row("SELECT COUNT(*) FROM ticket_types", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

use ticketd_core::{
    AgentChanges, AppliedSetup, ChangeTicketsRequest, Error, FieldType, SetupAnswer, SetupChange,
    SetupRequest, Status, TicketFilter, TicketPatch, TicketTagColor, TypeEntries, WorkspaceActor,
    WorkspaceEventType, WriteRequest, WriteResult,
};

#[allow(clippy::unwrap_used)]
fn work() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

fn save(id: Option<String>, entries: TypeEntries) -> SetupRequest {
    SetupRequest {
        changes: vec![SetupChange::SaveType { id, entries }],
        basis: None,
        moves: Default::default(),
    }
}

fn named(name: &str) -> SetupRequest {
    save(
        None,
        TypeEntries {
            name: Some(name.into()),
            ..Default::default()
        },
    )
}

#[allow(clippy::panic)]
fn applied(result: SetupAnswer) -> AppliedSetup {
    match result {
        SetupAnswer::Applied(applied) => applied,
        SetupAnswer::Review(preview) => panic!("expected applied setup, got {preview:?}"),
    }
}

fn patch(choice: Option<&str>) -> TicketPatch {
    TicketPatch {
        ticket_type: Some(choice.map(str::to_owned)),
        ..Default::default()
    }
}

#[test]
fn a_new_ticket_starts_where_the_projects_copy_of_its_workflow_starts() {
    use ticketd_core::{ProjectWorkflowEdit, StepEntries};

    let (dir, mut workspace) = work();
    let project = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    let change = |workspace: &mut Workspace, request: &str, changes: Vec<SetupChange>| {
        applied(
            workspace
                .change_setup(
                    request,
                    &SetupRequest {
                        changes,
                        basis: None,
                        moves: Default::default(),
                    },
                )
                .unwrap(),
        )
    };
    let made = change(
        &mut workspace,
        "workflow",
        vec![SetupChange::SaveWorkflow {
            id: None,
            // A copy of Everyday, so that it has a start and a Done step.
            from: Some("00000000-0000-4000-8000-000000000001".into()),
            name: Some("Fixing".into()),
            about: None,
        }],
    );
    let shared = made
        .setup
        .workflows
        .iter()
        .find(|workflow| workflow.name == "Fixing")
        .unwrap()
        .id
        .clone();
    change(&mut workspace, "type", named("Bug").changes);
    change(
        &mut workspace,
        "follow",
        vec![SetupChange::Follow {
            ticket_type: "Bug".into(),
            workflow: Some(shared.clone()),
        }],
    );
    change(
        &mut workspace,
        "copy",
        vec![SetupChange::CopyProjectWorkflow {
            project: project.clone(),
            workflow: shared,
            edits: vec![ProjectWorkflowEdit::SaveStep {
                id: None,
                entries: StepEntries {
                    name: Some("Sorting".into()),
                    kind: Some(Status::Todo),
                    start: Some(true),
                    ..Default::default()
                },
            }],
        }],
    );

    let ticket = workspace
        .create_ticket_with_patch("Crash", Some(&project), None, patch(Some("Bug")))
        .unwrap();
    assert_eq!(ticket.place.unwrap().step.name, "Sorting");
}

#[test]
fn starting_descriptions_refuse_new_file_destinations() {
    let (_dir, mut workspace) = work();
    let created = applied(workspace.change_setup("create-bug", &named("Bug")).unwrap());
    let id = created.setup.ticket_types[0].id.clone();
    for (index, description) in [
        "[Capture](ticketd://attachment/workspace/capture)",
        "![Capture][example]\n\n[example]: ticketd://attachment/workspace/capture~version",
    ]
    .into_iter()
    .enumerate()
    {
        for (case, type_id, name) in [
            ("create", None, Some("Feature".into())),
            ("edit", Some(id.clone()), None),
        ] {
            let request = save(
                type_id,
                TypeEntries {
                    name,
                    description: Some(description.into()),
                    ..Default::default()
                },
            );
            let error = workspace
                .change_setup(&format!("reject-{case}-{index}"), &request)
                .unwrap_err();
            assert!(matches!(
                error,
                Error::TicketType(message)
                    if message == "Remove new attachment links from the starting description. Add attachments after creating the ticket."
            ));
        }
        assert_eq!(workspace.workflow_setup().unwrap().ticket_types.len(), 1);
        assert_eq!(workspace.ticket_type("Bug").unwrap().description, "");
    }
}

#[test]
fn starting_descriptions_keep_legacy_file_links_and_allow_removing_them() {
    let (dir, mut workspace) = work();
    let created = applied(workspace.change_setup("create-bug", &named("Bug")).unwrap());
    let id = &created.setup.ticket_types[0].id;
    let legacy = "[Capture](ticketd://attachment/workspace/capture)";
    // Simulate a description saved before file destination validation.
    let raw = Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    raw.execute(
        "UPDATE ticket_types SET description = ?1 WHERE id = ?2",
        [legacy, id],
    )
    .unwrap();

    let edit_description = |description: &str| {
        save(
            Some(id.clone()),
            TypeEntries {
                description: Some(description.into()),
                ..Default::default()
            },
        )
    };
    let ordinary = concat!(
        "[Steps](https://example.invalid/steps)\n\n",
        "`[File example](ticketd://attachment/workspace/inline)`\n\n",
        "```markdown\n![File example](ticketd://attachment/workspace/fenced)\n```",
    );
    let revised =
        format!("[Previous capture](ticketd://attachment/workspace/capture)\n\n{ordinary}");
    let kept = applied(
        workspace
            .change_setup("keep-legacy", &edit_description(&revised))
            .unwrap(),
    );
    assert_eq!(kept.setup.ticket_types[0].description, revised);

    let removed = applied(
        workspace
            .change_setup("remove-legacy", &edit_description(ordinary))
            .unwrap(),
    );
    assert_eq!(removed.setup.ticket_types[0].description, ordinary);
    assert_eq!(
        workspace
            .undo_setup("undo-removal", &removed.change)
            .unwrap()
            .setup
            .ticket_types[0]
            .description,
        revised
    );
}

#[test]
fn typed_creation_uses_defaults_but_preserves_written_content_and_explicit_agent() {
    let (_dir, mut workspace) = work();
    let reviewer = workspace
        .create_agent(AgentChanges {
            name: Some("Bug reviewer".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let settings = save(
        None,
        TypeEntries {
            name: Some("Bug".into()),
            icon: Some("bug".into()),
            color: Some(TicketTagColor::Red),
            description: Some("## How to reproduce".into()),
            agent_id: Some(Some(reviewer.id.clone())),
            instructions: Some("Check the steps against the reported version.".into()),
            ..Default::default()
        },
    );
    let initial = applied(workspace.change_setup("setup", &settings).unwrap());
    assert_eq!(
        workspace.change_setup("setup", &settings).unwrap(),
        SetupAnswer::Applied(initial.clone())
    );
    let kind = &initial.setup.ticket_types[0];
    assert_eq!(workspace.ticket_type(" bUG ").unwrap(), *kind);
    assert!(
        workspace
            .change_setup("duplicate", &named("BUG"))
            .unwrap_err()
            .to_string()
            .contains("already exists")
    );

    let seen = workspace.workspace_event_head().unwrap();
    let WriteResult::Ticket(ticket) = workspace
        .write(
            Some("create"),
            WriteRequest::CreateTicketWithContent {
                title: "A typed ticket".into(),
                body: String::new(),
                status: Status::Todo,
                project_id: None,
                plan_id: None,
                tags: Vec::new(),
                follow: false,
                blockers: Vec::new(),
                project_status: None,
                ticket_type: Some("Bug".into()),
                fields: Default::default(),
            },
        )
        .unwrap()
    else {
        panic!("expected a ticket")
    };
    assert_eq!(ticket.body, "## How to reproduce");
    assert_eq!(ticket.assigned_agent.unwrap().id, reviewer.id);
    assert_eq!(ticket.ticket_type.unwrap().id, kind.id);
    assert_eq!(ticket.type_instructions, Some(kind.instructions.clone()));

    let log = workspace.workspace_events_after(seen, 20).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].kind, WorkspaceEventType::TicketCreated);
    let created = log[0].current.as_ref().unwrap();
    assert_eq!(created["ticket_type"], kind.id);
    assert_eq!(created["body"], kind.description);
    assert_eq!(created["assigned_agent"], reviewer.id);

    let manual = workspace
        .create_ticket_with_patch(
            "Written by hand",
            None,
            None,
            TicketPatch {
                body: Some("I wrote my own description.".into()),
                assigned_agent: Some(None),
                ..patch(Some(&kind.id))
            },
        )
        .unwrap();
    assert_eq!(manual.body, "I wrote my own description.");
    assert_eq!(manual.assigned_agent, None);
    let rows = workspace
        .find_ticket_rows(&TicketFilter::default())
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row.ticket_type.as_ref().map(|kind| kind.name.as_str()) == Some("Bug"))
    );

    let none = workspace
        .change_ticket(&manual.reference, patch(None))
        .unwrap();
    assert_eq!(none.body, manual.body);
    assert!(
        serde_json::to_value(&none)
            .unwrap()
            .get("ticket_type")
            .is_none()
    );
    let history = workspace.ticket_history(&manual.reference).unwrap();
    assert!(history.iter().any(|entry| entry.kind == "type"
        && entry.from_value == kind.id
        && entry.to_value.is_empty()));
    let unknown = workspace
        .change_ticket(&manual.reference, patch(Some("Missing")))
        .unwrap_err();
    assert!(unknown.to_string().contains("Choose one of: Bug"));
}

#[test]
fn delete_rechecks_impact_and_undo_preserves_intervening_type_changes() {
    let (_dir, mut workspace) = work();
    let bug = applied(workspace.change_setup("bug", &named("Bug")).unwrap())
        .setup
        .ticket_types[0]
        .id
        .clone();
    let _feature = workspace
        .change_setup("feature", &named("Feature"))
        .unwrap();
    let first = workspace
        .create_ticket_with_patch("First", None, None, patch(Some("Bug")))
        .unwrap();
    let second = workspace
        .create_ticket_with_patch("Second", None, None, patch(Some("Bug")))
        .unwrap();
    let mut deleting = SetupRequest {
        changes: vec![SetupChange::DeleteType { id: bug }],
        basis: None,
        moves: Default::default(),
    };
    let preview = workspace.preview_setup(&deleting).unwrap();
    assert_eq!(preview.affected_tickets, 2);
    deleting.basis = Some(preview.basis);
    let third = workspace
        .create_ticket_with_patch("Third", None, None, patch(Some("Bug")))
        .unwrap();
    let SetupAnswer::Review(fresh) = workspace.change_setup("stale", &deleting).unwrap() else {
        panic!("deletion should require a new preview");
    };
    assert_eq!(fresh.affected_tickets, 3);
    assert!(
        workspace
            .show_ticket(&third.reference)
            .unwrap()
            .ticket_type
            .is_some()
    );
    deleting.basis = Some(fresh.basis);
    let since = workspace.workspace_event_head().unwrap();
    let removed = applied(workspace.change_setup("delete", &deleting).unwrap());
    assert_eq!(removed.affected_tickets, 3);
    assert_eq!(
        workspace.show_ticket(&first.reference).unwrap().ticket_type,
        None
    );
    let deletion_events = workspace.workspace_events_after(since, 10).unwrap();
    assert_eq!(deletion_events.len(), 3);
    assert!(
        deletion_events
            .iter()
            .all(|event| event.actor == WorkspaceActor::StatusSetup)
    );

    workspace
        .change_ticket(&second.reference, patch(Some("Feature")))
        .unwrap();
    workspace
        .change_ticket(&second.reference, patch(None))
        .unwrap();
    let undone = workspace.undo_setup("undo", &removed.change).unwrap();
    assert_eq!(undone.restored_tickets, 2);
    assert_eq!(
        undone.skipped_tickets,
        std::slice::from_ref(&second.reference)
    );
    assert_eq!(
        workspace.undo_setup("undo", &removed.change).unwrap(),
        undone
    );
    assert!(workspace.undo_setup("undo-again", &removed.change).is_err());
    assert_eq!(
        workspace
            .show_ticket(&second.reference)
            .unwrap()
            .ticket_type,
        None
    );
    assert_eq!(
        workspace
            .show_ticket(&first.reference)
            .unwrap()
            .ticket_type
            .unwrap()
            .name,
        "Bug"
    );
}

#[test]
fn batch_change_is_atomic_and_undo_is_guarded_for_thirty_tickets() {
    let (_dir, mut workspace) = work();
    workspace.change_setup("new-type", &named("Bug")).unwrap();
    let references = (1..=30)
        .map(|i| {
            workspace
                .create_ticket(&format!("Ticket {i}"))
                .unwrap()
                .reference
        })
        .collect::<Vec<_>>();
    let mut request = ChangeTicketsRequest {
        tickets: references.clone(),
        ticket_type: Some("Bug".into()),
    };
    request.tickets.push("T-NO0".into());
    assert!(workspace.change_tickets("reject", &request).is_err());
    assert!(
        workspace
            .workflow_counts(None)
            .unwrap()
            .ticket_types
            .is_empty()
    );
    request.tickets.pop();

    let changed = workspace.change_tickets("batch", &request).unwrap();
    assert_eq!(changed.tickets.len(), 30);
    let type_id = &changed.tickets[0].ticket_type.as_ref().unwrap().id;
    assert_eq!(
        workspace.workflow_counts(None).unwrap().ticket_types[type_id],
        30
    );
    assert_eq!(
        workspace.change_tickets("batch", &request).unwrap(),
        changed
    );
    workspace
        .change_ticket(
            &references[4],
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();

    let undone = workspace
        .undo_change_tickets("undo-batch", &changed.change)
        .unwrap();
    assert_eq!(undone.tickets.len(), 29);
    assert_eq!(undone.skipped_tickets, [references[4].clone()]);
    assert_eq!(
        workspace.workflow_counts(None).unwrap().ticket_types[type_id],
        1
    );
}

#[test]
fn field_placements_follow_a_renamed_type_and_keep_ticket_values_on_undo() {
    let (_dir, mut workspace) = work();
    workspace.change_setup("create", &named("Bug")).unwrap();
    let kind = workspace.ticket_type("Bug").unwrap();
    let field = workspace
        .add_workspace_field("Version", FieldType::Text, false, &[], None)
        .unwrap()
        .into_iter()
        .find(|field| field.name == "Version")
        .unwrap();
    let placement = SetupRequest {
        changes: vec![SetupChange::SetTypeFields {
            id: kind.id.clone(),
            field_ids: vec![field.id.clone()],
        }],
        basis: None,
        moves: Default::default(),
    };
    let change = applied(workspace.change_setup("placement", &placement).unwrap()).change;
    let mut values = std::collections::BTreeMap::new();
    values.insert(field.id.clone(), serde_json::json!("2.0"));
    let ticket = workspace
        .create_ticket_with_patch(
            "A typed ticket",
            None,
            None,
            TicketPatch {
                fields: values,
                ..patch(Some(&kind.id))
            },
        )
        .unwrap();
    assert_eq!(ticket.fields.len(), 1);
    let renamed = save(
        Some(kind.id.clone()),
        TypeEntries {
            name: Some("Defect".into()),
            color: Some(TicketTagColor::Purple),
            ..Default::default()
        },
    );
    let renamed_change = applied(workspace.change_setup("rename", &renamed).unwrap()).change;
    let shown = workspace
        .show_ticket(&ticket.reference)
        .unwrap()
        .ticket_type
        .unwrap();
    assert_eq!(shown.id, kind.id);
    assert_eq!(shown.name, "Defect");
    assert_eq!(shown.color, TicketTagColor::Purple);
    assert!(
        workspace
            .workspace_fields()
            .unwrap()
            .iter()
            .any(|candidate| candidate.id == field.id
                && candidate.types == [kind.id.clone()]
                && candidate.kept == 0)
    );
    workspace
        .undo_setup("undo-rename", &renamed_change)
        .unwrap();
    assert_eq!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .ticket_type
            .unwrap()
            .name,
        "Bug"
    );
    workspace.undo_setup("undo-placement", &change).unwrap();
    assert!(
        workspace
            .workspace_fields()
            .unwrap()
            .iter()
            .any(|candidate| candidate.id == field.id && candidate.types.is_empty())
    );
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().fields,
        ticket.fields
    );
}

#[test]
fn typed_tickets_survive_backup_and_keep_their_type_in_exports() {
    let (dir, mut workspace) = work();
    workspace.change_setup("new-type", &named("Bug")).unwrap();
    let ticket = workspace
        .create_ticket_with_patch("Ticket", None, None, patch(Some("Bug")))
        .unwrap();
    let kind = ticket.ticket_type.as_ref().unwrap();
    let export = workspace.export().unwrap();
    assert_eq!(export["tickets"][0]["chosen_type"], kind.id);
    assert_eq!(export["ticket_types"][0]["name"], "Bug");
    assert!(export.get("workflow_undo").is_none());
    assert!(
        workspace
            .ticket_export_markdown(&ticket.reference)
            .unwrap()
            .starts_with("---\ntype: \"Bug\"\n")
    );

    let backup = dir.path().join("backup.zip");
    workspace.backup(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    assert_eq!(
        Workspace::open(restored)
            .unwrap()
            .show_ticket(&ticket.reference)
            .unwrap()
            .ticket_type,
        ticket.ticket_type
    );
}

#[test]
fn type_groups_have_full_counts_and_order_across_pages() {
    use ticketd_core::{TicketOrder, TicketTypeFilter};

    let (_dir, mut workspace) = work();
    let bug = applied(workspace.change_setup("bug", &named("Bug")).unwrap())
        .setup
        .ticket_types[0]
        .id
        .clone();
    let feature = applied(
        workspace
            .change_setup("feature", &named("Feature"))
            .unwrap(),
    )
    .setup
    .ticket_types
    .into_iter()
    .find(|kind| kind.name == "Feature")
    .unwrap()
    .id;
    let oldest_bug = workspace.create_ticket("Printed Bug").unwrap();
    workspace
        .change_ticket(&oldest_bug.reference, patch(Some(&bug)))
        .unwrap();
    let other = workspace.create_ticket("Printed Feature").unwrap();
    workspace
        .change_ticket(&other.reference, patch(Some(&feature)))
        .unwrap();
    let untyped = workspace.create_ticket("Printed labels").unwrap();
    let newest_bug = workspace.create_ticket("Printed Bug again").unwrap();
    workspace
        .change_ticket(&newest_bug.reference, patch(Some(&bug)))
        .unwrap();

    let mut filter = TicketFilter {
        ticket_types: Some(TicketTypeFilter {
            ids: vec![bug.clone(), "deleted".into()],
            include_empty: true,
        }),
        query: "Printed".into(),
        order: TicketOrder::Type,
        limit: 1,
        ..TicketFilter::default()
    };
    let totals = workspace.count_ticket_types(&filter).unwrap();
    assert_eq!(totals.len(), 2);
    assert_eq!(totals[0].ticket_type.as_ref().unwrap().id, bug);
    assert_eq!(totals[0].count, 2);
    assert_eq!(totals[1].ticket_type, None);
    assert_eq!(totals[1].count, 1);
    for expected in [
        newest_bug.reference,
        oldest_bug.reference,
        untyped.reference,
    ] {
        assert_eq!(
            workspace.find_ticket_rows(&filter).unwrap()[0].reference,
            expected
        );
        assert_eq!(
            workspace.find_tickets(&filter).unwrap()[0].reference,
            expected
        );
        filter.offset += 1;
    }
    assert!(workspace.find_ticket_rows(&filter).unwrap().is_empty());
    filter.ticket_types = Some(TicketTypeFilter {
        ids: vec!["deleted".into()],
        include_empty: false,
    });
    assert_eq!(workspace.count_tickets(&filter).unwrap().todo, 4);
}

#[test]
fn type_automation_matches_assignment_and_undo_restores_its_switch_without_a_run() {
    use ticketd_core::{AutomationDefinition, Condition, NotifyTarget, Step, StepAction, Trigger};

    let (_dir, mut workspace) = work();
    let bug = applied(workspace.change_setup("bug", &named("Bug")).unwrap())
        .setup
        .ticket_types[0]
        .id
        .clone();
    let automation = workspace
        .create_automation(AutomationDefinition {
            name: "Watch Bugs".into(),
            trigger: Some(Trigger::TicketTypeChanged {
                to: Some(bug.clone()),
            }),
            conditions: vec![Condition::TicketType {
                any_of: vec![bug.clone()],
            }],
            steps: vec![Step {
                id: "notify".into(),
                action: StepAction::Notify {
                    text: "Bug assigned".into(),
                    opens: NotifyTarget::Ticket,
                    on_failure: None,
                },
            }],
        })
        .unwrap();
    workspace
        .set_automation_enabled(&automation.id, true)
        .unwrap();
    let ticket = workspace.create_ticket("Printed too faintly").unwrap();
    workspace
        .change_ticket(&ticket.reference, patch(Some(&bug)))
        .unwrap();
    workspace
        .change_ticket(&ticket.reference, patch(Some(&bug)))
        .unwrap();
    assert_eq!(workspace.queue_automation_runs().unwrap(), 1);
    assert_eq!(workspace.queue_automation_runs().unwrap(), 0);

    let mut delete = SetupRequest {
        changes: vec![SetupChange::DeleteType { id: bug }],
        basis: None,
        moves: Default::default(),
    };
    let preview = workspace.preview_setup(&delete).unwrap();
    assert_eq!(preview.affected_automations, Some(1));
    delete.basis = Some(preview.basis);
    let removed = applied(workspace.change_setup("delete", &delete).unwrap());
    let paused = workspace.automation(&automation.id).unwrap();
    assert!(!paused.enabled);
    assert_eq!(
        paused.problems[0].message,
        "The ticket type Bug was deleted"
    );
    assert_eq!(workspace.queue_automation_runs().unwrap(), 0);
    workspace.undo_setup("undo", &removed.change).unwrap();
    assert!(workspace.automation(&automation.id).unwrap().enabled);
    assert_eq!(workspace.queue_automation_runs().unwrap(), 0);
}

#[test]
fn an_automation_can_check_and_set_type_without_starting_another_automation() {
    use ticketd_core::{
        AutomationDefinition, Check, NotifyTarget, Step, StepAction, StepChange, Trigger,
    };

    let (_dir, mut workspace) = work();
    let bug = applied(workspace.change_setup("bug", &named("Bug")).unwrap())
        .setup
        .ticket_types[0]
        .id
        .clone();
    let feature = applied(
        workspace
            .change_setup("feature", &named("Feature"))
            .unwrap(),
    )
    .setup
    .ticket_types
    .into_iter()
    .find(|kind| kind.name == "Feature")
    .unwrap()
    .id;
    let watch = workspace
        .create_automation(AutomationDefinition {
            name: "Watch Features".into(),
            trigger: Some(Trigger::TicketTypeChanged {
                to: Some(feature.clone()),
            }),
            conditions: vec![],
            steps: vec![Step {
                id: "notify".into(),
                action: StepAction::Notify {
                    text: "Feature assigned".into(),
                    opens: NotifyTarget::Ticket,
                    on_failure: None,
                },
            }],
        })
        .unwrap();
    let reclassify = workspace
        .create_automation(AutomationDefinition {
            name: "Reclassify Bugs".into(),
            trigger: Some(Trigger::TicketTypeChanged {
                to: Some(bug.clone()),
            }),
            conditions: vec![],
            steps: vec![Step {
                id: "check".into(),
                action: StepAction::If {
                    checks: vec![Check::TicketType {
                        ticket_type: Some(bug.clone()),
                        is: true,
                    }],
                    yes: vec![Step {
                        id: "set".into(),
                        action: StepAction::ChangeTicket {
                            change: Some(StepChange::SetTicketType {
                                ticket_type: feature.clone(),
                            }),
                            on_failure: None,
                        },
                    }],
                    no: vec![],
                },
            }],
        })
        .unwrap();
    workspace.set_automation_enabled(&watch.id, true).unwrap();
    workspace
        .set_automation_enabled(&reclassify.id, true)
        .unwrap();
    let ticket = workspace.create_ticket("Printed too faintly").unwrap();
    workspace
        .change_ticket(&ticket.reference, patch(Some(&bug)))
        .unwrap();
    assert_eq!(workspace.queue_automation_runs().unwrap(), 1);
    let run = workspace.start_automation_runs(1).unwrap().remove(0);
    assert_eq!(run.automation_id, reclassify.id);
    let seen = workspace.workspace_event_head().unwrap();
    workspace.advance_automation_run(&run.id, None).unwrap();
    assert_eq!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .ticket_type
            .unwrap()
            .id,
        feature
    );
    assert!(
        workspace
            .workspace_events_after(seen, 10)
            .unwrap()
            .iter()
            .any(|event| event.kind == WorkspaceEventType::TicketUpdated
                && event.actor == WorkspaceActor::Automation)
    );
    assert_eq!(workspace.queue_automation_runs().unwrap(), 0);
}

#[test]
fn everyday_is_present_and_accepts_a_named_workflow_in_setup() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let everyday = serde_json::to_value(workspace.workflow_setup().unwrap()).unwrap();
    assert_eq!(
        everyday["workflows"][0]["name"], "Everyday",
        "the settings API exposes the Workspace's existing statuses as Everyday",
    );
    let request: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [
            {"kind": "save_workflow", "name": "Bug Fixing"}
        ]
    }))
    .unwrap();
    workspace
        .change_setup("create-bug-fixing", &request)
        .unwrap();
    let setup = serde_json::to_value(workspace.workflow_setup().unwrap()).unwrap();
    assert_eq!(setup["workflows"][1]["name"], "Bug Fixing");
}

const FIXING: &str = "ec63ace3-25e6-444c-8340-d4617bf4ef65";
const BUG_QUEUE: &str = "7b1de497-fd55-47fa-87e8-e29b8f0af48b";
const BUG_FIX: &str = "c337a4d5-b8b1-43fa-8986-9e2d05eca05e";
const BUG_DONE: &str = "f1293f00-94c7-4342-9473-de89ea34bb65";

#[allow(clippy::expect_used)]
fn setup_request(changes: serde_json::Value) -> SetupRequest {
    serde_json::from_value(serde_json::json!({ "changes": changes }))
        .expect("valid workflow setup request in the test")
}

#[allow(clippy::expect_used)]
fn configure_bug_workflow(workspace: &mut Workspace) -> AppliedSetup {
    let request = setup_request(serde_json::json!([
        { "kind": "save_type", "entries": { "name": "Bug" } },
        { "kind": "save_workflow", "id": FIXING, "name": "Bug Fixing" },
        { "kind": "save_step", "workflow": FIXING, "id": BUG_QUEUE,
          "entries": { "name": "Triage", "kind": "Todo", "start": true } },
        { "kind": "save_step", "workflow": FIXING, "id": BUG_FIX,
          "entries": { "name": "Fixing", "kind": "In progress" } },
        { "kind": "save_step", "workflow": FIXING, "id": BUG_DONE,
          "entries": { "name": "Fixed", "kind": "Done" } },
        { "kind": "follow", "ticket_type": "Bug", "workflow": FIXING }
    ]));
    applied(
        workspace
            .change_setup("configure-bugs", &request)
            .expect("configured Bug workflow in the test"),
    )
}

#[test]
fn a_type_can_start_in_a_new_workflow_but_a_project_keeps_its_private_statuses() {
    let (dir, mut workspace) = work();
    let project = workspace
        .create_project("Private", dir.path().to_str().unwrap())
        .unwrap();
    workspace
        .add_project_status(
            &project.id,
            "Private Queue",
            Status::Todo,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
    configure_bug_workflow(&mut workspace);

    let bug = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
        .unwrap();
    assert_eq!(bug.project_status.as_ref().unwrap().id, BUG_QUEUE);
    assert_eq!(bug.place.as_ref().unwrap().workflow.id, FIXING);
    assert_eq!(bug.place.as_ref().unwrap().step.name, "Triage");
    let ordinary = workspace.create_ticket("Ordinary ticket").unwrap();
    assert!(ordinary.place.is_none());
    let private = workspace
        .create_ticket_with_patch("Private bug", Some(&project.id), None, patch(Some("Bug")))
        .unwrap();
    assert!(private.place.is_none());
    assert_ne!(private.project_status.unwrap().id, BUG_QUEUE);

    let reviewed = workspace
        .change_ticket(
            &bug.reference,
            TicketPatch {
                status: Some(Status::InReview),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reviewed.status, Status::InReview);
    assert!(reviewed.project_status.is_none());
    assert_eq!(reviewed.place.unwrap().step.name, "In review");
}

#[test]
fn following_a_workflow_reviews_each_status_and_undoes_the_move() {
    let (_dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let bug = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
        .unwrap();
    let bug = workspace
        .change_ticket(
            &bug.reference,
            TicketPatch {
                project_status: Some("Fixing".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let mut request = setup_request(serde_json::json!([
        { "kind": "follow", "ticket_type": "Bug", "workflow": null }
    ]));
    let SetupAnswer::Review(preview) = workspace.change_setup("preview-follow", &request).unwrap()
    else {
        panic!("changing the Workflow of a type with tickets requires review");
    };
    assert_eq!(preview.affected_tickets, 1);
    assert_eq!(preview.mappings[0].source.id, BUG_FIX);
    assert_eq!(
        workspace
            .show_ticket(&bug.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .id,
        BUG_FIX
    );
    request.basis = Some(preview.basis);
    let change = applied(workspace.change_setup("apply-follow", &request).unwrap());
    let changed = workspace.show_ticket(&bug.reference).unwrap();
    assert!(changed.place.is_none());
    assert_eq!(changed.status, Status::InProgress);
    let undone = workspace.undo_setup("undo-follow", &change.change).unwrap();
    assert_eq!(undone.restored_tickets, 1);
    assert_eq!(
        workspace
            .show_ticket(&bug.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .id,
        BUG_FIX
    );
}

#[test]
fn a_reviewed_type_move_asks_once_and_guarded_undo_keeps_a_later_status() {
    use ticketd_core::{ReviewedTicketsAnswer, ReviewedTicketsRequest, TicketDestination};

    let (_dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let statuses = workspace
        .add_workspace_status(
            "Investigating",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
    let investigating = statuses
        .statuses
        .iter()
        .find(|status| status.name == "Investigating")
        .unwrap()
        .id
        .clone()
        .unwrap();
    let mut references = Vec::new();
    for title in ["Broken link", "Wrong date"] {
        let ticket = workspace.create_ticket(title).unwrap();
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    project_status: Some(investigating.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        references.push(ticket.reference);
    }
    let mut request = ReviewedTicketsRequest {
        tickets: references.clone(),
        to: TicketDestination::Type(Some("Bug".into())),
        basis: None,
        moves: Default::default(),
    };
    let ReviewedTicketsAnswer::Asks {
        basis, mappings, ..
    } = workspace
        .reviewed_change_tickets("ask-type", &request)
        .unwrap()
    else {
        panic!("different status names require a choice");
    };
    assert_eq!(mappings.len(), 1);
    assert_eq!(mappings[0].count, 2);
    assert_eq!(mappings[0].suggested.id, BUG_FIX);
    assert!(
        workspace
            .show_ticket(&references[0])
            .unwrap()
            .ticket_type
            .is_none()
    );
    request.basis = Some(basis);
    let ReviewedTicketsAnswer::Applied(applied) = workspace
        .reviewed_change_tickets("apply-type", &request)
        .unwrap()
    else {
        panic!("confirmed review should move both tickets");
    };
    assert!(
        applied
            .tickets
            .iter()
            .all(|ticket| ticket.project_status.as_ref().unwrap().id == BUG_FIX)
    );
    workspace
        .change_ticket(
            &references[0],
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let undone = workspace
        .undo_change_tickets("undo-type", &applied.change)
        .unwrap();
    assert_eq!(undone.skipped_tickets, [references[0].clone()]);
    assert_eq!(
        undone.tickets[0].project_status.as_ref().unwrap().id,
        investigating
    );
}

#[test]
fn deletion_protects_everyday_and_the_last_done_and_moves_trashed_tickets() {
    let (_dir, mut workspace) = work();
    let setup = configure_bug_workflow(&mut workspace);
    let everyday = setup
        .setup
        .workflows
        .iter()
        .find(|workflow| workflow.name == "Everyday")
        .unwrap();
    let protected =
        setup_request(serde_json::json!([{ "kind": "delete_workflow", "id": everyday.id }]));
    assert!(workspace.preview_setup(&protected).is_err());
    let last_done = setup_request(serde_json::json!([{ "kind": "delete_step", "id": BUG_DONE }]));
    assert!(workspace.preview_setup(&last_done).is_err());

    let bug = workspace
        .create_ticket_with_patch("Deleted ticket", None, None, patch(Some("Bug")))
        .unwrap();
    workspace.set_trashed(&bug.reference, true, None).unwrap();
    let mut delete =
        setup_request(serde_json::json!([{ "kind": "delete_workflow", "id": FIXING }]));
    let preview = workspace.preview_setup(&delete).unwrap();
    assert_eq!(preview.affected_tickets, 1);
    assert_eq!(preview.mappings[0].count, 1);
    delete.basis = Some(preview.basis);
    let change = applied(
        workspace
            .change_setup("delete-bug-workflow", &delete)
            .unwrap(),
    );
    assert!(
        workspace
            .show_ticket(&bug.reference)
            .unwrap()
            .place
            .is_none()
    );
    let undone = workspace
        .undo_setup("undo-bug-workflow", &change.change)
        .unwrap();
    assert_eq!(undone.restored_tickets, 1);
    assert_eq!(
        workspace
            .show_ticket(&bug.reference)
            .unwrap()
            .place
            .unwrap()
            .workflow
            .id,
        FIXING
    );
}

#[test]
fn moving_2500_tickets_rolls_back_on_a_late_failure_and_succeeds_as_one_setup_change() {
    let (dir, mut workspace) = work();
    let applied_setup = configure_bug_workflow(&mut workspace);
    let type_id = &applied_setup.setup.ticket_types[0].id;
    let raw = Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    raw.execute(
        "WITH RECURSIVE series(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM series WHERE n < 10000)
         INSERT INTO tickets (id, reference, title, status, chosen_type, type_id, project_status_id)
         SELECT printf('fixture-%05d', n), printf('T-ZZ%d', n), 'Workflow fixture', 'In progress',
            CASE WHEN n <= 2500 THEN ?1 END,
            CASE WHEN n <= 2500 THEN ?1 END,
            CASE WHEN n <= 2500 THEN ?2 END
         FROM series",
        [type_id, &BUG_FIX.to_owned()],
    ).unwrap();
    let page = workspace
        .find_ticket_rows(&TicketFilter {
            project_statuses: vec![BUG_FIX.into()],
            limit: 50,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.len(), 50);
    assert!(
        page.iter()
            .all(|ticket| ticket.project_status.as_ref().unwrap().id == BUG_FIX)
    );

    let mut request = setup_request(serde_json::json!([
        { "kind": "follow", "ticket_type": "Bug", "workflow": null }
    ]));
    let preview = workspace.preview_setup(&request).unwrap();
    assert_eq!(preview.affected_tickets, 2500);
    assert_eq!(preview.mappings.len(), 1);
    request.basis = Some(preview.basis);
    raw.execute_batch(
        "CREATE TRIGGER fixture_fail_last_move BEFORE UPDATE OF project_status_id ON tickets
         WHEN OLD.reference = 'T-ZZ2500' AND OLD.project_status_id IS NOT NEW.project_status_id
         BEGIN SELECT RAISE(ABORT, 'fixture failure during a setup change'); END;",
    )
    .unwrap();
    assert!(workspace.change_setup("many-moves-fail", &request).is_err());
    assert_eq!(
        workspace.workflow_counts(None).unwrap().steps[BUG_FIX],
        2500
    );
    assert_eq!(
        workspace.ticket_type("Bug").unwrap().workflow_id.as_deref(),
        Some(FIXING)
    );

    raw.execute_batch("DROP TRIGGER fixture_fail_last_move")
        .unwrap();
    let changed = applied(workspace.change_setup("many-moves", &request).unwrap());
    assert_eq!(changed.affected_tickets, 2500);
    assert!(
        !workspace
            .workflow_counts(None)
            .unwrap()
            .steps
            .contains_key(BUG_FIX)
    );
    let undone = workspace
        .undo_setup("undo-many-moves", &changed.change)
        .unwrap();
    assert_eq!(undone.restored_tickets, 2500);
    assert_eq!(
        workspace.workflow_counts(None).unwrap().steps[BUG_FIX],
        2500
    );
}

#[test]
fn one_project_copy_preserves_the_step_and_is_independent_of_workspace_edits() {
    let (dir, mut workspace) = work();
    let studio = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap();
    configure_bug_workflow(&mut workspace);
    let studio_bug = workspace
        .create_ticket_with_patch("Studio bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    let workspace_bug = workspace
        .create_ticket_with_patch("Workspace bug", None, None, patch(Some("Bug")))
        .unwrap();

    let everyday_only = TicketFilter {
        workspace_status_scope: true,
        ..Default::default()
    };
    assert!(
        workspace
            .find_ticket_rows(&everyday_only)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace
            .count_board_with_layout(&everyday_only)
            .unwrap()
            .counts
            .total(),
        0
    );

    let copy = setup_request(serde_json::json!([
        { "kind": "copy_project_workflow", "project": studio.id, "workflow": FIXING }
    ]));
    let applied = applied(workspace.change_setup("copy-studio", &copy).unwrap());
    assert_eq!(applied.affected_tickets, 0);
    let local = applied
        .setup
        .workflows
        .iter()
        .find(|workflow| workflow.project_id.as_deref() == Some(&studio.id))
        .unwrap();
    let ticket = workspace.show_ticket(&studio_bug.reference).unwrap();
    let place = ticket.place.unwrap();
    assert_eq!(place.workflow.id, local.id);
    assert_eq!(place.step.name, "Triage");
    assert_ne!(place.step.id, BUG_QUEUE);

    let rename = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": BUG_QUEUE,
          "entries": { "name": "Intake" } }
    ]));
    workspace.change_setup("rename-workspace", &rename).unwrap();
    assert_eq!(
        workspace
            .show_ticket(&studio_bug.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .name,
        "Triage"
    );
    assert_eq!(
        workspace
            .show_ticket(&workspace_bug.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .name,
        "Intake"
    );
    let added = workspace
        .create_ticket_with_patch("After the copy", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    let draft = workspace
        .change_ticket(
            &studio_bug.reference,
            TicketPatch {
                project_status: Some("Fixing".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_ne!(draft.place.unwrap().step.id, BUG_FIX);
    let undo = workspace
        .undo_setup("undo-studio-copy", &applied.change)
        .unwrap();
    assert_eq!(undo.skipped_tickets, vec![studio_bug.reference.clone()]);
    assert_eq!(
        workspace
            .show_ticket(&studio_bug.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .id,
        BUG_FIX
    );
    assert_eq!(
        workspace
            .show_ticket(&added.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .id,
        BUG_QUEUE
    );
}

#[test]
fn project_override_previews_trashed_tickets_and_undo_skips_a_later_move() {
    let (dir, mut workspace) = work();
    let studio = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap();
    configure_bug_workflow(&mut workspace);
    let first = workspace
        .create_ticket_with_patch("First bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    let second = workspace
        .create_ticket_with_patch("Second bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    workspace
        .set_trashed(&second.reference, true, None)
        .unwrap();
    let outside = workspace
        .create_ticket_with_patch("Outside", None, None, patch(Some("Bug")))
        .unwrap();
    let everyday = "00000000-0000-4000-8000-000000000001";
    let mut request = setup_request(serde_json::json!([
        { "kind": "follow_in_project", "project": studio.id, "ticket_type": "Bug",
          "choice": { "kind": "workflow", "id": everyday } }
    ]));
    let preview = workspace.preview_setup(&request).unwrap();
    assert_eq!(preview.affected_tickets, 2);
    assert_eq!(preview.mappings[0].count, 2);
    request.basis = Some(preview.basis);
    let late = workspace
        .create_ticket_with_patch("Late bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    let SetupAnswer::Review(preview) = workspace.change_setup("stale-override", &request).unwrap()
    else {
        panic!("the review must include newly affected tickets");
    };
    assert_eq!(preview.affected_tickets, 3);
    request.basis = Some(preview.basis);
    let written = applied(
        workspace
            .change_setup("confirm-override", &request)
            .unwrap(),
    );
    let export = workspace.export().unwrap();
    assert_eq!(export["format_version"], 3);
    let overrides: serde_json::Value =
        serde_json::from_str(export["ticket_types"][0]["projects"].as_str().unwrap()).unwrap();
    assert_eq!(overrides[&studio.id], everyday);
    assert!(export.get("project_workflow_copy_bases").is_none());
    let backup = dir.path().join("with-project-override.zip");
    workspace.backup(&backup).unwrap();
    let restored = dir.path().join("override-restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(restored).unwrap();
    assert!(
        restored
            .show_ticket(&first.reference)
            .unwrap()
            .place
            .is_none()
    );
    assert_eq!(
        restored.workflow_setup().unwrap().follows,
        written.setup.follows
    );
    assert!(
        workspace
            .show_ticket(&first.reference)
            .unwrap()
            .place
            .is_none()
    );
    assert_eq!(
        workspace
            .show_ticket(&outside.reference)
            .unwrap()
            .place
            .unwrap()
            .workflow
            .id,
        FIXING
    );
    workspace
        .change_ticket(
            &first.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let undone = workspace
        .undo_setup("undo-override", &written.change)
        .unwrap();
    assert_eq!(undone.skipped_tickets, vec![first.reference]);
    assert_eq!(
        workspace
            .show_ticket(&late.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .id,
        BUG_QUEUE
    );
}

#[test]
fn new_source_choice_with_types_is_untyped_only_unless_a_type_follows_own() {
    let (dir, mut workspace) = work();
    let studio = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap();
    configure_bug_workflow(&mut workspace);
    let source = ticketd_core::ProjectStatusSource::BuiltIn;
    let preview = workspace
        .preview_project_status_source(&studio.id, source)
        .unwrap();
    workspace
        .change_project_status_source(&studio.id, source, &preview)
        .unwrap();
    let shared = workspace
        .create_ticket_with_patch("Shared bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    assert_eq!(shared.place.unwrap().workflow.id, FIXING);
    let untyped = workspace
        .create_ticket_in_project("Untyped", Some(&studio.id))
        .unwrap();
    assert!(untyped.project_status.is_none());
    let request = setup_request(serde_json::json!([
        { "kind": "follow_in_project", "project": studio.id, "ticket_type": "Bug",
          "choice": { "kind": "own" } }
    ]));
    let mut request = request;
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    applied(workspace.change_setup("use-own", &request).unwrap());
    assert!(
        workspace
            .show_ticket(&shared.reference)
            .unwrap()
            .place
            .is_none()
    );
}

#[test]
fn offline_project_copies_share_an_ancestor_in_both_sync_orders() {
    use crate::support::sync_desks::Devices;

    for order in [[0, 1], [1, 0]] {
        let mut peers = Devices::new(&["Studio", "Road"]);
        let checkout = tempfile::tempdir().unwrap();
        let studio = peers.workspaces[0]
            .create_project("Studio", checkout.path().to_str().unwrap())
            .unwrap();
        configure_bug_workflow(&mut peers.workspaces[0]);
        let ticket = peers.workspaces[0]
            .create_ticket_with_patch("Studio bug", Some(&studio.id), None, patch(Some("Bug")))
            .unwrap();
        peers.sync(0);
        peers.sync(1);
        for (peer, step, name) in [(0, BUG_QUEUE, "Studio inbox"), (1, BUG_FIX, "Repairing")] {
            let request = setup_request(serde_json::json!([
                { "kind": "copy_project_workflow", "project": studio.id, "workflow": FIXING,
                  "edits": [{ "kind": "save_step", "id": step, "entries": { "name": name } }] }
            ]));
            let result = applied(
                peers.workspaces[peer]
                    .change_setup("local-copy", &request)
                    .unwrap(),
            );
            assert_eq!(result.affected_tickets, 0);
        }
        for _ in 0..3 {
            for peer in order {
                assert_eq!(peers.sync(peer).conflicts, 0);
            }
        }
        let mut copy_ids = Vec::new();
        for peer in order {
            let setup = peers.workspaces[peer].workflow_setup().unwrap();
            let copies = setup
                .workflows
                .iter()
                .filter(|workflow| workflow.project_id.as_deref() == Some(&studio.id))
                .collect::<Vec<_>>();
            assert_eq!(copies.len(), 1);
            let copy = copies[0];
            copy_ids.push(copy.id.clone());
            let names = copy
                .steps
                .iter()
                .map(|step| step.name.as_str())
                .collect::<Vec<_>>();
            assert_eq!(names, ["Studio inbox", "Repairing", "Fixed"]);
            let placed = peers.workspaces[peer]
                .show_ticket(&ticket.reference)
                .unwrap()
                .place
                .unwrap();
            assert_eq!(placed.step.name, "Studio inbox");
            assert_eq!(peers.sync(peer).uploaded, 0);
        }
        assert_eq!(copy_ids[0], copy_ids[1]);
    }
}

#[test]
fn overrides_merge_per_project_and_the_new_policy_is_format_25() {
    use crate::support::sync_desks::Devices;
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind};

    let mut peers = Devices::new(&["Studio", "Road", "Home"]);
    let checkout = tempfile::tempdir().unwrap();
    let studio = peers.workspaces[0]
        .create_project("Studio", checkout.path().to_str().unwrap())
        .unwrap();
    let road_path = checkout.path().join("road");
    std::fs::create_dir(&road_path).unwrap();
    let road = peers.workspaces[0]
        .create_project("Road", road_path.to_str().unwrap())
        .unwrap();
    configure_bug_workflow(&mut peers.workspaces[0]);
    let source = ticketd_core::ProjectStatusSource::BuiltIn;
    for project in [&studio, &road] {
        let preview = peers.workspaces[0]
            .preview_project_status_source(&project.id, source)
            .unwrap();
        peers.workspaces[0]
            .change_project_status_source(&project.id, source, &preview)
            .unwrap();
    }
    peers.sync(0);
    peers.sync(1);
    peers.sync(2);
    for (peer, project) in [(0, &studio), (1, &road)] {
        let request = setup_request(serde_json::json!([
            { "kind": "follow_in_project", "project": project.id, "ticket_type": "Bug",
              "choice": { "kind": "own" } }
        ]));
        applied(
            peers.workspaces[peer]
                .change_setup("local-override", &request)
                .unwrap(),
        );
    }
    for peer in [0, 1, 2, 0, 1] {
        assert_eq!(peers.sync(peer).conflicts, 0);
    }
    let bug = peers.workspaces[2].ticket_type("Bug").unwrap();
    let type_file = peers
        .desks
        .file(&RemoteKey::new(RemoteKind::TicketType, &bug.id));
    let type_text = std::str::from_utf8(&type_file.1).unwrap();
    for project in [&studio, &road] {
        assert!(type_text.contains(&format!("in_{}: \"own\"", project.id)));
        let project_file = peers
            .desks
            .file(&RemoteKey::new(RemoteKind::Project, &project.id));
        let project_text = std::str::from_utf8(&project_file.1).unwrap();
        assert!(project_text.contains("\nformat: 25\n"));
        assert!(project_text.contains("\ntyped_tickets: \"types\"\n"));
        let ticket = peers.workspaces[2]
            .create_ticket_with_patch("Local bug", Some(&project.id), None, patch(Some("Bug")))
            .unwrap();
        assert!(ticket.place.is_none());
    }
    let elsewhere = peers.workspaces[2]
        .create_ticket_with_patch("Workspace bug", None, None, patch(Some("Bug")))
        .unwrap();
    assert_eq!(elsewhere.place.unwrap().workflow.id, FIXING);
}

#[test]
fn converting_type_tags_is_reviewed_and_undo_keeps_later_ticket_text() {
    let (_dir, mut workspace) = work();
    let ticket = workspace.create_ticket("A printer stops").unwrap();
    let group = workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let scope = ticketd_core::TicketTagMove {
        destination: ticketd_core::TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: [
                ticketd_core::TagCollection::Tickets,
                ticketd_core::TagCollection::Documents,
                ticketd_core::TagCollection::Files,
            ]
            .into_iter()
            .collect(),
        },
        tags: Vec::new(),
    };
    let scope_preview = workspace.preview_ticket_tag_move(&scope).unwrap();
    workspace
        .write(
            Some("share-group-scope"),
            WriteRequest::ApplyTicketTagMove {
                change: scope,
                basis: scope_preview.basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    let tag = workspace
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "bug")
        .unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let document = workspace.create_document(Some("Test cases"), "").unwrap();
    workspace
        .set_document_tag(&document.id, "bug", true)
        .unwrap();
    let file = workspace
        .import_attachment_bytes("test-file", "cases.txt", b"cases", |_, _| true)
        .unwrap();
    workspace.set_attachment_tag(&file.id, "bug", true).unwrap();

    let mut request: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{"kind":"take_tags","choices":[{
            "tag_id":tag.id,
            "decision":{"kind":"new_type","name":"Bug"}
        }]}],
        "basis":null
    }))
    .unwrap();
    let preview = workspace.preview_setup(&request).unwrap();
    let SetupAnswer::Review(_) = workspace.change_setup("needs-review", &request).unwrap() else {
        panic!("conversion must be reviewed");
    };
    request.basis = Some(preview.basis);
    let before = workspace.workspace_event_head().unwrap();
    let conversion = applied(workspace.change_setup("convert", &request).unwrap());
    assert_eq!(
        workspace.change_setup("convert", &request).unwrap(),
        SetupAnswer::Applied(conversion.clone())
    );
    let converted = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(converted.status, ticket.status);
    assert_eq!(converted.ticket_type.unwrap().id, tag.id);
    assert!(!converted.tags.iter().any(|tag| tag == "bug"));
    assert!(
        workspace
            .workspace_events_after(before, 20)
            .unwrap()
            .is_empty()
    );
    assert_eq!(workspace.restore_points().unwrap().points.len(), 1);
    assert_eq!(workspace.document_tags(&document.id).unwrap(), ["bug"]);
    assert_eq!(workspace.attachment_tags(&file.id).unwrap(), ["bug"]);

    let selection = workspace.create_ticket("Chosen by an old picker").unwrap();
    let chosen = workspace
        .set_ticket_tag_group_value(&selection.reference, &group.id, None, Some(&tag.id))
        .unwrap();
    assert_eq!(chosen.ticket_type.unwrap().id, tag.id);
    let cleared = workspace
        .set_ticket_tag_group_value(&selection.reference, &group.id, Some(&tag.id), None)
        .unwrap();
    assert!(cleared.ticket_type.is_none());

    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some("Still blocked when offline.".into()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    workspace
        .undo_setup("undo-convert", &conversion.change)
        .unwrap();
    let undone = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(undone.body, "Still blocked when offline.");
    assert!(undone.ticket_type.is_none());
    assert!(undone.tags.iter().any(|tag| tag == "bug"));
    assert_eq!(workspace.document_tags(&document.id).unwrap(), ["bug"]);
    assert_eq!(workspace.attachment_tags(&file.id).unwrap(), ["bug"]);
}

#[test]
fn conversion_needs_a_restore_point_before_the_first_setup_write() {
    let (_dir, mut workspace) = work();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let ticket = workspace.create_ticket("Unreadable drive").unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut request: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{"kind":"take_tags","choices":[{
            "tag_id":tag.id,
            "decision":{"kind":"new_type","name":"Bug"}
        }]}],
        "basis":null
    }))
    .unwrap();
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    std::fs::write(workspace.restore_points_folder().unwrap(), "blocked").unwrap();
    assert!(workspace.change_setup("failed-convert", &request).is_err());
    assert!(workspace.workflow_setup().unwrap().ticket_types.is_empty());
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().tags,
        ["bug"]
    );
}

#[test]
fn conversion_undo_refuses_to_invalidate_a_later_explicit_use_of_a_new_type() {
    let (_dir, mut workspace) = work();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let original = workspace.create_ticket("Original bug").unwrap();
    let later = workspace.create_ticket("Additional bug").unwrap();
    workspace.add_tag(&original.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut request: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{"kind":"take_tags","choices":[{
            "tag_id":tag.id,
            "decision":{"kind":"new_type","name":"Bug"}
        }]}],
        "basis":null
    }))
    .unwrap();
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    let conversion = applied(workspace.change_setup("take-bug", &request).unwrap());
    workspace
        .change_ticket(&later.reference, patch(Some(&tag.id)))
        .unwrap();
    let error = workspace
        .undo_setup("undo-used", &conversion.change)
        .unwrap_err();
    assert!(error.to_string().contains("Bug"));
    for ticket in [original, later] {
        let current = workspace.show_ticket(&ticket.reference).unwrap();
        assert_eq!(current.ticket_type.unwrap().id, tag.id);
        assert!(current.tags.is_empty());
    }
}

#[test]
fn conversion_projects_a_named_workflow_and_writes_only_an_explicit_reviewed_step() {
    use ticketd_core::sync::RecordKind;

    for explicit in [false, true] {
        let (_dir, mut workspace) = work();
        configure_bug_workflow(&mut workspace);
        workspace
            .add_workspace_status(
                "Repair Queue",
                Status::InProgress,
                TicketTagColor::Teal,
                None,
            )
            .unwrap();
        workspace.create_ticket("Untyped invoice").unwrap();
        let ticket = workspace.create_ticket("Recut sleeve").unwrap();
        let original = workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    project_status: Some("Repair Queue".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .create_ticket_tag_group("Type", &["defect".into()])
            .unwrap();
        workspace.add_tag(&ticket.reference, "defect").unwrap();
        let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
        let bug = workspace.ticket_type("Bug").unwrap();
        let mut request = setup_request(serde_json::json!([
            {"kind":"take_tags","choices":[{
                "tag_id":tag.id, "decision":{"kind":"existing_type","type_id":bug.id}
            }]}
        ]));
        for dirty in workspace.dirty_records().unwrap() {
            assert!(workspace.clear_dirty(&dirty).unwrap());
        }
        let preview = workspace.preview_setup(&request).unwrap();
        assert_eq!(preview.mappings.len(), 1);
        assert_eq!(preview.mappings[0].suggested.id, BUG_FIX);
        assert_eq!(preview.mappings[0].source.name, "Repair Queue");
        if explicit {
            request
                .moves
                .insert(preview.mappings[0].key.clone(), BUG_DONE.into());
        }
        request.basis = Some(preview.basis);
        let conversion = applied(
            workspace
                .change_setup("convert-to-workflow", &request)
                .unwrap(),
        );
        let converted = workspace.show_ticket(&ticket.reference).unwrap();
        assert_eq!(
            converted.place.unwrap().step.id,
            if explicit { BUG_DONE } else { BUG_FIX }
        );
        assert_eq!(
            workspace
                .dirty_records()
                .unwrap()
                .iter()
                .any(|dirty| dirty.kind == RecordKind::Ticket),
            explicit
        );
        let expected = if explicit { BUG_DONE } else { BUG_FIX };
        let type_group = tag.group_id.clone().unwrap();
        for filter in [
            TicketFilter {
                ticket_types: Some(ticketd_core::TicketTypeFilter {
                    ids: vec![bug.id.clone()],
                    include_empty: false,
                }),
                ..Default::default()
            },
            TicketFilter {
                tags: vec!["defect".into()],
                ..Default::default()
            },
            TicketFilter {
                tag_ids: vec![tag.id.clone()],
                ..Default::default()
            },
            TicketFilter {
                tag_groups: vec![ticketd_core::TicketTagGroupFilter {
                    group_id: type_group,
                    tag_ids: vec![tag.id.clone()],
                    include_empty: false,
                }],
                ..Default::default()
            },
        ] {
            let board = workspace.count_board_with_layout(&filter).unwrap();
            assert_eq!(board.layout.scope, ticketd_core::BoardStatusScope::Workflow);
            assert_eq!(board.counts.total(), 1);
            assert_eq!(board.project_statuses.get(expected), Some(&1));
            let page = workspace.find_ticket_row_page(&filter).unwrap();
            assert_eq!(page.rows.len(), 1);
            assert_eq!(page.rows[0].reference, ticket.reference);
        }
        let undone = workspace
            .undo_setup("undo-workflow-conversion", &conversion.change)
            .unwrap();
        assert!(undone.skipped_tickets.is_empty());
        let restored = workspace.show_ticket(&ticket.reference).unwrap();
        assert_eq!(restored.status, original.status);
        assert_eq!(restored.project_status, original.project_status);
        assert!(restored.ticket_type.is_none());
        assert_eq!(restored.tags, ["defect"]);
    }
}

#[test]
fn a_failure_during_projection_rolls_back_definitions_and_every_ticket() {
    let (dir, mut workspace) = work();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let first = workspace.create_ticket("First").unwrap();
    let second = workspace.create_ticket("Second").unwrap();
    for ticket in [&first, &second] {
        workspace.add_tag(&ticket.reference, "bug").unwrap();
    }
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut request = setup_request(serde_json::json!([
        {"kind":"take_tags","choices":[{
            "tag_id":tag.id, "decision":{"kind":"new_type","name":"Bug"}
        }]}
    ]));
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    let raw = Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    let last = [&first.id, &second.id].into_iter().max().unwrap();
    raw.execute_batch(&format!(
        "CREATE TRIGGER fixture_reject_last_alias BEFORE UPDATE OF type_tag ON tickets
         WHEN NEW.id = '{last}' AND NEW.type_tag IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'interrupted conversion'); END;"
    ))
    .unwrap();
    let dirty = workspace.dirty_records().unwrap();
    let head = workspace.workspace_event_head().unwrap();
    let error = workspace
        .change_setup("interrupted-conversion", &request)
        .unwrap_err();
    assert!(
        error.to_string().contains("interrupted conversion"),
        "{error}"
    );
    assert!(workspace.workflow_setup().unwrap().ticket_types.is_empty());
    for ticket in [first, second] {
        let current = workspace.show_ticket(&ticket.reference).unwrap();
        assert!(current.ticket_type.is_none());
        assert_eq!(current.tags, ["bug"]);
    }
    assert_eq!(workspace.dirty_records().unwrap(), dirty);
    assert_eq!(workspace.workspace_event_head().unwrap(), head);
}

#[test]
fn turning_a_type_back_restores_legacy_tags_and_rewrites_only_explicit_assignments() {
    use ticketd_core::sync::RecordKind;

    let (_dir, mut workspace) = work();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let old = workspace.create_ticket("Original bug").unwrap();
    let new = workspace.create_ticket("New bug").unwrap();
    workspace.add_tag(&old.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut request = setup_request(serde_json::json!([
        {"kind":"take_tags","choices":[{
            "tag_id":tag.id, "decision":{"kind":"new_type","name":"Bug"}
        }]}
    ]));
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    workspace
        .change_setup("convert-before-return", &request)
        .unwrap();
    workspace
        .change_ticket(&new.reference, patch(Some(&tag.id)))
        .unwrap();
    for dirty in workspace.dirty_records().unwrap() {
        assert!(workspace.clear_dirty(&dirty).unwrap());
    }

    let mut turn_back = setup_request(serde_json::json!([
        {"kind":"turn_type_back_into_tag","id":tag.id}
    ]));
    turn_back.basis = Some(workspace.preview_setup(&turn_back).unwrap().basis);
    let returned = applied(workspace.change_setup("return-to-tag", &turn_back).unwrap());
    for ticket in [&old, &new] {
        let current = workspace.show_ticket(&ticket.reference).unwrap();
        assert!(current.ticket_type.is_none());
        assert_eq!(current.tags, ["bug"]);
    }
    let tickets = workspace
        .dirty_records()
        .unwrap()
        .into_iter()
        .filter(|dirty| dirty.kind == RecordKind::Ticket)
        .map(|dirty| dirty.id)
        .collect::<Vec<_>>();
    assert_eq!(tickets.as_slice(), std::slice::from_ref(&new.id));

    workspace
        .undo_setup("undo-return", &returned.change)
        .unwrap();
    let original_file = workspace
        .export_sync_record(ticketd_core::SyncKind::Ticket, &old.id)
        .unwrap();
    let explicit_file = workspace
        .export_sync_record(ticketd_core::SyncKind::Ticket, &new.id)
        .unwrap();
    assert!(!original_file.fields.contains_key("type"));
    assert_eq!(
        explicit_file.fields.get("type"),
        Some(&ticketd_core::SyncValue::Text(tag.id.clone()))
    );

    for ticket in [old, new] {
        let current = workspace.show_ticket(&ticket.reference).unwrap();
        assert_eq!(current.ticket_type.unwrap().id, tag.id);
        assert!(current.tags.is_empty());
    }
}

#[test]
fn a_legacy_tag_automation_watches_the_type_after_conversion() {
    use ticketd_core::{AutomationDefinition, Condition, NotifyTarget, Step, StepAction, Trigger};

    let (_dir, mut workspace) = work();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let old = workspace.create_ticket("Earlier bug").unwrap();
    workspace.add_tag(&old.reference, "bug").unwrap();
    let automation = workspace
        .create_automation(AutomationDefinition {
            name: "Report bugs".into(),
            trigger: Some(Trigger::TagAdded { tag: "bug".into() }),
            conditions: vec![Condition::Tag {
                tag: "bug".into(),
                has: true,
            }],
            steps: vec![Step {
                id: "notify".into(),
                action: StepAction::Notify {
                    text: "Bug assigned".into(),
                    opens: NotifyTarget::Ticket,
                    on_failure: None,
                },
            }],
        })
        .unwrap();
    workspace
        .set_automation_enabled(&automation.id, true)
        .unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut request = setup_request(serde_json::json!([
        {"kind":"take_tags","choices":[{
            "tag_id":tag.id, "decision":{"kind":"new_type","name":"Bug"}
        }]}
    ]));
    let preview = workspace.preview_setup(&request).unwrap();
    assert_eq!(
        preview.tag_conversion.as_ref().unwrap().tags[0].automation_count,
        1
    );
    request.basis = Some(preview.basis);
    workspace
        .change_setup("convert-for-automation", &request)
        .unwrap();
    assert_eq!(workspace.queue_automation_runs().unwrap(), 0);
    let recent = workspace.create_ticket("Recent bug").unwrap();
    workspace
        .change_ticket(&recent.reference, patch(Some(&tag.id)))
        .unwrap();
    assert_eq!(workspace.queue_automation_runs().unwrap(), 1);
    assert!(
        workspace
            .show_ticket(&recent.reference)
            .unwrap()
            .tags
            .is_empty()
    );
}

#[test]
fn a_board_uses_its_project_plan_and_types_to_choose_columns() {
    use ticketd_core::{BoardStatusScope, TicketTypeFilter};

    let (dir, mut workspace) = work();
    let bug_type = configure_bug_workflow(&mut workspace).setup.ticket_types[0]
        .id
        .clone();
    let project = workspace
        .create_project("Press", dir.path().to_str().unwrap())
        .unwrap();
    let plan = workspace.create_plan("Release").unwrap();
    workspace
        .add_workspace_status("Triage", Status::Todo, TicketTagColor::Teal, None)
        .unwrap();
    let bug = workspace
        .create_ticket_with_patch(
            "Broken link",
            Some(&project.id),
            Some(&plan.id),
            patch(Some(&bug_type)),
        )
        .unwrap();
    let untyped = workspace
        .create_ticket_with_patch(
            "Launch notes",
            Some(&project.id),
            Some(&plan.id),
            TicketPatch {
                project_status: Some("Triage".into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace.add_tag(&bug.reference, "web").unwrap();

    let filter = TicketFilter {
        project: Some(project.id.clone()),
        plan: Some(plan.id),
        query: "Broken link".into(),
        tags: vec!["web".into()],
        status: Some(Status::Todo),
        limit: 1,
        ..Default::default()
    };
    let summary = workspace.count_board_with_layout(&filter).unwrap();
    assert_eq!(summary.layout.scope, BoardStatusScope::Kinds);
    assert_eq!(summary.counts.todo, 1);

    let bugs = TicketFilter {
        ticket_types: Some(TicketTypeFilter {
            ids: vec![bug_type],
            include_empty: false,
        }),
        query: "Missing".into(),
        ..filter
    };
    let summary = workspace.count_board_with_layout(&bugs).unwrap();
    assert_eq!(
        summary
            .layout
            .columns
            .iter()
            .map(|column| column.id.as_str())
            .collect::<Vec<_>>(),
        [BUG_QUEUE, BUG_FIX, BUG_DONE]
    );
    assert_eq!(summary.counts.todo, 0);

    let mut triage = TicketFilter {
        project: Some(project.id),
        ..Default::default()
    };
    workspace.filter_status(&mut triage, "Triage").unwrap();
    let rows = workspace.find_ticket_rows(&triage).unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row.reference.as_str())
            .collect::<Vec<_>>(),
        [untyped.reference.as_str(), bug.reference.as_str()]
    );
}

#[test]
fn bug_groups_page_in_workflow_order_and_kind_moves_use_bug_defaults() {
    use ticketd_core::{TicketOrder, TicketTypeFilter};

    let (_dir, mut workspace) = work();
    let bug = configure_bug_workflow(&mut workspace).setup.ticket_types[0]
        .id
        .clone();
    let closed = workspace
        .create_ticket_with_patch("Closed issue", None, None, patch(Some(&bug)))
        .unwrap();
    let fix = workspace
        .create_ticket_with_patch("Issue being fixed", None, None, patch(Some(&bug)))
        .unwrap();
    let triage = workspace
        .create_ticket_with_patch("Untriaged issue", None, None, patch(Some(&bug)))
        .unwrap();
    for (ticket, kind, step) in [
        (&closed, Status::Done, BUG_DONE),
        (&fix, Status::InProgress, BUG_FIX),
    ] {
        let moved = workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(kind),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(moved.project_status.unwrap().id, step);
    }
    let mut filter = TicketFilter {
        order: TicketOrder::Workflow,
        limit: 1,
        ticket_types: Some(TicketTypeFilter {
            ids: vec![bug],
            include_empty: false,
        }),
        ..Default::default()
    };
    for (ticket, step) in [(&triage, BUG_QUEUE), (&fix, BUG_FIX), (&closed, BUG_DONE)] {
        let page = workspace.find_ticket_row_page(&filter).unwrap();
        assert_eq!(page.rows[0].reference, ticket.reference);
        assert_eq!(page.rows[0].project_status.as_ref().unwrap().id, step);
        filter.offset += 1;
    }
    assert!(
        workspace
            .find_ticket_row_page(&filter)
            .unwrap()
            .rows
            .is_empty()
    );

    let mut deleting = setup_request(serde_json::json!([{ "kind": "delete_step", "id": BUG_FIX }]));
    deleting.basis = Some(workspace.preview_setup(&deleting).unwrap().basis);
    applied(workspace.change_setup("delete-fixing", &deleting).unwrap());
    let paused = TicketFilter {
        project_statuses: vec![BUG_FIX.into()],
        limit: 10,
        offset: 0,
        ..filter
    };
    assert_eq!(workspace.count_tickets(&paused).unwrap().total(), 3);
    assert_eq!(
        workspace.find_ticket_row_page(&paused).unwrap().rows.len(),
        3
    );
}

#[test]
fn a_converted_type_tag_keeps_its_project_override_through_copy_and_undo() {
    let (dir, mut workspace) = work();
    let studio = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap();
    let built_in = ticketd_core::ProjectStatusSource::BuiltIn;
    let preview = workspace
        .preview_project_status_source(&studio.id, built_in)
        .unwrap();
    workspace
        .change_project_status_source(&studio.id, built_in, &preview)
        .unwrap();
    configure_bug_workflow(&mut workspace);
    let override_request = setup_request(serde_json::json!([
        { "kind": "follow_in_project", "project": studio.id, "ticket_type": "Bug",
          "choice": { "kind": "workflow", "id": FIXING } }
    ]));
    applied(
        workspace
            .change_setup("studio-bug-workflow", &override_request)
            .unwrap(),
    );
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let bug = workspace.ticket_type("Bug").unwrap();
    let ticket = workspace
        .create_ticket_in_project("Legacy bug", Some(&studio.id))
        .unwrap();
    workspace.add_tag(&ticket.reference, "bug").unwrap();
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut convert = setup_request(serde_json::json!([
        { "kind": "take_tags", "choices": [{
            "tag_id": tag.id, "decision": { "kind": "existing_type", "type_id": bug.id }
        }] }
    ]));
    let preview = workspace.preview_setup(&convert).unwrap();
    assert_eq!(preview.mappings[0].suggested.id, BUG_QUEUE);
    convert.basis = Some(preview.basis);
    applied(
        workspace
            .change_setup("convert-studio-bug", &convert)
            .unwrap(),
    );
    let converted = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(converted.place.unwrap().workflow.id, FIXING);
    assert!(converted.tags.is_empty());

    let board_filter = TicketFilter {
        project: Some(studio.id.clone()),
        tags: vec!["bug".into()],
        ..Default::default()
    };
    let original_board = workspace.count_board_with_layout(&board_filter).unwrap();
    assert_eq!(
        original_board.layout.scope,
        ticketd_core::BoardStatusScope::Workflow
    );
    assert_eq!(original_board.project_statuses[BUG_QUEUE], 1);

    let copy = setup_request(serde_json::json!([
        { "kind": "copy_project_workflow", "project": studio.id, "workflow": FIXING }
    ]));
    let copied = applied(
        workspace
            .change_setup("copy-for-tag-derived-bug", &copy)
            .unwrap(),
    );
    let placed = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(placed.ticket_type.unwrap().id, bug.id);
    let local_place = placed.place.unwrap();
    assert_ne!(local_place.workflow.id, FIXING);
    let local_board = workspace.count_board_with_layout(&board_filter).unwrap();
    assert_eq!(
        local_board.layout.scope,
        ticketd_core::BoardStatusScope::Workflow
    );
    assert_eq!(local_board.project_statuses[&local_place.step.id], 1);
    assert!(!local_board.project_statuses.contains_key(BUG_QUEUE));
    let local_page = workspace.find_ticket_row_page(&board_filter).unwrap();
    assert_eq!(local_page.rows.len(), 1);
    assert_eq!(
        local_page.rows[0].project_status.as_ref().unwrap().id,
        local_place.step.id
    );
    let export = workspace.export().unwrap();
    assert_eq!(export["tickets"][0]["chosen_type"], serde_json::Value::Null);
    assert_eq!(export["tickets"][0]["type_tag"], "bug");

    workspace
        .undo_setup("undo-tag-derived-copy", &copied.change)
        .unwrap();
    let placed = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(placed.ticket_type.unwrap().id, bug.id);
    assert_eq!(placed.place.unwrap().step.id, BUG_QUEUE);
}

#[test]
fn restoring_a_project_copy_reviews_the_original_step_and_undo_brings_the_copy_back() {
    let (dir, mut workspace) = work();
    let studio = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap();
    configure_bug_workflow(&mut workspace);
    let ticket = workspace
        .create_ticket_with_patch("Studio bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    let copy = setup_request(serde_json::json!([
        { "kind": "copy_project_workflow", "project": studio.id, "workflow": FIXING,
          "edits": [{ "kind": "save_step", "id": BUG_QUEUE, "entries": { "name": "Studio inbox" } }] }
    ]));
    applied(workspace.change_setup("copy-for-restore", &copy).unwrap());
    let edited = workspace
        .show_ticket(&ticket.reference)
        .unwrap()
        .place
        .unwrap();
    assert_eq!(edited.step.name, "Studio inbox");
    let mut restore = setup_request(serde_json::json!([
        { "kind": "restore_workspace_workflow", "project": studio.id, "workflow": FIXING }
    ]));
    let SetupAnswer::Review(preview) = workspace
        .change_setup("review-studio-restore", &restore)
        .unwrap()
    else {
        panic!("restoring a used copy asks how its tickets should move");
    };
    assert_eq!(preview.mappings[0].source.id, edited.step.id);
    assert_eq!(preview.mappings[0].suggested.id, BUG_QUEUE);
    restore.basis = Some(preview.basis);
    let restored = applied(
        workspace
            .change_setup("apply-studio-restore", &restore)
            .unwrap(),
    );
    assert_eq!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .id,
        BUG_QUEUE
    );
    assert_eq!(
        workspace
            .undo_setup("undo-studio-restore", &restored.change)
            .unwrap()
            .restored_tickets,
        1
    );
    let returned = workspace
        .show_ticket(&ticket.reference)
        .unwrap()
        .place
        .unwrap();
    assert_eq!(returned.workflow, edited.workflow);
    assert_eq!(returned.step, edited.step);
    assert_eq!(returned.ticket_type, edited.ticket_type);
    assert_ne!(returned.visit, edited.visit);
}

#[test]
fn a_review_lists_its_named_outcome_after_reopen() {
    let (dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let review = "40ccc1e8-b16c-4f4e-b2f9-f7d5dd9fe6d1";
    let accept = "d8668b57-2922-45a8-a18e-1a971fccbb40";
    let settings = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": review,
          "entries": { "name": "Your review", "kind": "In review",
                       "outcomes": [{ "id": accept, "name": "Accept the fix",
                                      "to": { "kind": "step", "id": BUG_DONE } }],
                       "only_outcomes": true } }
    ]));
    applied(
        workspace
            .change_setup("configure-review", &settings)
            .unwrap(),
    );
    drop(workspace);
    let reopened = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let setup = serde_json::to_value(reopened.workflow_setup().unwrap()).unwrap();
    assert_eq!(
        setup["routes"][review],
        serde_json::json!([{
            "outcome": accept,
            "name": "Accept the fix",
            "to": { "id": BUG_DONE, "name": "Fixed", "kind": "Done", "color": "neutral" },
            "way": "end",
            "instead": false
        }])
    );
    let review = setup["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|workflow| workflow["id"] == FIXING)
        .unwrap()["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == review)
        .unwrap();
    assert_eq!(review["outcomes"][0]["name"], "Accept the fix");
    assert_eq!(review["outcomes"][0]["to"]["id"], BUG_DONE);
    assert_eq!(review["only_outcomes"], true);
}

#[test]
fn only_a_person_can_move_a_ticket_or_change_its_home_at_a_configured_review() {
    let (dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let review = "40ccc1e8-b16c-4f4e-b2f9-f7d5dd9fe6d1";
    let accept = "d8668b57-2922-45a8-a18e-1a971fccbb40";
    let settings = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": review,
          "entries": { "name": "Your review", "kind": "In review",
                       "outcomes": [{ "id": accept, "name": "Accept the fix",
                                      "to": { "kind": "step", "id": BUG_DONE } }] } }
    ]));
    applied(
        workspace
            .change_setup("configure-review", &settings)
            .unwrap(),
    );
    let plan = workspace.create_plan("Review another day").unwrap();
    let project = workspace
        .create_project("New project", dir.path().to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
        .unwrap();
    let reference = &ticket.reference;
    let review_ticket = workspace
        .change_ticket(
            reference,
            TicketPatch {
                project_status: Some(review.into()),
                ..Default::default()
            },
        )
        .unwrap();
    for mut change in [
        TicketPatch {
            status: Some(Status::Done),
            ..Default::default()
        },
        TicketPatch {
            status: Some(Status::Canceled),
            ..Default::default()
        },
        TicketPatch {
            ticket_type: Some(None),
            ..Default::default()
        },
        TicketPatch {
            project_id: Some(Some(project.id)),
            ..Default::default()
        },
        TicketPatch {
            plan_id: Some(Some(plan.id.clone())),
            ..Default::default()
        },
    ] {
        change.editing_agent = Some("Codex".into());
        let error = workspace
            .change_ticket(reference, change)
            .unwrap_err()
            .to_string();
        assert!(error.contains("person's review"), "{error}");
    }
    let error = workspace
        .change_ticket(
            reference,
            TicketPatch {
                editing_agent: Some("Codex".into()),
                outcome: Some(ticketd_core::TakeWorkflowOutcome {
                    outcome: Some("Accept the fix".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("person's review"), "{error}");
    let canonical = workspace.create_ticket("First report").unwrap();
    let error = workspace
        .mark_duplicate(reference, &canonical.reference, Some("Codex"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("person's review"), "{error}");
    workspace.act_for_automation().unwrap();
    let error = workspace
        .write(
            None,
            WriteRequest::MovePlanTickets {
                references: vec![reference.clone()],
                from_plan_id: None,
                to_plan_id: Some(plan.id),
                skip_conflicts: true,
            },
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("person's review"), "{error}");
    assert_eq!(workspace.show_ticket(reference).unwrap(), review_ticket);
}

#[test]
fn needs_info_waits_for_one_answer_and_undo_restores_the_original_visit() {
    let (dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let request_info = "98226092-0181-4bd5-8836-29b8ed0e33ab";
    let settings = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": BUG_FIX,
          "entries": { "outcomes": [{ "id": request_info, "name": "One question",
                                     "to": { "kind": "needs_info" } }],
                       "only_outcomes": true } }
    ]));
    applied(workspace.change_setup("add-question", &settings).unwrap());
    let ticket = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
        .unwrap();
    let reference = &ticket.reference;
    let fixing = workspace
        .change_ticket(
            reference,
            TicketPatch {
                project_status: Some(BUG_FIX.into()),
                ..Default::default()
            },
        )
        .unwrap();
    let place = fixing.place.as_ref().unwrap();
    let old_visit = &place.visit.as_ref().unwrap().id;
    let guarded = WriteRequest::DecideStep {
        reference: reference.clone(),
        duplicate: None,
        decision: ticketd_core::TakeWorkflowOutcome {
            visit: Some(old_visit.clone()),
            outcome: Some(request_info.into()),
            words: Some("Which URL failed?".into()),
            basis: Some(place.ways[0].basis.clone()),
        },
    };
    let fault = Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    fault
        .execute_batch(
            "CREATE TRIGGER pause_word_failure BEFORE INSERT ON activities
          WHEN NEW.brief = 'Which URL failed?'
          BEGIN SELECT RAISE(ABORT, 'pause words failed'); END;",
        )
        .unwrap();
    assert!(
        workspace
            .write(Some("pause"), guarded.clone())
            .unwrap_err()
            .to_string()
            .contains("pause words failed")
    );
    assert_eq!(workspace.show_ticket(reference).unwrap(), fixing);
    fault
        .execute_batch("DROP TRIGGER pause_word_failure")
        .unwrap();

    let WriteResult::WorkflowDecision(paused) =
        workspace.write(Some("pause"), guarded.clone()).unwrap()
    else {
        panic!("expected the waiting ticket");
    };
    let WriteResult::WorkflowDecision(replayed) =
        workspace.write(Some("pause"), guarded.clone()).unwrap()
    else {
        panic!("expected the saved waiting ticket");
    };
    assert_eq!(replayed, paused);
    assert_eq!(paused.ticket.status, Status::Todo);
    assert_eq!(paused.ticket.availability, None);
    assert!(
        !workspace
            .today_ready(0, 50)
            .unwrap()
            .items
            .iter()
            .any(|row| row.reference.as_deref() == Some(reference))
    );
    assert_eq!(paused.activity.unwrap().brief, "Which URL failed?");
    let waiting = paused.ticket.place.unwrap();
    assert_eq!(waiting.step.id, "3e080ae5-dc6d-57cf-af73-01430aa6bbdb");
    assert_eq!(waiting.returns_to.unwrap().id, BUG_FIX);
    assert!(!waiting.returns_instead);
    assert!(
        workspace
            .write(Some("late"), guarded.clone())
            .unwrap_err()
            .to_string()
            .contains("moved on")
    );
    let answer = WriteRequest::DecideStep {
        reference: reference.clone(),
        duplicate: None,
        decision: ticketd_core::TakeWorkflowOutcome {
            visit: waiting.visit.as_ref().map(|visit| visit.id.clone()),
            outcome: None,
            words: Some("The settings link.".into()),
            basis: waiting.decision_basis.clone(),
        },
    };
    let WriteResult::WorkflowDecision(answered) = workspace.write(Some("answer"), answer).unwrap()
    else {
        panic!("expected the returned ticket");
    };
    let returned = answered.ticket.place.unwrap();
    assert_eq!(returned.step.id, BUG_FIX);
    assert_ne!(returned.visit.as_ref().unwrap().id, *old_visit);
    assert!(
        workspace
            .write(Some("stale-return"), guarded)
            .unwrap_err()
            .to_string()
            .contains("moved on")
    );
    let WriteResult::Ticket(undone) = workspace
        .write(
            Some("undo-answer"),
            WriteRequest::UndoDecideStep {
                reference: reference.clone(),
                decided: "answer".into(),
            },
        )
        .unwrap()
    else {
        panic!("expected the restored waiting ticket");
    };
    assert_eq!(undone.place.unwrap().visit, waiting.visit);

    let mut delete = setup_request(serde_json::json!([
        { "kind": "delete_step", "id": BUG_FIX }
    ]));
    delete.basis = Some(workspace.preview_setup(&delete).unwrap().basis);
    applied(
        workspace
            .change_setup("delete-previous-step", &delete)
            .unwrap(),
    );
    let after = workspace.show_ticket(reference).unwrap().place.unwrap();
    assert_eq!(after.visit, waiting.visit);
    assert_eq!(after.returns_to.unwrap().id, BUG_QUEUE);
    assert!(after.returns_instead);
    assert_ne!(after.decision_basis, waiting.decision_basis);
    let WriteResult::WorkflowDecision(answered) = workspace
        .write(
            Some("answer-to-start"),
            WriteRequest::DecideStep {
                reference: reference.clone(),
                duplicate: None,
                decision: ticketd_core::TakeWorkflowOutcome {
                    visit: after.visit.map(|visit| visit.id),
                    outcome: None,
                    words: Some("The settings link.".into()),
                    basis: after.decision_basis,
                },
            },
        )
        .unwrap()
    else {
        panic!("expected Answer to take the updated return");
    };
    assert_eq!(answered.ticket.place.unwrap().step.id, BUG_QUEUE);
}

#[test]
fn a_waiting_visit_and_its_question_survive_workspace_sync() {
    use std::io::Cursor;
    use ticketd_core::sync::remote::{RemoteKey, RemoteKind, RemoteStorage};

    let mut desks = crate::support::sync_desks::Devices::new(&["Question", "Answer"]);
    let question_id = "98226092-0181-4bd5-8836-29b8ed0e33ab";
    let (reference, fixing) = {
        let workspace = &mut desks.workspaces[0];
        let statuses = workspace
            .add_workspace_status("Fixing", Status::InProgress, TicketTagColor::Teal, None)
            .unwrap();
        let fixing = statuses
            .statuses
            .into_iter()
            .find(|status| status.name == "Fixing")
            .unwrap()
            .id
            .unwrap();
        workspace
            .add_workspace_status("Needs info", Status::Todo, TicketTagColor::Neutral, None)
            .unwrap();
        let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
        let change = setup_request(serde_json::json!([
            { "kind": "save_step", "workflow": everyday, "id": fixing,
              "entries": { "outcomes": [{
                  "id": question_id, "name": "One question", "to": { "kind": "needs_info" }
              }] }}
        ]));
        applied(workspace.change_setup("add-question", &change).unwrap());
        let ordinary = workspace.create_ticket("A custom status").unwrap();
        let custom = workspace
            .change_ticket(
                &ordinary.reference,
                TicketPatch {
                    project_status: Some("Needs info".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(custom.availability.as_deref(), Some("Ready"));
        let ticket = workspace.create_ticket("Broken link").unwrap();
        let reference = workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    project_status: Some(fixing.clone()),
                    ..Default::default()
                },
            )
            .unwrap()
            .reference;
        (reference, fixing)
    };
    desks.sync(0);
    desks.sync(1);
    let waiting = desks.workspaces[0]
        .change_ticket(
            &reference,
            TicketPatch {
                outcome: Some(ticketd_core::TakeWorkflowOutcome {
                    outcome: Some("One question".into()),
                    words: Some("Which URL failed?".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    desks.sync(0);
    let key = RemoteKey::new(RemoteKind::Ticket, waiting.id.clone());
    let (revision, bytes) = desks.desks.file(&key);
    let file = String::from_utf8(bytes).unwrap();
    assert!(file.contains("# status origin: "));
    assert!(file.contains("\nformat: 21\n"), "{file}");
    // A format-24 peer can keep the step choice while omitting the origin
    // header from a same-kind change. The immutable move travels separately.
    let coarse_write = file
        .lines()
        .filter(|line| !line.starts_with("# status origin: "))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    desks
        .remote
        .write(
            &desks.folder,
            &key,
            "Broken link.md",
            Some(&revision),
            &mut Cursor::new(coarse_write.as_bytes()),
        )
        .unwrap();
    desks.sync(1);
    desks.sync(1);
    let remote = desks.workspaces[1].show_ticket(&reference).unwrap();
    let ours = waiting.place.unwrap();
    let theirs = remote.place.unwrap();
    assert_eq!(theirs.visit.unwrap().id, ours.visit.unwrap().id);
    assert_eq!(theirs.returns_to.unwrap().id, fixing);
    assert_eq!(remote.availability, None);
    let attention = desks.workspaces[1].inbox_attention().unwrap().needs_info;
    assert_eq!(attention.len(), 1);
    assert_eq!(attention[0].question.as_deref(), Some("Which URL failed?"));

    // A later person-driven departure is authoritative. A coarse file cannot
    // reattach the older question without a fresh, unambiguous arrival.
    desks.workspaces[1]
        .change_ticket(
            &reference,
            TicketPatch {
                status: Some(Status::Canceled),
                ..Default::default()
            },
        )
        .unwrap();
    desks.sync(1);
    let (revision, _) = desks.desks.file(&key);
    desks
        .remote
        .write(
            &desks.folder,
            &key,
            "Broken link.md",
            Some(&revision),
            &mut Cursor::new(coarse_write.as_bytes()),
        )
        .unwrap();
    desks.sync(1);
    let after = desks.workspaces[1].show_ticket(&reference).unwrap();
    assert_eq!(after.status, Status::Todo);
    let unresolved = after.place.unwrap();
    assert!(unresolved.returns_to.is_none());
    assert!(!unresolved.returns_instead);
}

#[test]
fn different_results_to_one_step_keep_their_visits_until_sync_review() {
    use ticketd_core::sync::{SyncChoice, SyncResolution};
    use ticketd_core::{SyncKind, TakeWorkflowOutcome};
    let mut desks = crate::support::sync_desks::Devices::new(&["One", "Two"]);
    let (id, reference) = {
        let workspace = &mut desks.workspaces[0];
        configure_bug_workflow(workspace);
        let settings = setup_request(serde_json::json!([
            { "kind": "save_step", "workflow": FIXING, "id": BUG_FIX,
              "entries": { "outcomes": [
                { "id": "328af466-4c83-4eda-96c5-eca5d1d53bc4", "name": "Fixed",
                  "to": { "kind": "step", "id": BUG_DONE } },
                { "id": "167570ca-1e6c-4006-a8b8-cfeb3a05a5c3", "name": "Already works",
                  "to": { "kind": "step", "id": BUG_DONE } }
              ]}}
        ]));
        applied(workspace.change_setup("outcomes", &settings).unwrap());
        let ticket = workspace
            .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
            .unwrap();
        let ticket = workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    project_status: Some(BUG_FIX.into()),
                    ..Default::default()
                },
            )
            .unwrap();
        (ticket.id, ticket.reference)
    };
    desks.sync(0);
    desks.sync(1);
    let mut visits = Vec::new();
    for (device, outcome) in ["Fixed", "Already works"].into_iter().enumerate() {
        let ticket = desks.workspaces[device]
            .change_ticket(
                &reference,
                TicketPatch {
                    outcome: Some(TakeWorkflowOutcome {
                        outcome: Some(outcome.into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        visits.push(ticket.place.unwrap().visit.unwrap().id);
    }
    assert_ne!(visits[0], visits[1]);
    desks.sync(0);
    desks.sync(1);
    let peer = &mut desks.workspaces[1];
    let review = peer.sync_conflict(SyncKind::Ticket, &id).unwrap();
    let field = review
        .fields
        .iter()
        .find(|field| field.field == "status_visit")
        .unwrap();
    assert_eq!(
        peer.show_ticket(&reference)
            .unwrap()
            .place
            .unwrap()
            .visit
            .unwrap()
            .id,
        visits[1]
    );
    peer.resolve_sync_conflict(
        SyncKind::Ticket,
        &id,
        &[SyncResolution {
            field: field.field.clone(),
            choice: SyncChoice::Remote,
            detected_at: field.detected_at.clone(),
        }],
    )
    .unwrap();
    assert_eq!(
        peer.show_ticket(&reference)
            .unwrap()
            .place
            .unwrap()
            .visit
            .unwrap()
            .id,
        visits[0]
    );
}

#[test]
fn a_duplicate_outcome_links_the_canonical_ticket_and_undo_restores_the_step() {
    use ticketd_core::{TakeWorkflowOutcome, WorkflowDuplicateDecision};

    let (_dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let verifying = "5dafd83e-b807-4774-ac16-560c593c890b";
    let duplicate = "bedd825e-47a9-471d-9ad5-099b434defe0";
    let settings = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": verifying,
          "entries": { "name": "Verifying", "kind": "In progress", "default": false, "outcomes": [{
              "id": duplicate, "name": "Already reported", "to": { "kind": "duplicate" }
          }] } }
    ]));
    applied(
        workspace
            .change_setup("duplicate-outcome", &settings)
            .unwrap(),
    );
    let ticket = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
        .unwrap();
    let fixing = workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_status: Some(verifying.into()),
                ..Default::default()
            },
        )
        .unwrap();
    let canonical = workspace.create_ticket("First report").unwrap();
    let earlier = workspace.create_ticket("The same link").unwrap().reference;
    workspace
        .mark_duplicate(&earlier, &fixing.reference, None)
        .unwrap();
    let preview = workspace
        .preview_duplicate_dependencies(&fixing.reference, &canonical.reference)
        .unwrap();
    let place = fixing.place.as_ref().unwrap();
    let outcome = TakeWorkflowOutcome {
        visit: place.visit.as_ref().map(|visit| visit.id.clone()),
        outcome: Some(duplicate.into()),
        words: Some("The first report has the reproduction.".into()),
        basis: Some(place.ways[0].basis.clone()),
    };
    let WriteResult::WorkflowDecision(decision) = workspace
        .write(
            Some("close-duplicate"),
            WriteRequest::DecideStep {
                reference: fixing.reference.clone(),
                decision: outcome,
                duplicate: Some(WorkflowDuplicateDecision {
                    canonical: canonical.reference.clone(),
                    expected_canonical: preview.canonical,
                    decisions: Vec::new(),
                }),
            },
        )
        .unwrap()
    else {
        panic!("expected a duplicate decision");
    };
    assert_eq!(decision.ticket.status, Status::Duplicate);
    assert_eq!(
        decision.ticket.duplicate_of.as_deref(),
        Some(canonical.reference.as_str())
    );
    let named_by = |workspace: &Workspace, reference: &str| {
        workspace.show_ticket(reference).unwrap().duplicate_of
    };
    assert_eq!(named_by(&workspace, &earlier), Some(canonical.reference));
    let WriteResult::Ticket(undone) = workspace
        .write(
            Some("undo-duplicate"),
            WriteRequest::UndoDecideStep {
                reference: fixing.reference.clone(),
                decided: "close-duplicate".into(),
            },
        )
        .unwrap()
    else {
        panic!("expected the restored ticket");
    };
    assert_eq!(
        undone
            .project_status
            .as_ref()
            .map(|status| status.id.as_str()),
        Some(verifying)
    );
    assert!(undone.duplicate_of.is_none());
    assert_eq!(named_by(&workspace, &earlier), Some(fixing.reference));
    assert_eq!(undone.place.unwrap().visit, fixing.place.unwrap().visit);
}

#[test]
fn a_project_copy_remaps_outcomes_and_preserves_a_waiting_visit() {
    let (dir, mut workspace) = work();
    let studio = workspace
        .create_project("Studio", dir.path().to_str().unwrap())
        .unwrap();
    configure_bug_workflow(&mut workspace);
    let question = "98226092-0181-4bd5-8836-29b8ed0e33ab";
    let delivered = "e7d28d81-0ee6-454d-80ab-9bdf976de805";
    let outcomes = serde_json::json!([
        { "id": question, "name": "Ask", "to": { "kind": "needs_info" } },
        { "id": delivered, "name": "Finish", "to": { "kind": "step", "id": BUG_DONE } }
    ]);
    let setup = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": BUG_FIX,
          "entries": { "outcomes": outcomes } }
    ]));
    applied(
        workspace
            .change_setup("prepare-copied-outcomes", &setup)
            .unwrap(),
    );
    let ticket = workspace
        .create_ticket_with_patch("Studio bug", Some(&studio.id), None, patch(Some("Bug")))
        .unwrap();
    let fixing = workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_status: Some(BUG_FIX.into()),
                ..Default::default()
            },
        )
        .unwrap();
    let place = fixing.place.unwrap();
    let WriteResult::WorkflowDecision(questioned) = workspace
        .write(
            Some("question-before-copy"),
            WriteRequest::DecideStep {
                reference: ticket.reference.clone(),
                duplicate: None,
                decision: ticketd_core::TakeWorkflowOutcome {
                    visit: place.visit.map(|visit| visit.id),
                    outcome: Some(question.into()),
                    words: Some("Which link?".into()),
                    basis: Some(place.ways[0].basis.clone()),
                },
            },
        )
        .unwrap()
    else {
        panic!("expected waiting placement");
    };
    let old_waiting = questioned.ticket.place.unwrap();
    assert_eq!(old_waiting.returns_to.unwrap().id, BUG_FIX);

    let mut edits = outcomes;
    edits[1]["name"] = "Studio finish".into();
    let copy = setup_request(serde_json::json!([
        { "kind": "copy_project_workflow", "project": studio.id, "workflow": FIXING,
          "edits": [{ "kind": "save_step", "id": BUG_FIX, "entries": { "outcomes": edits } }] }
    ]));
    let copied = applied(workspace.change_setup("copy-waiting", &copy).unwrap());
    let local = copied
        .setup
        .workflows
        .iter()
        .find(|workflow| workflow.project_id.as_deref() == Some(&studio.id))
        .unwrap();
    let fixed = local
        .steps
        .iter()
        .find(|step| step.name == "Fixing")
        .unwrap();
    let done = local
        .steps
        .iter()
        .find(|step| step.kind == Status::Done)
        .unwrap();
    assert_ne!(fixed.outcomes[0].id, question);
    assert_ne!(fixed.outcomes[1].id, delivered);
    assert_eq!(fixed.outcomes[1].name, "Studio finish");
    assert_eq!(
        fixed.outcomes[1].to,
        ticketd_core::WorkflowOutcomeTarget::Step {
            id: done.id.clone()
        }
    );
    let waiting = workspace
        .show_ticket(&ticket.reference)
        .unwrap()
        .place
        .unwrap();
    assert_eq!(waiting.step.id, old_waiting.step.id);
    assert_eq!(waiting.visit, old_waiting.visit);
    assert_eq!(waiting.returns_to.unwrap().id, fixed.id);

    let board = workspace
        .count_board_with_layout(&TicketFilter {
            project: Some(studio.id.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(board.layout.waiting.unwrap().id, waiting.step.id);
    assert_eq!(
        board.project_statuses,
        [(waiting.step.id.clone(), 1)].into()
    );
    assert_eq!(board.unmapped_statuses.todo, 0);

    let WriteResult::WorkflowDecision(answered) = workspace
        .write(
            Some("answer-inside-copy"),
            WriteRequest::DecideStep {
                reference: ticket.reference.clone(),
                duplicate: None,
                decision: ticketd_core::TakeWorkflowOutcome {
                    visit: waiting.visit.map(|visit| visit.id),
                    outcome: None,
                    words: Some("The settings link.".into()),
                    basis: waiting.decision_basis,
                },
            },
        )
        .unwrap()
    else {
        panic!("expected to return to the copy");
    };
    let returned = answered.ticket.place.unwrap();
    assert_eq!(returned.step.id, fixed.id);
    let WriteResult::WorkflowDecision(questioned) = workspace
        .write(
            Some("question-inside-copy"),
            WriteRequest::DecideStep {
                reference: ticket.reference.clone(),
                duplicate: None,
                decision: ticketd_core::TakeWorkflowOutcome {
                    visit: returned.visit.map(|visit| visit.id),
                    outcome: Some(fixed.outcomes[0].id.clone()),
                    words: Some("Which setting?".into()),
                    basis: Some(returned.ways[0].basis.clone()),
                },
            },
        )
        .unwrap()
    else {
        panic!("expected to wait from the copy");
    };
    let waiting_again = questioned.ticket.place.unwrap();
    assert_ne!(waiting_again.visit, old_waiting.visit);

    let mut restore = setup_request(serde_json::json!([
        { "kind": "restore_workspace_workflow", "project": studio.id, "workflow": FIXING }
    ]));
    let preview = workspace.preview_setup(&restore).unwrap();
    assert!(preview.mappings.is_empty());
    restore.basis = Some(preview.basis);
    applied(workspace.change_setup("restore-waiting", &restore).unwrap());
    let restored = workspace
        .show_ticket(&ticket.reference)
        .unwrap()
        .place
        .unwrap();
    assert_eq!(restored.step.id, waiting_again.step.id);
    assert_eq!(restored.visit, waiting_again.visit);
    assert_eq!(restored.returns_to.unwrap().id, BUG_FIX);
}

const REVIEW_ACCEPT: &str = "d8668b57-2922-45a8-a18e-1a971fccbb40";
const REVIEW_BACK: &str = "2b8f3b0e-93a4-4d52-9b0a-6f1a3c1f7b11";

#[allow(clippy::unwrap_used)]
fn status_id(statuses: &ticketd_core::ProjectStatuses, name: &str) -> String {
    statuses
        .statuses
        .iter()
        .find(|status| status.name == name)
        .unwrap()
        .id
        .clone()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn a_chat(workspace: &mut Workspace, dir: &std::path::Path) -> String {
    workspace
        .create_chat(
            None,
            ticketd_core::NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.to_str().unwrap().into(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap()
        .id
}

#[allow(clippy::unwrap_used)]
fn review_at(
    workspace: &mut Workspace,
    workflow: &str,
    review: &str,
    done: &str,
    back: Option<&str>,
) {
    let mut outcomes = vec![serde_json::json!(
        { "id": REVIEW_ACCEPT, "name": "Accept", "to": { "kind": "step", "id": done } }
    )];
    if let Some(back) = back {
        outcomes.push(serde_json::json!(
            { "id": REVIEW_BACK, "name": "Ask for a change", "to": { "kind": "step", "id": back } }
        ));
    }
    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": workflow, "id": review,
          "entries": { "outcomes": outcomes } }
    ]));
    applied(
        workspace
            .change_setup(&format!("review-{review}"), &request)
            .unwrap(),
    );
}

#[test]
fn no_agent_or_chat_passes_a_review_by_changing_the_statuses() {
    let (dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    let statuses = workspace
        .add_workspace_status("Review", Status::InReview, TicketTagColor::Teal, None)
        .unwrap();
    let review = status_id(&statuses, "Review");
    let done = status_id(&statuses, "Done");
    review_at(&mut workspace, &everyday, &review, &done, None);

    let project = workspace
        .create_project("Own statuses", dir.path().to_str().unwrap())
        .unwrap();
    let own = workspace
        .add_project_status(
            &project.id,
            "Sign off",
            Status::InReview,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
    let sign_off = status_id(&own, "Sign off");
    let own_done = status_id(&own, "Done");
    review_at(&mut workspace, &project.id, &sign_off, &own_done, None);

    let shared = workspace.create_ticket("Shared").unwrap().reference;
    let private = workspace
        .create_ticket_with_patch(
            "Private",
            None,
            None,
            TicketPatch {
                project_id: Some(Some(project.id.clone())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference;
    for (reference, step) in [(&shared, &review), (&private, &sign_off)] {
        workspace
            .change_ticket(
                reference,
                TicketPatch {
                    project_status: Some(step.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let read = |workspace: &mut Workspace| {
        (
            workspace.show_ticket(&shared).unwrap(),
            workspace.show_ticket(&private).unwrap(),
            workspace.workspace_statuses().unwrap(),
            workspace.project_statuses(&project.id).unwrap(),
        )
    };
    let before = read(&mut workspace);
    let to_done = ticketd_core::ProjectStatusEdit {
        kind: Some(Status::Done),
        ..Default::default()
    };
    let refused = |error: Error| {
        let error = error.to_string();
        assert!(error.contains("person's review"), "{error}");
    };

    refused(
        workspace
            .delete_workspace_status("Review", Some("Done"), Some("Codex"))
            .unwrap_err(),
    );
    refused(
        workspace
            .delete_project_status(&project.id, "Sign off", Some("Done"), Some("Codex"))
            .unwrap_err(),
    );
    assert_eq!(read(&mut workspace), before);

    let chat = a_chat(&mut workspace, dir.path());
    workspace.act_for_chat(&chat).unwrap();
    refused(
        workspace
            .edit_workspace_status("Review", to_done.clone())
            .unwrap_err(),
    );
    refused(
        workspace
            .edit_project_status(&project.id, "Sign off", to_done)
            .unwrap_err(),
    );
    refused(
        workspace
            .delete_workspace_status("Review", Some("Done"), None)
            .unwrap_err(),
    );
    refused(
        workspace
            .delete_project_status(&project.id, "Sign off", Some("Done"), None)
            .unwrap_err(),
    );
    let choice = workspace
        .preview_project_status_source(&project.id, ticketd_core::ProjectStatusSource::Workspace)
        .unwrap();
    refused(
        workspace
            .change_project_status_source(
                &project.id,
                ticketd_core::ProjectStatusSource::Workspace,
                &choice,
            )
            .unwrap_err(),
    );
    assert_eq!(read(&mut workspace), before);
}

#[test]
fn no_chat_leaves_a_review_by_giving_a_project_its_own_copy() {
    let (dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    let statuses = workspace
        .add_workspace_status("Review", Status::InReview, TicketTagColor::Teal, None)
        .unwrap();
    let review = status_id(&statuses, "Review");
    let done = status_id(&statuses, "Done");
    review_at(&mut workspace, &everyday, &review, &done, None);
    let project = workspace
        .create_project("Shared statuses", dir.path().to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_with_patch(
            "Waiting",
            None,
            None,
            TicketPatch {
                project_id: Some(Some(project.id.clone())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference;
    let waiting = workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                project_status: Some(review),
                ..Default::default()
            },
        )
        .unwrap();
    let chat = a_chat(&mut workspace, dir.path());
    workspace.act_for_chat(&chat).unwrap();
    let error = workspace
        .add_project_status(
            &project.id,
            "Extra",
            Status::Todo,
            TicketTagColor::Teal,
            None,
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("person's review"), "{error}");
    assert_eq!(workspace.show_ticket(&ticket).unwrap(), waiting);
    assert!(!workspace.project_statuses(&project.id).unwrap().own);
}

#[test]
fn no_agent_leaves_a_review_by_tagging_the_ticket_with_another_type() {
    let (_dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    let review = "40ccc1e8-b16c-4f4e-b2f9-f7d5dd9fe6d1";
    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": FIXING, "id": review,
          "entries": { "name": "Your review", "kind": "In review",
                       "outcomes": [{ "id": REVIEW_ACCEPT, "name": "Accept",
                                      "to": { "kind": "step", "id": BUG_DONE } }] } }
    ]));
    applied(workspace.change_setup("configure", &request).unwrap());
    let group = workspace
        .create_ticket_tag_group("Type", &["chore".into()])
        .unwrap();
    let tagged = workspace.create_ticket("Already tagged").unwrap().reference;
    workspace.add_tag(&tagged, "chore").unwrap();
    let share = ticketd_core::TicketTagMove {
        destination: ticketd_core::TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: [
                ticketd_core::TagCollection::Tickets,
                ticketd_core::TagCollection::Documents,
                ticketd_core::TagCollection::Files,
            ]
            .into_iter()
            .collect(),
        },
        tags: Vec::new(),
    };
    let basis = workspace.preview_ticket_tag_move(&share).unwrap().basis;
    workspace
        .write(
            Some("share-scope"),
            WriteRequest::ApplyTicketTagMove {
                change: share,
                basis,
                choices: Vec::new(),
            },
        )
        .unwrap();
    let tag = workspace
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "chore")
        .unwrap();
    let mut convert: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{ "kind": "take_tags", "choices": [{
            "tag_id": tag.id, "decision": { "kind": "new_type", "name": "Chore" }
        }]}]
    }))
    .unwrap();
    convert.basis = Some(workspace.preview_setup(&convert).unwrap().basis);
    applied(workspace.change_setup("convert", &convert).unwrap());
    let ticket = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Bug")))
        .unwrap()
        .reference;
    let waiting = workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                project_status: Some(review.into()),
                ..Default::default()
            },
        )
        .unwrap();
    let error = workspace
        .add_tag_as(&ticket, "chore", Some("Codex"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("person's review"), "{error}");
    assert_eq!(workspace.show_ticket(&ticket).unwrap(), waiting);
}

#[test]
fn outcomes_follow_a_deleted_status_to_the_chosen_one_and_come_back_with_undo() {
    let (_dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    for name in ["Doing", "Redoing"] {
        workspace
            .add_workspace_status(name, Status::InProgress, TicketTagColor::Teal, None)
            .unwrap();
    }
    let statuses = workspace
        .add_workspace_status("Review", Status::InReview, TicketTagColor::Teal, None)
        .unwrap();
    let review = status_id(&statuses, "Review");
    let done = status_id(&statuses, "Done");
    let doing = status_id(&statuses, "Doing");
    let redoing = status_id(&statuses, "Redoing");
    review_at(&mut workspace, &everyday, &review, &done, Some(&doing));
    let back_of = |workspace: &mut Workspace| {
        workspace.workflow_setup().unwrap().workflows[0]
            .steps
            .iter()
            .find(|step| step.id == review)
            .unwrap()
            .outcomes
            .iter()
            .find(|outcome| outcome.id == REVIEW_BACK)
            .unwrap()
            .to
            .clone()
    };

    let removed = workspace
        .delete_workspace_status("Doing", Some("Redoing"), None)
        .unwrap();
    assert_eq!(
        back_of(&mut workspace),
        ticketd_core::WorkflowOutcomeTarget::Step {
            id: redoing.clone()
        }
    );
    let ticket = workspace.create_ticket("Needs a change").unwrap().reference;
    workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                project_status: Some(review.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    let moved = workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                outcome: Some(ticketd_core::TakeWorkflowOutcome {
                    outcome: Some("Ask for a change".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(moved.project_status.unwrap().id, redoing);

    workspace.undo_workspace_status_removal(&removed).unwrap();
    assert_eq!(
        back_of(&mut workspace),
        ticketd_core::WorkflowOutcomeTarget::Step { id: doing }
    );
}

#[test]
fn a_step_you_gave_yourself_waits_in_the_inbox_when_somebody_else_brought_the_ticket() {
    let (_dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    let statuses = workspace
        .add_workspace_status("Publish", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let publish = status_id(&statuses, "Publish");
    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": everyday, "id": publish,
          "entries": { "who": { "kind": "you" } } }
    ]));
    applied(workspace.change_setup("yours", &request).unwrap());
    let mine = workspace.create_ticket("I move it").unwrap().reference;
    let theirs = workspace
        .create_ticket("An Agent brings it")
        .unwrap()
        .reference;
    let move_to = |workspace: &mut Workspace, reference: &str, agent: Option<&str>| {
        workspace
            .change_ticket(
                reference,
                TicketPatch {
                    project_status: Some(publish.clone()),
                    editing_agent: agent.map(str::to_owned),
                    ..Default::default()
                },
            )
            .unwrap();
    };
    move_to(&mut workspace, &mine, None);
    move_to(&mut workspace, &theirs, Some("Codex"));

    let waiting: Vec<_> = workspace
        .inbox_attention()
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| entry.review_cycle.is_some())
        .collect();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].reference, theirs);
    assert_eq!(waiting[0].editing_agent.as_deref(), Some("Codex"));
    assert_eq!(waiting[0].to_value, "In progress");
    assert_eq!(waiting[0].to_project_status.as_ref().unwrap().id, publish);
}

#[test]
fn a_review_at_a_default_step_nobody_holds_does_not_wait_for_you() {
    let (_dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    // Adding a status gives the built-in ones their ids.
    let statuses = workspace
        .add_workspace_status("Publish", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let review = status_id(&statuses, "In review");
    let ticket = workspace
        .create_ticket("An Agent hands it over")
        .unwrap()
        .reference;
    workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                status: Some(Status::InReview),
                editing_agent: Some("Codex".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let waits = |workspace: &Workspace| {
        workspace
            .inbox_attention()
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.reference == ticket && entry.review_cycle.is_some())
    };
    assert!(waits(&workspace));

    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": everyday, "id": review,
          "entries": { "who": { "kind": "nobody" } } }
    ]));
    applied(workspace.change_setup("nobody", &request).unwrap());
    assert!(!waits(&workspace));
}

#[test]
fn a_handoff_from_a_check_to_your_review_names_who_handed_it_over() {
    let (_dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    workspace
        .add_workspace_status("Check", Status::InReview, TicketTagColor::Teal, None)
        .unwrap();
    let statuses = workspace
        .add_workspace_status("Review", Status::InReview, TicketTagColor::Teal, None)
        .unwrap();
    let check = status_id(&statuses, "Check");
    let review = status_id(&statuses, "Review");
    let done = status_id(&statuses, "Done");
    let checker = workspace
        .create_agent(AgentChanges {
            name: Some("Checker".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": everyday, "id": check,
          "entries": { "who": { "kind": "agent", "agent": checker.id,
                                "starts": "by_hand", "access": "read" },
                       "outcomes": [{ "id": REVIEW_BACK, "name": "Passed",
                                      "to": { "kind": "step", "id": review } }] } },
        { "kind": "save_step", "workflow": everyday, "id": review,
          "entries": { "outcomes": [{ "id": REVIEW_ACCEPT, "name": "Accept",
                                      "to": { "kind": "step", "id": done } }] } }
    ]));
    applied(
        workspace
            .change_setup("check-then-review", &request)
            .unwrap(),
    );
    let ticket = workspace.create_ticket("Checked").unwrap().reference;
    for (step, agent) in [(&check, "Builder"), (&review, "Checker")] {
        workspace
            .change_ticket(
                &ticket,
                TicketPatch {
                    project_status: Some(step.clone()),
                    editing_agent: Some(agent.into()),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let waiting: Vec<_> = workspace
        .inbox_attention()
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| entry.review_cycle.is_some())
        .collect();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].editing_agent.as_deref(), Some("Checker"));
    assert_eq!(
        waiting[0]
            .from_project_status
            .as_ref()
            .map(|status| status.id.as_str()),
        Some(check.as_str())
    );
}

#[test]
fn undoing_a_move_of_several_tickets_leaves_the_one_in_trash_alone() {
    let (_dir, mut workspace) = work();
    applied(workspace.change_setup("bug", &named("Bug")).unwrap());
    let kept = workspace.create_ticket("Stays").unwrap().reference;
    let binned = workspace.create_ticket("Goes to Trash").unwrap().reference;
    let changed = workspace
        .change_tickets(
            "typed",
            &ChangeTicketsRequest {
                tickets: vec![kept.clone(), binned.clone()],
                ticket_type: Some("Bug".into()),
            },
        )
        .unwrap();
    workspace.set_trashed(&binned, true, None).unwrap();
    let in_trash = workspace.show_ticket(&binned).unwrap();

    let undone = workspace
        .undo_change_tickets("undo-typed", &changed.change)
        .unwrap();
    assert_eq!(undone.skipped_tickets, std::slice::from_ref(&binned));
    assert_eq!(undone.tickets.len(), 1);
    assert_eq!(undone.tickets[0].reference, kept);
    assert!(undone.tickets[0].ticket_type.is_none());
    assert_eq!(workspace.show_ticket(&binned).unwrap(), in_trash);
}

#[test]
fn no_agent_removes_an_outcome_of_a_review_by_deleting_where_it_leads() {
    let (dir, mut workspace) = work();
    let everyday = workspace.workflow_setup().unwrap().workflows[0].id.clone();
    workspace
        .add_workspace_status("Rework", Status::InProgress, TicketTagColor::Teal, None)
        .unwrap();
    let statuses = workspace
        .add_workspace_status("Review", Status::InReview, TicketTagColor::Teal, None)
        .unwrap();
    let review = status_id(&statuses, "Review");
    let rework = status_id(&statuses, "Rework");
    // Its only outcome: losing it would leave the review unprotected.
    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": everyday, "id": review, "entries": { "outcomes": [
            { "id": REVIEW_BACK, "name": "Ask for a change",
              "to": { "kind": "step", "id": rework } }
        ] } }
    ]));
    applied(workspace.change_setup("only-way-back", &request).unwrap());
    let ticket = workspace.create_ticket("Waiting").unwrap().reference;
    let waiting = workspace
        .change_ticket(
            &ticket,
            TicketPatch {
                project_status: Some(review),
                ..Default::default()
            },
        )
        .unwrap();
    let read = |workspace: &mut Workspace| {
        (
            workspace.show_ticket(&ticket).unwrap(),
            workspace.workspace_statuses().unwrap(),
            workspace.workflow_setup().unwrap().workflows[0].clone(),
        )
    };
    let before = read(&mut workspace);
    let refused = |error: Error| {
        let error = error.to_string();
        assert!(error.contains("person's review"), "{error}");
    };

    refused(
        workspace
            .delete_workspace_status("Rework", Some("Review"), Some("Codex"))
            .unwrap_err(),
    );
    let chat = a_chat(&mut workspace, dir.path());
    workspace.act_for_chat(&chat).unwrap();
    refused(
        workspace
            .delete_workspace_status("Rework", Some("Review"), None)
            .unwrap_err(),
    );
    assert_eq!(read(&mut workspace), before);
    let passed = workspace.change_ticket(
        &ticket,
        TicketPatch {
            project_status: Some(status_id(&before.1, "Done")),
            ..Default::default()
        },
    );
    assert!(passed.is_err(), "{passed:?}");
    assert_eq!(workspace.show_ticket(&ticket).unwrap(), waiting);
}

#[test]
fn a_handoff_between_two_statuses_of_one_kind_names_the_same_actor_on_another_computer() {
    use crate::support::sync_desks::Devices;

    let mut peers = Devices::new(&["Studio", "Road"]);
    let studio = &mut peers.workspaces[0];
    let everyday = studio.workflow_setup().unwrap().workflows[0].id.clone();
    for (name, kind) in [
        ("Check", Status::InReview),
        ("Review", Status::InReview),
        ("Drafting", Status::InProgress),
        ("Your turn", Status::InProgress),
    ] {
        studio
            .add_workspace_status(name, kind, TicketTagColor::Teal, None)
            .unwrap();
    }
    let statuses = studio.workspace_statuses().unwrap();
    let [check, review, drafting, yours, done] =
        ["Check", "Review", "Drafting", "Your turn", "Done"].map(|name| status_id(&statuses, name));
    let checker = studio
        .create_agent(AgentChanges {
            name: Some("Checker".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    // A check and a review with outcomes, and one step of yours that has none.
    let request = setup_request(serde_json::json!([
        { "kind": "save_step", "workflow": everyday, "id": check,
          "entries": { "who": { "kind": "agent", "agent": checker.id,
                                "starts": "by_hand", "access": "read" },
                       "outcomes": [{ "id": REVIEW_BACK, "name": "Passed",
                                      "to": { "kind": "step", "id": review } }] } },
        { "kind": "save_step", "workflow": everyday, "id": review,
          "entries": { "outcomes": [{ "id": REVIEW_ACCEPT, "name": "Accept",
                                      "to": { "kind": "step", "id": done } }] } },
        { "kind": "save_step", "workflow": everyday, "id": yours,
          "entries": { "who": { "kind": "you" } } }
    ]));
    applied(studio.change_setup("handoffs", &request).unwrap());
    let reviewed = studio.create_ticket("Reviewed").unwrap().reference;
    let turned = studio.create_ticket("My turn").unwrap().reference;

    let hand_over = |peers: &mut Devices, steps: [(&str, &String); 2], agent: &str| {
        for (reference, step) in steps {
            peers.workspaces[0]
                .change_ticket(
                    reference,
                    TicketPatch {
                        project_status: Some(step.clone()),
                        editing_agent: Some(agent.into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        for peer in [0, 1] {
            assert_eq!(peers.sync(peer).conflicts, 0);
        }
    };
    hand_over(
        &mut peers,
        [(&reviewed, &check), (&turned, &drafting)],
        "Builder",
    );
    hand_over(
        &mut peers,
        [(&reviewed, &review), (&turned, &yours)],
        "Checker",
    );

    for peer in [0, 1] {
        let entries = peers.workspaces[peer].inbox_attention().unwrap().entries;
        for (reference, from) in [(&reviewed, &check), (&turned, &drafting)] {
            let entry = entries
                .iter()
                .find(|entry| entry.reference == *reference && entry.review_cycle.is_some())
                .unwrap_or_else(|| panic!("computer {peer} misses {reference}: {entries:?}"));
            assert_eq!(
                entry.editing_agent.as_deref(),
                Some("Checker"),
                "computer {peer}, {reference}"
            );
            assert_eq!(
                entry
                    .from_project_status
                    .as_ref()
                    .map(|status| status.id.as_str()),
                Some(from.as_str()),
                "computer {peer}, {reference}"
            );
        }
    }
}

#[test]
fn a_move_review_says_which_tickets_keep_their_status_and_which_fields_change() {
    use ticketd_core::{ReviewedTicketsAnswer, ReviewedTicketsRequest, TicketDestination};

    let (_dir, mut workspace) = work();
    configure_bug_workflow(&mut workspace);
    workspace.change_setup("create", &named("Chore")).unwrap();
    let chore = workspace.ticket_type("Chore").unwrap().id;
    let bug = workspace.ticket_type("Bug").unwrap().id;
    for (name, kind) in [("Severity", &chore), ("Area", &bug)] {
        workspace
            .add_workspace_field(
                name,
                FieldType::Text,
                false,
                std::slice::from_ref(kind),
                None,
            )
            .unwrap();
    }
    workspace
        .add_workspace_status(
            "Investigating",
            Status::InProgress,
            TicketTagColor::Teal,
            None,
        )
        .unwrap();
    let asks = workspace
        .create_ticket_with_patch("Broken link", None, None, patch(Some("Chore")))
        .unwrap()
        .reference;
    workspace
        .change_ticket(
            &asks,
            TicketPatch {
                project_status: Some("Investigating".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let stays = workspace
        .create_ticket_with_patch("Wrong date", None, None, patch(Some("Bug")))
        .unwrap()
        .reference;

    let request = ReviewedTicketsRequest {
        tickets: vec![asks, stays],
        to: TicketDestination::Type(Some("Bug".into())),
        basis: None,
        moves: Default::default(),
    };
    let ReviewedTicketsAnswer::Asks { notes, .. } = workspace
        .reviewed_change_tickets("ask-notes", &request)
        .unwrap()
    else {
        panic!("a status without a match is asked about");
    };
    assert_eq!(notes.keeps, 1);
    assert_eq!(notes.dropped_fields, ["Severity"]);
    assert_eq!(notes.added_fields, ["Area"]);
    assert!(notes.stops.is_empty());
}
