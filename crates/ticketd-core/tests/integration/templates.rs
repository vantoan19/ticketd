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
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let choice = TemplateChoice::default();
    let preview = workspace.preview_template(&template, &choice).unwrap();
    assert!(preview.unavailable.iter().any(|part| part.name == "Folio"));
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
    workspace.create_ticket("Change after preview").unwrap();
    assert!(matches!(
        workspace
            .use_template("stale", &template, &choice, &preview.basis)
            .unwrap(),
        TemplateApply::Review(_)
    ));
    assert!(workspace.ticket_type("Bug").is_err());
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
fn failure_during_the_last_template_write_rolls_back_previous_parts() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let template = Template::read(ALL_PARTS.as_bytes()).unwrap();
    let choice = TemplateChoice::default();
    let other = rusqlite::Connection::open(path).unwrap();
    other
        .execute_batch(
            "CREATE TRIGGER refuse_template_document BEFORE INSERT ON documents
         BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )
        .unwrap();
    let preview = workspace.preview_template(&template, &choice).unwrap();
    let before = workspace.change_token().unwrap();
    assert!(
        workspace
            .use_template("failed", &template, &choice, &preview.basis)
            .unwrap_err()
            .to_string()
            .contains("simulated failure")
    );
    assert_eq!(workspace.change_token().unwrap(), before);
    assert!(workspace.ticket_type("Bug").is_err());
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
            .tags
            .iter()
            .all(|tag| tag.name != "quality")
    );
    other
        .execute_batch("DROP TRIGGER refuse_template_document")
        .unwrap();
    apply(&mut workspace, &template, &choice, "failed");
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
    assert_eq!(
        receiver
            .active_workflow_guide()
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("How to review")
    );
    assert!(receiver.undo_template("remote-undo", &id).is_err());
}
