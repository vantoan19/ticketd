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
    AgentChanges, AppliedSetup, ChangeTicketsRequest, FieldType, SetupAnswer, SetupChange,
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
fn converting_type_tags_is_reviewed_and_undo_keeps_later_ticket_text() {
    let (_dir, mut workspace) = work();
    let ticket = workspace.create_ticket("A printer stops").unwrap();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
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
    assert_eq!(workspace.workspace_event_head().unwrap(), before);
    assert_eq!(workspace.restore_points().unwrap().points.len(), 1);
    assert_eq!(workspace.document_tags(&document.id).unwrap(), ["bug"]);
    assert_eq!(workspace.attachment_tags(&file.id).unwrap(), ["bug"]);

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
    workspace.create_ticket_tag_group("Type", &["bug".into()]).unwrap();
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
    assert_eq!(workspace.show_ticket(&ticket.reference).unwrap().tags, ["bug"]);
}

#[test]
fn conversion_undo_refuses_to_invalidate_a_later_explicit_use_of_a_new_type() {
    let (_dir, mut workspace) = work();
    workspace.create_ticket_tag_group("Type", &["bug".into()]).unwrap();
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
    workspace.change_ticket(&later.reference, patch(Some(&tag.id))).unwrap();
    let error = workspace.undo_setup("undo-used", &conversion.change).unwrap_err();
    assert!(error.to_string().contains("Bug"));
    for ticket in [original, later] {
        let current = workspace.show_ticket(&ticket.reference).unwrap();
        assert_eq!(current.ticket_type.unwrap().id, tag.id);
        assert!(current.tags.is_empty());
    }
}
