#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.
use ticketd_core::Template;

const DATA: &str = r#"{
  "ticketd": "template", "format": 1, "name": "Small fixes", "version": 1, "author": "Mika",
  "types": [{"name": "Bug", "workflow": "Bug Fixing"}],
  "workflows": [{"name":"Bug Fixing", "steps":[
    {"name":"Needs triage", "kind":"Todo", "start":true, "on":{"Confirmed":"Fixing"}},
    {"name":"Fixing", "kind":"In progress", "on":{"Fixed":"Done"}},
    {"name":"Done", "kind":"Done"}
  ]}]
}"#;

#[test]
fn template_format_one_round_trips_and_refuses_invalid_files_with_a_location() {
    let data = Template::read(DATA.as_bytes()).unwrap();
    let written = data.write().unwrap();
    assert_eq!(
        Template::read(written.as_bytes()).unwrap().write().unwrap(),
        written
    );

    for (bad, message) in [
        ("{".to_owned(), "damaged"),
        (DATA.replace("\"format\": 1", "\"format\": 2"), "format 2"),
        (
            DATA.replace("\"start\":true", "\"start\":true, \"colour\":\"red\""),
            "workflows[0].steps[0].colour",
        ),
        (
            DATA.replace("\"Confirmed\":\"Fixing\"", "\"Confirmed\":\"Other\""),
            "workflows[0].steps[0].on",
        ),
        (
            DATA.replace(
                "\"Confirmed\":\"Fixing\"",
                "\"Confirmed\":\"Fixing\", \"Confirmed\":\"Fixing\"",
            ),
            "workflows[0].steps[0].on",
        ),
    ] {
        assert!(
            Template::read(bad.as_bytes())
                .unwrap_err()
                .to_string()
                .contains(message),
            "{message}"
        );
    }
    assert!(
        Template::read(&vec![b' '; 1_000_001])
            .unwrap_err()
            .to_string()
            .contains("too large")
    );
}

use ticketd_core::{TemplateApply, TemplateChoice, Workspace};

#[test]
fn project_template_preview_apply_repeat_and_undo() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Studio", folder.path().to_str().unwrap())
        .unwrap();
    let template = Template::read(DATA.as_bytes()).unwrap();
    let choice = TemplateChoice {
        project: Some(project.id.clone()),
        ..Default::default()
    };
    let token = workspace.change_token().unwrap();
    let preview = workspace.preview_template(&template, &choice).unwrap();
    assert_eq!(workspace.change_token().unwrap(), token);

    let applied = workspace
        .use_template("use", &template, &choice, &preview.basis)
        .unwrap();
    let TemplateApply::Applied(used) = applied else {
        unreachable!("the same setup was reviewed");
    };
    assert!(used.id.is_some());
    let setup = workspace.workflow_setup().unwrap();
    let bug = workspace.ticket_type("Bug").unwrap();
    let follow = setup
        .follows
        .iter()
        .find(|follow| {
            follow.project_id.as_deref() == Some(&project.id)
                && follow.ticket_type_id.as_deref() == Some(&bug.id)
        })
        .unwrap();
    assert_eq!(
        setup
            .workflows
            .iter()
            .find(|item| item.id == follow.workflow_id)
            .unwrap()
            .project_id,
        Some(project.id)
    );
    assert!(bug.workflow_id.is_none());

    let again = workspace.preview_template(&template, &choice).unwrap();
    assert!(again.added.is_empty());
    assert_eq!(again.existing.len(), 2);
    workspace
        .undo_template("undo", used.id.as_deref().unwrap())
        .unwrap();
    assert!(workspace.ticket_type("Bug").is_err());
    assert!(
        workspace
            .workflows(choice.project.as_deref())
            .unwrap()
            .iter()
            .all(|item| item.name != "Bug Fixing")
    );
}

const ALL_PARTS: &str = r#"{
    "ticketd":"template","format":1,"name":"QA work","version":1,"author":"A",
    "types":[{"name":"Bug","workflow":"QA","fields":["Severity"],"starting_description":"Describe the issue."}],
    "workflows":[{"name":"QA","steps":[
        {"name":"Triage","kind":"Todo","start":true,"who":"you","on":{"Finish":"Done"}},
        {"name":"Done","kind":"Done","who":"nobody"}
    ]}],
    "fields":[{"name":"Severity","type":"single","options":{"High":"red","Low":"neutral"},"on_cards":true}],
    "tags":[{"name":"quality","color":"green","one_of":"Team"},{"name":"release","one_of":"Team"}],
    "instructions":[{"name":"How to review","read_for":"every ticket","body":"`touch /tmp/example-from-file`"},
                    {"name":"For Bugs","read_for":"Bug","body":"Describe impact."}],
    "examples":[{"type":"Bug","title":"Example only","ask":"Something to try"}],
    "works_with":["Example service"],
    "agents":[{"name":"Folio","role":"Fixes bugs","runs_with":"claude-code","instructions":"Always ask first."}]
}"#;

const GUIDE_ONLY: &str = r#"{
    "ticketd":"template","format":1,"name":"QA work","version":1,"author":"A",
    "instructions":[{"name":"How to review","read_for":"every ticket","body":"Check the result."}]
}"#;

#[allow(clippy::unwrap_used)]
fn apply(
    workspace: &mut Workspace,
    template: &Template,
    choice: &TemplateChoice,
    request: &str,
) -> String {
    let preview = workspace.preview_template(template, choice).unwrap();
    let TemplateApply::Applied(applied) = workspace
        .use_template(request, template, choice, &preview.basis)
        .unwrap()
    else {
        unreachable!("the preview had no conflict");
    };
    applied.id.unwrap()
}

#[test]
fn all_template_parts_use_existing_setup_and_undo_together() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let agent = workspace
        .create_agent(ticketd_core::AgentChanges {
            name: Some("A profile you already had".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let choice = TemplateChoice::default();
    let preview = workspace.preview_template(&template, &choice).unwrap();
    assert!(preview.added.iter().any(|part| part.name == "Folio"));
    assert_eq!(preview.examples.len(), 1);
    let used = apply(&mut workspace, &template, &choice, "use");
    drop(workspace);
    let mut workspace = Workspace::open(&database).unwrap();

    let kind = workspace.ticket_type("Bug").unwrap();
    assert_eq!(kind.instructions, "Describe impact.");
    assert_eq!(kind.description, "Describe the issue.");
    let field = workspace
        .workspace_fields()
        .unwrap()
        .into_iter()
        .find(|field| field.name == "Severity")
        .unwrap();
    assert_eq!(field.types, [kind.id]);
    assert_eq!(
        field
            .options
            .iter()
            .map(|option| option.name.as_str())
            .collect::<Vec<_>>(),
        ["High", "Low"]
    );
    let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
    let group = vocabulary
        .groups
        .iter()
        .find(|group| group.name == "Team")
        .unwrap();
    assert_eq!(
        vocabulary
            .tags
            .iter()
            .filter(|tag| tag.group_id.as_ref() == Some(&group.id))
            .count(),
        2
    );
    let guide = workspace.active_workflow_guide().unwrap().unwrap();
    assert_eq!(guide.body, "`touch /tmp/example-from-file`");
    assert!(
        workspace
            .preview_template(&template, &choice)
            .unwrap()
            .added
            .is_empty()
    );

    // Reading the guide and creating an ordinary ticket leave the setup unused.
    workspace.open_document(&guide.id).unwrap();
    workspace.create_ticket("Unrelated work").unwrap();
    workspace
        .create_chat(
            None,
            ticketd_core::NewChat {
                title: Some("Unrelated Chat".into()),
                harness: "claude-code".into(),
                execution_folder: folder.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .update_agent(
            &agent.id,
            ticketd_core::AgentChanges {
                name: Some("Another name".into()),
                ..Default::default()
            },
        )
        .unwrap();

    workspace.undo_template("undo", &used).unwrap();
    workspace.undo_template("undo", &used).unwrap();
    assert!(workspace.active_workflow_guide().unwrap().is_none());
    assert!(workspace.show_document(&guide.id).unwrap().trashed);
    assert!(
        workspace
            .workspace_fields()
            .unwrap()
            .iter()
            .all(|field| field.name != "Severity")
    );
    assert!(
        workspace
            .ticket_tag_vocabulary()
            .unwrap()
            .groups
            .iter()
            .all(|group| group.name != "Team")
    );
    assert!(workspace.ticket_type("Bug").is_err());
}

#[test]
fn preview_checks_field_rename_partial_setup_and_stale_basis() {
    use ticketd_core::{FieldType, TemplatePart};
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    workspace
        .add_workspace_field("severity", FieldType::Text, false, &[], None)
        .unwrap();
    let mut choice = TemplateChoice::default();
    let conflict = workspace.preview_template(&template, &choice).unwrap();
    assert_eq!(conflict.conflicts.len(), 1);
    let before = workspace.change_token().unwrap();
    assert!(matches!(
        workspace
            .use_template("blocked", &template, &choice, &conflict.basis)
            .unwrap(),
        TemplateApply::Review(_)
    ));
    assert_eq!(workspace.change_token().unwrap(), before);

    choice
        .rename_fields
        .insert("Severity".into(), "Priority".into());
    choice.without.insert(TemplatePart::Workflows);
    let preview = workspace.preview_template(&template, &choice).unwrap();
    workspace
        .add_workspace_field("Priority", FieldType::Single, true, &[], None)
        .unwrap();
    assert!(matches!(
        workspace
            .use_template("stale", &template, &choice, &preview.basis)
            .unwrap(),
        TemplateApply::Review(_)
    ));
    assert!(workspace.ticket_type("Bug").is_err());
    workspace.delete_workspace_field("Priority").unwrap();
    apply(&mut workspace, &template, &choice, "added");
    assert!(workspace.ticket_type("Bug").unwrap().workflow_id.is_none());
    let fields = workspace.workspace_fields().unwrap();
    assert!(
        fields
            .iter()
            .any(|field| field.name == "severity" && field.kind == FieldType::Text)
    );
    assert!(
        fields
            .iter()
            .any(|field| field.name == "Priority" && field.kind == FieldType::Single)
    );
    assert!(
        workspace
            .preview_template(&template, &choice)
            .unwrap()
            .added
            .is_empty()
    );
}

#[test]
fn failures_at_each_template_storage_stage_leave_the_workspace_unchanged() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let choice = TemplateChoice::default();
    let other = rusqlite::Connection::open(path).unwrap();
    let before = workspace.change_token().unwrap();
    let exported = workspace.export().unwrap();
    for table in [
        "workflows",
        "project_statuses",
        "ticket_types",
        "ticket_fields",
        "ticket_field_options",
        "ticket_tag_groups",
        "tags",
        "documents",
        "request_outcomes",
    ] {
        other
            .execute_batch(&format!(
                "CREATE TRIGGER refuse_template_record BEFORE INSERT ON {table}
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
            ))
            .unwrap();
        let preview = workspace.preview_template(&template, &choice).unwrap();
        let result = workspace.use_template("interrupted", &template, &choice, &preview.basis);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("simulated failure"),
            "{table}"
        );
        assert_eq!(workspace.change_token().unwrap(), before, "{table}");
        assert_eq!(workspace.export().unwrap(), exported, "{table}");
        other
            .execute_batch("DROP TRIGGER refuse_template_record")
            .unwrap();
    }
    apply(&mut workspace, &template, &choice, "interrupted");
}

#[test]
fn a_document_tag_use_or_type_edit_guards_the_complete_undo() {
    use ticketd_core::{SetupChange, SetupRequest, TypeEntries};
    for edit in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
        let used = apply(
            &mut workspace,
            &template,
            &TemplateChoice::default(),
            "added",
        );
        if edit {
            let kind = workspace.ticket_type("Bug").unwrap();
            workspace
                .change_setup(
                    "changed",
                    &SetupRequest {
                        changes: vec![SetupChange::SaveType {
                            id: Some(kind.id),
                            entries: TypeEntries {
                                description: Some("Changed".into()),
                                ..Default::default()
                            },
                        }],
                        basis: None,
                        moves: Default::default(),
                    },
                )
                .unwrap();
        } else {
            let document = workspace
                .create_document(Some("Existing notes"), "Notes")
                .unwrap();
            workspace
                .set_document_tag(&document.id, "quality", true)
                .unwrap();
        }
        let token = workspace.change_token().unwrap();
        let error = workspace
            .undo_template("undo", &used)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(if edit { "Bug" } else { "quality" }),
            "{error}"
        );
        assert_eq!(workspace.change_token().unwrap(), token);
        assert!(workspace.active_workflow_guide().unwrap().is_some());
        assert!(workspace.ticket_type("Bug").is_ok());
    }
}

#[test]
fn embedded_workspace_file_destinations_are_refused_and_code_examples_are_kept() {
    let url = "ticketd://attachment/11111111-1111-1111-1111-111111111111/22222222-2222-2222-2222-222222222222";
    let broken = ALL_PARTS.replace("Describe the issue.", &format!("![private]({url})"));
    let error = Template::read(broken.as_bytes()).unwrap_err().to_string();
    assert!(error.contains("types[0].starting_description"));
    let code = ALL_PARTS.replace("Describe the issue.", &format!("`![example]({url})`"));
    let written = Template::read(code.as_bytes()).unwrap().write().unwrap();
    assert!(written.contains(url));
}

#[test]
fn an_existing_type_takes_a_workflow_only_after_a_reviewed_choice() {
    use ticketd_core::{Status, TicketPatch, WorkspaceActor};

    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let original = Template::read(
        br#"{
        "ticketd":"template","format":1,"name":"Original","version":1,"author":"A",
        "types":[{"name":"Bug","starting_description":"Original form"}]
    }"#,
    )
    .unwrap();
    let mut choice = TemplateChoice::default();
    apply(&mut workspace, &original, &choice, "original");
    let old = workspace
        .create_ticket_with_patch(
            "Existing bug",
            None,
            None,
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let before = workspace
        .workspace_events_after(0, 100)
        .unwrap()
        .last()
        .unwrap()
        .id;
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let keep = workspace.preview_template(&template, &choice).unwrap();
    assert!(keep.existing.iter().any(|entry| entry.name == "Bug"));
    assert!(!keep.added.iter().any(|entry| entry.name == "Severity"));

    choice.take.insert("Bug".into());
    let review = workspace.preview_template(&template, &choice).unwrap();
    assert_eq!(review.setup.as_ref().unwrap().affected_tickets, 1);
    let applied = apply(&mut workspace, &template, &choice, "take");
    let current = workspace.show_ticket(&old.reference).unwrap();
    assert_eq!(current.status, Status::Todo);
    assert_eq!(current.place.unwrap().step.name, "Triage");
    assert_eq!(
        workspace.ticket_type("Bug").unwrap().description,
        "Original form"
    );
    let events = workspace.workspace_events_after(before, 100).unwrap();
    assert!(
        events
            .iter()
            .all(|event| event.actor == WorkspaceActor::StatusSetup)
    );
    workspace.undo_template("undo-take", &applied).unwrap();
    let current = workspace.show_ticket(&old.reference).unwrap();
    assert_eq!(current.status, old.status);
    assert_eq!(current.project_status, old.project_status);
    assert_eq!(
        workspace.ticket_type("Bug").unwrap().description,
        "Original form"
    );
}

#[test]
fn a_synced_template_is_ordinary_setup_on_the_receiving_workspace() {
    use crate::support::sync_desks::Devices;
    use ticketd_core::DocumentPatch;

    let mut devices = Devices::new(&["Author", "Receiver"]);
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let choice = TemplateChoice::default();
    let id = apply(&mut devices.workspaces[0], &template, &choice, "apply");
    devices.sync(0);
    devices.sync(1);
    let receiver = &mut devices.workspaces[1];
    let kind = receiver.ticket_type("Bug").unwrap();
    assert_eq!(kind.description, "Describe the issue.");
    assert!(kind.workflow_id.is_some());
    assert!(
        receiver
            .workspace_fields()
            .unwrap()
            .iter()
            .any(|field| field.name == "Severity")
    );
    assert!(
        receiver
            .ticket_tag_vocabulary()
            .unwrap()
            .groups
            .iter()
            .any(|group| group.name == "Team")
    );
    let guide = receiver.active_workflow_guide().unwrap().unwrap();
    assert_eq!(guide.title.as_deref(), Some("How to review"));
    receiver
        .change_document(
            &guide.id,
            DocumentPatch {
                body: Some("Check the evidence independently.".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(receiver.undo_template("remote-undo", &id).is_err());
    devices.workspaces[0]
        .undo_template("author-undo", &id)
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let receiver = &devices.workspaces[1];
    let vocabulary = receiver.ticket_tag_vocabulary().unwrap();
    assert!(vocabulary.groups.iter().all(|group| group.name != "Team"));
    let residue = vocabulary
        .tags
        .iter()
        .find(|tag| tag.name == "quality")
        .unwrap();
    assert!(residue.group_id.is_none());
    assert_eq!(residue.usage_count, 0);
    assert!(
        devices.workspaces[0]
            .ticket_tag_vocabulary()
            .unwrap()
            .tags
            .iter()
            .all(|tag| tag.name != "quality")
    );

    assert!(receiver.ticket_type("Bug").is_err());
    assert!(
        receiver
            .workspace_fields()
            .unwrap()
            .iter()
            .all(|field| field.name != "Severity")
    );
    assert!(receiver.active_workflow_guide().unwrap().is_none());
    let conflicts = receiver.sync_conflicts().unwrap();
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let document = receiver.show_document(&guide.id).unwrap();
    assert!(document.trashed);
    assert_eq!(document.body, "Check the evidence independently.");

    let receiver = &mut devices.workspaces[1];
    let ticket = receiver.create_ticket("Local use after sync").unwrap();
    let tagged = receiver.add_tag(&ticket.reference, "quality").unwrap();
    assert_eq!(tagged.tags, ["quality"]);
}

#[test]
fn undoing_a_synced_template_clears_its_workspace_guide_choice_without_review() {
    use crate::support::sync_desks::Devices;

    let mut devices = Devices::new(&["Author", "Receiver"]);
    let id = apply_and_sync_template_guide(&mut devices);
    let guide = devices.workspaces[1]
        .active_workflow_guide()
        .unwrap()
        .unwrap();

    devices.workspaces[0].undo_template("undo", &id).unwrap();
    devices.sync(0);
    devices.sync(1);

    let receiver = &devices.workspaces[1];
    let conflicts = receiver.sync_conflicts().unwrap();
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert!(receiver.show_document(&guide.id).unwrap().trashed);
    let instructions = receiver.instructions().unwrap();
    assert!(instructions.active_guide_id.is_none());
    assert!(instructions.trashed_guide.is_none());
}

#[test]
fn undoing_a_synced_template_still_reviews_a_local_guide_trash_or_relink() {
    use crate::support::sync_desks::Devices;
    use ticketd_core::{SyncKind, SyncValue, WriteRequest, WriteResult};

    for relink in [false, true] {
        let mut devices = Devices::new(&["Author", "Receiver"]);
        let id = apply_and_sync_template_guide(&mut devices);
        let receiver = &mut devices.workspaces[1];
        let guide = receiver.active_workflow_guide().unwrap().unwrap();
        let selected = if relink {
            let WriteResult::Document(alternate) = receiver
                .write(None, WriteRequest::CreateWorkflowGuide)
                .unwrap()
            else {
                unreachable!("creating a guide returns a Document");
            };
            receiver
                .write(
                    None,
                    WriteRequest::ChooseWorkflowGuide {
                        id: Some(alternate.id.clone()),
                    },
                )
                .unwrap();
            alternate.id
        } else {
            receiver.set_document_trashed(&guide.id, true).unwrap();
            format!("trashed {}", guide.id)
        };
        devices.workspaces[0].undo_template("undo", &id).unwrap();
        devices.sync(0);
        devices.sync(1);

        let conflicts = devices.workspaces[1].sync_conflicts().unwrap();
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        let conflict = &conflicts[0];
        assert_eq!(conflict.kind, SyncKind::WorkspaceInstructions);
        assert_eq!(conflict.fields.len(), 1, "{conflict:?}");
        let field = &conflict.fields[0];
        assert_eq!(field.field, "guide");
        assert_eq!(field.base, Some(SyncValue::Text(guide.id)));
        assert_eq!(field.local, Some(SyncValue::Text(selected)));
        assert_eq!(field.remote, None);
    }
}

fn apply_and_sync_template_guide(devices: &mut crate::support::sync_desks::Devices) -> String {
    let template = Template::read(GUIDE_ONLY.as_bytes()).unwrap();
    let id = apply(
        &mut devices.workspaces[0],
        &template,
        &TemplateChoice::default(),
        "apply",
    );
    devices.sync(0);
    devices.sync(1);
    id
}

#[test]
fn an_example_keeps_one_note_per_step_a_result_in_parts_and_its_picture() {
    let mut data: serde_json::Value = serde_json::from_str(DATA).unwrap();
    data["examples"] = serde_json::json!([{
        "type": "Bug", "title": "Export splits titles", "ask": "13 rows instead of 12.",
        "says": ["", "I reproduced it."],
        "result": {"lead": "12 records.", "text": "Quotes survive.", "proof": "Regression check"},
        "picture": {"shape": "snake", "thing": "window"}
    }]);
    let read = |data: &serde_json::Value| Template::read(&serde_json::to_vec(data).unwrap());
    let written: serde_json::Value =
        serde_json::from_str(&read(&data).unwrap().write().unwrap()).unwrap();
    assert_eq!(written["examples"], data["examples"]);

    let refused = |change: fn(&mut serde_json::Value)| {
        let mut data = data.clone();
        change(&mut data["examples"][0]);
        read(&data).unwrap_err().to_string()
    };
    assert!(refused(|e| e["says"] = serde_json::json!(vec!["note"; 51])).contains("at most 50"));
    assert!(refused(|e| e["result"]["lead"] = "".into()).contains("examples[0].result.lead"));
    assert!(refused(|e| e["result"]["proof"] = " ".into()).contains("examples[0].result.proof"));
    assert!(refused(|e| e["result"]["score"] = 1.into()).contains("examples[0].result.score"));
    assert!(refused(|e| e["picture"]["thing"] = "".into()).contains("examples[0].picture.thing"));
    assert!(
        refused(|e| e["says"][1] = "[mine](ticketd://ticket/T-1)".into())
            .contains("examples[0].says[1]")
    );
}

#[test]
fn a_new_type_gets_a_field_that_is_already_here_and_undo_takes_back_only_that() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let template = |name: &str, kind: &str| {
        Template::read(
            &serde_json::to_vec(&serde_json::json!({
                "ticketd": "template", "format": 1, "name": name, "version": 1, "author": "A",
                "types": [{"name": kind, "fields": ["Priority"]}],
                "fields": [{"name": "Priority", "type": "single", "options": {"High": "red"}}]
            }))
            .unwrap(),
        )
        .unwrap()
    };
    let choice = TemplateChoice::default();
    apply(&mut workspace, &template("Code", "Bug"), &choice, "first");
    let priority = |workspace: &Workspace| workspace.workspace_fields().unwrap()[0].clone();
    let before = priority(&workspace);
    let design = template("Design", "Screen");
    let preview = workspace.preview_template(&design, &choice).unwrap();
    assert!(preview.added.iter().any(|entry| entry.name == "Priority"
        && entry.detail == serde_json::json!({ "also_asked_for": ["Screen"] })));
    let used = apply(&mut workspace, &design, &choice, "second");
    let screen = workspace.ticket_type("Screen").unwrap().id;
    let placed = priority(&workspace);
    assert!(placed.types.contains(&screen));
    assert_eq!(placed.types.len(), before.types.len() + 1);
    assert_eq!(placed.options.len(), before.options.len());

    // A place a person adds afterwards stays.
    let note = workspace
        .change_setup(
            "note-type",
            &ticketd_core::SetupRequest {
                changes: vec![ticketd_core::SetupChange::SaveType {
                    id: None,
                    entries: ticketd_core::TypeEntries {
                        name: Some("Note".into()),
                        ..Default::default()
                    },
                }],
                basis: None,
                moves: Default::default(),
            },
        )
        .unwrap();
    assert!(matches!(note, ticketd_core::SetupAnswer::Applied(_)));
    let note = workspace.ticket_type("Note").unwrap().id;
    let mut types = placed.types.clone();
    types.push(note.clone());
    workspace
        .edit_workspace_field(
            &before.id,
            ticketd_core::ProjectFieldEdit {
                types: Some(types),
                ..Default::default()
            },
        )
        .unwrap();

    workspace.undo_template("undo-second", &used).unwrap();
    let after = priority(&workspace);
    assert!(!after.types.contains(&screen));
    assert!(after.types.contains(&note));
    assert_eq!(after.types.len(), before.types.len() + 1);
}

#[test]
fn template_files_refuse_unknown_agent_settings_and_invalid_workflow_shapes() {
    let mut data: serde_json::Value = serde_json::from_str(DATA).unwrap();
    data["workflows"][0]["steps"][0]["who"] = serde_json::json!({
        "agent": "Reader", "starts": "automatic", "access": "edit", "command": "unused"
    });
    let invalid = |data: &serde_json::Value| {
        Template::read(&serde_json::to_vec(data).unwrap())
            .unwrap_err()
            .to_string()
    };
    assert!(invalid(&data).contains("workflows[0].steps[0].who.command"));
    data["workflows"][0]["steps"][0]["who"]
        .as_object_mut()
        .unwrap()
        .remove("command");
    data["workflows"][0]["steps"][2]["kind"] = "In progress".into();
    assert!(invalid(&data).contains("needs a Done step"));
    data["workflows"][0]["steps"] = serde_json::Value::Array(vec![
        serde_json::json!({
            "name": "Duplicate name", "kind": "In progress"
        });
        51
    ]);
    assert!(invalid(&data).contains("at most 50 steps"));
}

#[test]
fn a_template_leaves_external_ticket_closure_with_its_source() {
    use crate::support::fake_source::{FakeSource, issue};
    use ticketd_core::{
        Status, TicketPatch,
        source::{Engine, RefreshOptions},
    };
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let initial = Template::read(
        br#"{
        "ticketd":"template","format":1,"name":"Bug type","version":1,"author":"A",
        "types":[{"name":"Bug"}]
    }"#,
    )
    .unwrap();
    let mut choice = TemplateChoice::default();
    apply(&mut workspace, &initial, &choice, "initial");
    let fake = FakeSource::default();
    let remote = issue(1, "External bug");
    {
        let mut store = fake.0.lock().unwrap();
        store.matching.push(1);
        store.issues.insert(1, remote);
    }
    let mut engine = Engine::new();
    engine.register_source(Box::new(fake.clone())).unwrap();
    let config = serde_json::json!({"repositories":["o/r"]});
    workspace
        .save_source(&engine, "fake", config.as_object().unwrap())
        .unwrap();
    workspace
        .refresh_sources(
            &engine,
            &RefreshOptions {
                ticket: None,
                now: None,
            },
        )
        .unwrap();
    let external = workspace
        .change_ticket(
            "T-KQ1",
            TicketPatch {
                ticket_type: Some(Some("Bug".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let calls = fake.0.lock().unwrap().connection_calls;
    choice.take.insert("Bug".into());
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    apply(&mut workspace, &template, &choice, "take");
    let current = workspace.show_ticket(&external.reference).unwrap();
    assert_eq!(current.source, external.source);
    assert_eq!(current.status, Status::Todo);
    assert_eq!(current.place.unwrap().step.name, "Triage");
    assert_eq!(fake.0.lock().unwrap().connection_calls, calls);
    assert!(
        workspace
            .change_ticket(
                &external.reference,
                TicketPatch {
                    status: Some(Status::Done),
                    ..Default::default()
                }
            )
            .is_err()
    );
}

#[test]
fn template_setup_survives_workspace_backup_and_restore() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let file = folder.path().join("backup.ticketd");
    let destination = folder.path().join("restored.sqlite3");
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let choice = TemplateChoice::default();
    apply(&mut workspace, &template, &choice, "apply");
    workspace.backup(&file).unwrap();
    Workspace::restore(&destination, &file).unwrap();
    let restored = Workspace::open(&destination).unwrap();
    assert_eq!(
        restored.ticket_type("Bug").unwrap().description,
        "Describe the issue."
    );
    assert!(
        restored
            .preview_template(&template, &choice)
            .unwrap()
            .added
            .is_empty()
    );
}

#[test]
fn undo_refuses_tickets_field_values_options_and_project_exclusions_using_template_parts() {
    use ticketd_core::{
        ProjectFieldEdit, SetupChange, SetupRequest, StepEntries, TicketPatch, TicketTagColor,
        TypeEntries,
    };

    for (change, expected) in [
        ("typed ticket", "Bug"),
        ("assigned ticket type", "Bug"),
        ("workflow step", "QA"),
        ("field settings", "Severity"),
        ("another type follows the Workflow", "QA"),
        ("another type asks for the field", "Severity"),
        ("ticket tag", "quality"),
        ("field value", "Severity"),
        ("field option", "Severity"),
        ("project exclusion", "Severity"),
        ("tag color", "quality"),
        ("workflow name", "QA"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let project = workspace
            .create_project("Studio", folder.path().to_str().unwrap())
            .unwrap();
        let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
        let used = apply(
            &mut workspace,
            &template,
            &TemplateChoice::default(),
            "added",
        );
        let severity = workspace
            .workspace_fields()
            .unwrap()
            .into_iter()
            .find(|field| field.name == "Severity")
            .unwrap();
        match change {
            "typed ticket" => {
                workspace
                    .create_ticket_with_patch(
                        "Bug found",
                        None,
                        None,
                        TicketPatch {
                            ticket_type: Some(Some("Bug".into())),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
            "assigned ticket type" => {
                let ordinary = workspace.create_ticket("Previously untyped").unwrap();
                workspace
                    .change_ticket(
                        &ordinary.reference,
                        TicketPatch {
                            ticket_type: Some(Some("Bug".into())),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
            "workflow step" => {
                let workflow = workspace
                    .workflows(None)
                    .unwrap()
                    .into_iter()
                    .find(|flow| flow.name == "QA")
                    .unwrap();
                let request = SetupRequest {
                    changes: vec![SetupChange::SaveStep {
                        workflow: workflow.id,
                        id: Some(workflow.steps[0].id.clone()),
                        entries: StepEntries {
                            name: Some("Investigate".into()),
                            ..Default::default()
                        },
                    }],
                    basis: None,
                    moves: Default::default(),
                };
                workspace.change_setup("step-changed", &request).unwrap();
            }
            "field settings" => {
                workspace
                    .edit_workspace_field(
                        &severity.id,
                        ProjectFieldEdit {
                            on_cards: Some(false),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
            "another type follows the Workflow" | "another type asks for the field" => {
                workspace
                    .change_setup(
                        "other-type",
                        &SetupRequest {
                            changes: vec![SetupChange::SaveType {
                                id: None,
                                entries: TypeEntries {
                                    name: Some("Other type".into()),
                                    ..Default::default()
                                },
                            }],
                            basis: None,
                            moves: Default::default(),
                        },
                    )
                    .unwrap();
                let other = workspace.ticket_type("Other type").unwrap();
                let setup = if change == "another type follows the Workflow" {
                    SetupChange::Follow {
                        ticket_type: other.id,
                        workflow: workspace.ticket_type("Bug").unwrap().workflow_id,
                    }
                } else {
                    SetupChange::SetTypeFields {
                        id: other.id,
                        field_ids: vec![severity.id.clone()],
                    }
                };
                workspace
                    .change_setup(
                        "other-use",
                        &SetupRequest {
                            changes: vec![setup],
                            basis: None,
                            moves: Default::default(),
                        },
                    )
                    .unwrap();
            }
            "ticket tag" => {
                let ticket = workspace.create_ticket("Tagged").unwrap();
                workspace.add_tag(&ticket.reference, "quality").unwrap();
            }
            "field value" => {
                // Give only the value, so no created type is itself in use.
                let field_file = ALL_PARTS.replace("\"fields\":[\"Severity\"],", "");
                let folder = tempfile::tempdir().unwrap();
                let mut field_workspace =
                    Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
                let template = Template::read(field_file.as_bytes()).unwrap();
                let id = apply(
                    &mut field_workspace,
                    &template,
                    &TemplateChoice::default(),
                    "only-field-use",
                );
                let ticket = field_workspace
                    .create_ticket_with_patch(
                        "With severity",
                        None,
                        None,
                        TicketPatch {
                            fields: [("Severity".into(), serde_json::json!("High"))].into(),
                            ..Default::default()
                        },
                    )
                    .unwrap();
                field_workspace
                    .change_ticket(
                        &ticket.reference,
                        TicketPatch {
                            fields: [("Severity".into(), serde_json::Value::Null)].into(),
                            ..Default::default()
                        },
                    )
                    .unwrap();
                assert!(
                    field_workspace
                        .undo_template("undo", &id)
                        .unwrap_err()
                        .to_string()
                        .contains(expected)
                );
                continue;
            }
            "field option" => {
                workspace
                    .edit_workspace_field_option(&severity.id, "High", Some("Urgent"), None)
                    .unwrap();
            }
            "project exclusion" => {
                workspace
                    .delete_project_field(&project.id, &severity.id)
                    .unwrap();
            }
            "tag color" => {
                let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
                let quality = vocabulary
                    .tags
                    .iter()
                    .find(|tag| tag.name == "quality")
                    .unwrap();
                workspace
                    .update_ticket_tag_color(&quality.id, TicketTagColor::Red)
                    .unwrap();
            }
            "workflow name" => {
                let id = workspace.ticket_type("Bug").unwrap().workflow_id.unwrap();
                let setup = ticketd_core::SetupRequest {
                    changes: vec![ticketd_core::SetupChange::SaveWorkflow {
                        id: Some(id),
                        from: None,
                        name: Some("Renamed".into()),
                        about: None,
                    }],
                    basis: None,
                    moves: Default::default(),
                };
                workspace.change_setup("renamed", &setup).unwrap();
            }
            _ => unreachable!(),
        }
        let token = workspace.change_token().unwrap();
        let error = workspace
            .undo_template("undo", &used)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(expected) || (expected == "QA" && error.contains("Renamed")),
            "{change}: {error}"
        );
        assert_eq!(workspace.change_token().unwrap(), token);
        assert!(workspace.active_workflow_guide().unwrap().is_some());
    }
}

#[test]
fn template_undo_clears_new_memberships_and_keeps_an_independent_same_named_tag() {
    use crate::support::sync_desks::Devices;
    use ticketd_core::TicketTagColor;

    let mut devices = Devices::new(&["Author", "Receiver", "Fresh"]);
    let author = &mut devices.workspaces[0];
    let group = author
        .create_ticket_tag_group("Team", &["release".into()])
        .unwrap();
    let release = author
        .ticket_tag_vocabulary()
        .unwrap()
        .tags
        .into_iter()
        .find(|tag| tag.name == "release")
        .unwrap();
    author
        .update_ticket_tag_color(&release.id, TicketTagColor::Purple)
        .unwrap();

    let template = Template::read(
        br#"{
        "ticketd":"template","format":1,"name":"Tags","version":1,"author":"A",
        "tags":[{"name":"release","color":"red","one_of":"Team"},
                {"name":"quality","color":"green","one_of":"Team"},
                {"name":"later","color":"orange"}]
    }"#,
    )
    .unwrap();
    let choice = TemplateChoice::default();
    let preview = author.preview_template(&template, &choice).unwrap();
    assert!(preview.existing.iter().any(|part| part.name == "release"));
    assert_eq!(preview.notices.len(), 1);
    let id = apply(author, &template, &choice, "apply");
    devices.sync(0);
    devices.sync(1);
    let receiver = &devices.workspaces[1];
    assert_eq!(
        receiver
            .ticket_tag_vocabulary()
            .unwrap()
            .tags
            .iter()
            .find(|tag| tag.name == "quality")
            .unwrap()
            .group_id
            .as_ref(),
        Some(&group.id)
    );

    let undone = devices.workspaces[0].undo_template("undo", &id).unwrap();
    assert_eq!(undone.notices, preview.notices);
    devices.sync(0);
    devices.sync(1);
    devices.sync(2);
    let vocabulary = devices.workspaces[0].ticket_tag_vocabulary().unwrap();
    assert_eq!(
        vocabulary.tags,
        [ticketd_core::TicketTag {
            color: TicketTagColor::Purple,
            ..release
        }]
    );
    for workspace in &devices.workspaces[1..] {
        let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
        let kept = vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == "release")
            .unwrap();
        assert_eq!(kept.group_id.as_ref(), Some(&group.id));
        assert_eq!(kept.color, TicketTagColor::Purple);
        for name in ["quality", "later"] {
            let appearance = vocabulary.tags.iter().find(|tag| tag.name == name).unwrap();
            assert!(appearance.group_id.is_none());
            assert_eq!(appearance.usage_count, 0);
        }
    }
}

#[test]
fn template_human_owners_and_instructions_survive_in_both_setup_scopes() {
    use ticketd_core::{StepAccess, StepStarts, StepWho, TemplateWriter};
    let template = Template::read(br#"{
        "ticketd":"template","format":1,"name":"Reviewing","version":1,"author":"A",
        "workflows":[{"name":"Reviewing","steps":[
            {"name":"Triage","kind":"Todo","start":true,"who":"you"},
            {"name":"Check","kind":"In progress","who":"holder"},
            {"name":"Delegated","kind":"In progress",
              "who":{"agent":"Folio","starts":"automatic","access":"edit","says":"Agent words"}},
            {"name":"Done","kind":"Done","who":"nobody"}
        ]}],
        "types":[{"name":"Report","workflow":"Reviewing"}],
        "instructions":[
            {"name":"Guide","read_for":"every ticket","body":"Check the source."},
            {"name":"Report notes","read_for":"Report","body":"Show the evidence."}
        ],
        "agents":[{"name":"Folio","role":"Checks reports","runs_with":"claude-code","instructions":"Agent profile"}]
    }"#).unwrap();
    for project_scope in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let choice = TemplateChoice {
            project: project_scope.then(|| {
                workspace
                    .create_project("Studio", folder.path().to_str().unwrap())
                    .unwrap()
                    .id
            }),
            ..Default::default()
        };
        let preview = workspace.preview_template(&template, &choice).unwrap();
        assert!(preview.added.iter().any(|part| part.name == "Folio"));
        assert!(
            workspace
                .use_template_as(
                    "agent-apply",
                    &template,
                    &choice,
                    &preview.basis,
                    TemplateWriter {
                        agent: Some("Folio"),
                        ..Default::default()
                    }
                )
                .is_err()
        );

        let used = apply(&mut workspace, &template, &choice, "person-apply");
        let workflow = workspace
            .workflows(choice.project.as_deref())
            .unwrap()
            .into_iter()
            .find(|workflow| workflow.name == "Reviewing")
            .unwrap();
        assert_eq!(workflow.project_id, choice.project);
        let owners = workflow
            .steps
            .iter()
            .map(|step| (step.name.as_str(), step.who.as_ref()))
            .collect::<Vec<_>>();
        assert_eq!(
            owners,
            [
                ("Triage", Some(&StepWho::You)),
                ("Check", Some(&StepWho::Holder)),
                (
                    "Delegated",
                    Some(&StepWho::Agent {
                        agent: workspace.find_agent("folio").unwrap().id,
                        starts: StepStarts::ByItself,
                        access: StepAccess::Read,
                        asks_for: Some(StepAccess::Edit),
                    })
                ),
                ("Done", Some(&StepWho::Nobody)),
            ]
        );
        assert_eq!(workflow.steps[2].says, "Agent words");
        assert_eq!(
            workspace.ticket_type("Report").unwrap().instructions,
            if project_scope {
                ""
            } else {
                "Show the evidence."
            }
        );
        let scope = choice.project.as_deref();
        assert_eq!(
            workspace
                .effective_workflow_guide(scope)
                .unwrap()
                .guide
                .unwrap()
                .body,
            "Check the source."
        );
        if project_scope {
            assert!(workspace.active_workflow_guide().unwrap().is_none());
        }
        assert!(
            workspace
                .undo_template_as(
                    "agent-undo",
                    &used,
                    TemplateWriter {
                        run: Some("synthetic-run"),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        workspace.undo_template("person-undo", &used).unwrap();
        assert!(
            workspace
                .effective_workflow_guide(scope)
                .unwrap()
                .guide
                .is_none()
        );
        assert!(
            workspace
                .workflows(scope)
                .unwrap()
                .iter()
                .all(|workflow| workflow.name != "Reviewing")
        );
        assert!(workspace.ticket_type("Report").is_err());
    }
}

#[test]
fn a_template_keeps_person_review_distinct_from_the_ticket_holders_step() {
    use ticketd_core::{Status, TicketPatch};

    for person in [true, false] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let data = serde_json::json!({
            "ticketd": "template", "format": 1, "name": "Reviewing", "version": 1, "author": "A",
            "workflows": [{"name": "Reviewing", "steps": [
                {"name": "Review", "kind": "In review", "start": true, "only_outcomes": true,
                 "who": if person { "you" } else { "holder" }, "on": {"Accept": "Done"}},
                {"name": "Done", "kind": "Done", "who": "nobody"}
            ]}],
            "types": [{"name": "Report", "workflow": "Reviewing"}]
        });
        let template = Template::read(&serde_json::to_vec(&data).unwrap()).unwrap();
        apply(
            &mut workspace,
            &template,
            &TemplateChoice::default(),
            "person-apply",
        );
        let ticket = workspace
            .create_ticket_with_patch(
                "Ready for review",
                None,
                None,
                TicketPatch {
                    ticket_type: Some(Some("Report".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(ticket.status, Status::InReview);
        let decision = workspace.change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::Done),
                editing_agent: Some("Folio".into()),
                ..Default::default()
            },
        );
        if person {
            assert!(decision.is_err());
            let still_reviewing = workspace.show_ticket(&ticket.reference).unwrap();
            assert_eq!(still_reviewing.status, Status::InReview);
            let finished = workspace
                .change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(Status::Done),
                        ..Default::default()
                    },
                )
                .unwrap();
            assert_eq!(finished.status, Status::Done);
        } else {
            assert_eq!(decision.unwrap().status, Status::Done);
        }
    }
}

const TAG_ONLY: &str = r#"{
    "ticketd":"template","format":1,"name":"QA tags","version":1,"author":"A",
    "tags":[{"name":"quality","color":"green","one_of":"Team"}]
}"#;

#[test]
fn an_offline_assignment_brings_back_a_synced_template_tags_appearance_after_undo() {
    assert_offline_assignment_survives_synced_undo(TAG_ONLY);
}

#[test]
fn undoing_a_synced_template_with_offline_tag_use_rejoins_without_review() {
    assert_offline_assignment_survives_synced_undo(ALL_PARTS);
}

fn assert_offline_assignment_survives_synced_undo(template: &str) {
    use crate::support::sync_desks::Devices;
    use ticketd_core::{TicketTagColor, sync::remote::RemoteKind};

    let mut devices = Devices::with_rollback_journal(&["Author", "Receiver", "Third"]);
    let author = &mut devices.workspaces[0];
    let team = author
        .create_ticket_tag_group("Team", &["release".into()])
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let template = Template::read(template.as_bytes()).unwrap();
    let id = apply(
        &mut devices.workspaces[0],
        &template,
        &TemplateChoice::default(),
        "apply",
    );
    devices.sync(0);
    devices.sync(1);

    let receiver = &mut devices.workspaces[1];
    let ticket = receiver.create_ticket("Check the release offline").unwrap();
    assert_eq!(
        receiver.add_tag(&ticket.reference, "quality").unwrap().tags,
        ["quality"]
    );
    devices.workspaces[0].undo_template("undo", &id).unwrap();
    devices.sync(0);
    assert!(
        devices.workspaces[0]
            .search_tags("quality", 1)
            .unwrap()
            .is_empty()
    );
    let appearances = |devices: &Devices| {
        devices
            .versions()
            .into_iter()
            .filter(|(key, _)| key.kind == RemoteKind::TicketTagAppearance)
            .collect::<Vec<_>>()
    };
    let before = appearances(&devices);
    devices.sync(1);

    for _ in 0..3 {
        for index in 0..3 {
            devices.sync(index);
        }
    }
    devices.workspaces[0] = devices.desks.launched_again("Author");
    devices.sync(0);

    for workspace in &devices.workspaces {
        let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
        assert!(vocabulary.groups.iter().any(|group| group.id == team.id));
        let tag = vocabulary
            .tags
            .iter()
            .find(|tag| tag.name == "quality")
            .unwrap();
        assert_eq!(tag.color, TicketTagColor::Green);
        assert_eq!(tag.group_id, None);
        assert_eq!(tag.usage_count, 1);
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            ["quality"]
        );
        let conflicts = workspace.sync_conflicts().unwrap();
        assert!(conflicts.is_empty(), "{conflicts:?}");
    }
    assert_eq!(appearances(&devices), before);
}

#[test]
fn undo_keeps_an_independently_created_tag_and_its_real_color_review() {
    use crate::support::sync_desks::Devices;
    use ticketd_core::{
        SyncKind, SyncValue, TicketTagColor,
        sync::{
            SyncChoice, SyncResolution,
            remote::{RemoteKey, RemoteKind},
        },
    };

    let mut devices = Devices::new(&["Author", "Receiver", "Third"]);
    let author = &mut devices.workspaces[0];
    author
        .create_ticket_tag_group("Team", &["release".into()])
        .unwrap();
    let independent = author
        .create_ticket_tag_group("Independent", &["anchor".into()])
        .unwrap();
    devices.sync(0);
    devices.sync(1);

    let receiver = &mut devices.workspaces[1];
    let owned = receiver
        .add_ticket_tag_to_group(&independent.id, "quality")
        .unwrap();
    receiver
        .update_ticket_tag_color(&owned.id, TicketTagColor::Purple)
        .unwrap();
    let ticket = receiver.create_ticket("Independent work").unwrap();
    receiver.add_tag(&ticket.reference, "quality").unwrap();

    let template = Template::read(TAG_ONLY.as_bytes()).unwrap();
    let id = apply(
        &mut devices.workspaces[0],
        &template,
        &TemplateChoice::default(),
        "apply",
    );
    devices.sync(0);
    devices.workspaces[0].undo_template("undo", &id).unwrap();
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 1);

    let receiver = &mut devices.workspaces[1];
    let review = receiver
        .sync_conflict(SyncKind::TicketTagAppearance, &owned.id)
        .unwrap();
    assert_eq!(review.fields.len(), 1);
    let field = &review.fields[0];
    assert_eq!(field.field, "color");
    assert_eq!(field.local, Some(SyncValue::Text("purple".into())));
    assert_eq!(field.remote, Some(SyncValue::Text("green".into())));
    receiver
        .resolve_sync_conflict(
            SyncKind::TicketTagAppearance,
            &owned.id,
            &[SyncResolution {
                field: field.field.clone(),
                detected_at: field.detected_at.clone(),
                choice: SyncChoice::Local,
            }],
        )
        .unwrap();
    devices.sync(1);

    let appearance = RemoteKey::new(RemoteKind::TicketTagAppearance, &owned.id);
    let before = devices.versions()[&appearance].clone();
    for _ in 0..3 {
        for index in 0..3 {
            devices.sync(index);
        }
    }
    assert_eq!(devices.versions()[&appearance], before);

    for workspace in &devices.workspaces {
        let vocabulary = workspace.ticket_tag_vocabulary().unwrap();
        let tag = vocabulary
            .tags
            .iter()
            .find(|tag| tag.id == owned.id)
            .unwrap();
        assert_eq!(tag.color, TicketTagColor::Purple);
        assert_eq!(tag.group_id.as_deref(), Some(independent.id.as_str()));
        assert_eq!(tag.usage_count, 1);
        assert_eq!(
            workspace.show_ticket(&ticket.reference).unwrap().tags,
            ["quality"]
        );
        let conflicts = workspace.sync_conflicts().unwrap();
        assert!(conflicts.is_empty(), "{conflicts:?}");
    }
}

const NOTES: &str = r#"{
    "ticketd":"template","format":1,"name":"Reports","version":1,"author":"A",
    "types":[{"name":"Report"}],
    "instructions":[{"name":"Report notes","read_for":"Report","body":"Show the evidence."}]
}"#;

#[allow(clippy::unwrap_used)]
fn report_in(workspace: &mut Workspace, project: Option<&str>) -> String {
    workspace
        .create_ticket_with_patch(
            "Weekly report",
            project,
            None,
            ticketd_core::TicketPatch {
                ticket_type: Some(Some("Report".into())),
                ..Default::default()
            },
        )
        .unwrap()
        .reference
}

#[allow(clippy::unwrap_used)]
fn words(workspace: &mut Workspace, reference: &str) -> Option<String> {
    workspace.show_ticket(reference).unwrap().type_instructions
}

#[test]
fn a_projects_template_instructions_reach_only_its_tickets() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let mut project = |name: &str| {
        let path = folder.path().join(name);
        std::fs::create_dir(&path).unwrap();
        workspace
            .create_project(name, path.to_str().unwrap())
            .unwrap()
            .id
    };
    let studio = project("Studio");
    let elsewhere = project("Elsewhere");
    let template = Template::read(NOTES.as_bytes()).unwrap();
    let choice = TemplateChoice {
        project: Some(studio.clone()),
        ..Default::default()
    };
    let used = apply(&mut workspace, &template, &choice, "apply");
    let tickets = [Some(&studio), Some(&elsewhere), None]
        .map(|id| report_in(&mut workspace, id.map(|id| id.as_str())));
    let expected = [Some("Show the evidence.".to_owned()), None, None];
    assert_eq!(
        tickets
            .each_ref()
            .map(|ticket| words(&mut workspace, ticket)),
        expected
    );

    let backup = folder.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let mut restored = Workspace::open(&backup).unwrap();
    assert_eq!(
        tickets
            .each_ref()
            .map(|ticket| words(&mut restored, ticket)),
        expected
    );
    let export = workspace.export().unwrap().to_string();
    assert!(export.contains("project_instructions") && export.contains("Show the evidence."));

    // A used type keeps the template.
    assert!(workspace.undo_template("used", &used).is_err());
}

#[test]
fn a_projects_template_instructions_sync_and_leave_with_undo() {
    use crate::support::sync_desks::Devices;

    let folder = tempfile::tempdir().unwrap();
    let mut devices = Devices::new(&["Author", "Receiver"]);
    let studio = devices.workspaces[0]
        .create_project("Studio", folder.path().to_str().unwrap())
        .unwrap()
        .id;
    let template = Template::read(NOTES.as_bytes()).unwrap();
    let choice = TemplateChoice {
        project: Some(studio.clone()),
        ..Default::default()
    };
    let used = apply(&mut devices.workspaces[0], &template, &choice, "apply");
    devices.sync(0);
    devices.sync(1);
    let receiver = &mut devices.workspaces[1];
    let ticket = report_in(receiver, Some(&studio));
    assert_eq!(
        words(receiver, &ticket).as_deref(),
        Some("Show the evidence.")
    );
    let loose = report_in(receiver, None);
    assert_eq!(words(receiver, &loose), None);

    // The receiver's tickets stay there, so the author can still take the template back.
    devices.workspaces[0].undo_template("undo", &used).unwrap();
    // A type made again under the same name starts without the old words.
    let author = &mut devices.workspaces[0];
    let preview = author
        .preview_template(
            &Template::read(
                br#"{"ticketd":"template","format":1,"name":"Bare","version":1,"author":"A",
                    "types":[{"name":"Report"}]}"#,
            )
            .unwrap(),
            &choice,
        )
        .unwrap();
    assert!(preview.added.iter().any(|entry| entry.name == "Report"));
    author
        .use_template(
            "bare",
            &Template::read(
                br#"{"ticketd":"template","format":1,"name":"Bare","version":1,"author":"A",
                    "types":[{"name":"Report"}]}"#,
            )
            .unwrap(),
            &choice,
            &preview.basis,
        )
        .unwrap();
    let ticket = report_in(author, Some(&studio));
    assert_eq!(words(author, &ticket), None);
}

#[test]
fn undo_follows_what_an_automation_refers_to_and_not_the_words_in_it() {
    use ticketd_core::{
        AutomationDefinition, Check, NotifyTarget, Step, StepAction, StepChange, Trigger,
    };

    let notify = |text: &str| Step {
        id: "notify".into(),
        action: StepAction::Notify {
            text: text.into(),
            opens: NotifyTarget::Ticket,
            on_failure: None,
        },
    };
    let nested = |change: StepChange| Step {
        id: "if".into(),
        action: StepAction::If {
            checks: vec![Check::Tag {
                tag: "unrelated".into(),
                has: true,
            }],
            yes: Vec::new(),
            no: vec![Step {
                id: "change".into(),
                action: StepAction::ChangeTicket {
                    change: Some(change),
                    on_failure: None,
                },
            }],
        },
    };
    let by_hand = |name: &str, steps: Vec<Step>| AutomationDefinition {
        name: name.into(),
        trigger: Some(Trigger::ByHand),
        conditions: Vec::new(),
        steps,
    };
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();

    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let used = apply(
        &mut workspace,
        &template,
        &TemplateChoice::default(),
        "added",
    );
    for text in ["Bug", "quality", "Severity", "Triage"] {
        workspace
            .create_automation(by_hand(text, vec![notify(text)]))
            .unwrap();
    }
    workspace.undo_template("undo", &used).unwrap();

    for reference in ["type", "tag"] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let used = apply(
            &mut workspace,
            &template,
            &TemplateChoice::default(),
            "added",
        );
        let change = if reference == "type" {
            StepChange::SetTicketType {
                ticket_type: workspace.ticket_type("Bug").unwrap().id,
            }
        } else {
            StepChange::AddTag {
                tag: "quality".into(),
            }
        };
        workspace
            .create_automation(by_hand("Genuine", vec![nested(change)]))
            .unwrap();
        let error = workspace
            .undo_template("undo", &used)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(if reference == "type" {
                "Bug"
            } else {
                "quality"
            }),
            "{error}"
        );
        assert!(workspace.ticket_type("Bug").is_ok());
    }
}

#[test]
fn a_template_undone_in_one_place_can_be_added_in_another() {
    for (first, second) in [(None, Some(())), (Some(()), None)] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
        let project = workspace
            .create_project("Studio", folder.path().to_str().unwrap())
            .unwrap();
        let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
        let place = |project_only: Option<()>| TemplateChoice {
            project: project_only.map(|()| project.id.clone()),
            ..Default::default()
        };
        let used = apply(&mut workspace, &template, &place(first), "first");
        workspace.undo_template("undo", &used).unwrap();
        apply(&mut workspace, &template, &place(second), "second");

        // The removed field cannot come back beside the one that has its name now.
        let restored = match second {
            Some(()) => workspace.restore_workspace_field("Severity"),
            None => workspace.restore_project_field(&project.id, "Severity"),
        };
        assert!(restored.unwrap_err().to_string().contains("already"));
    }
}
