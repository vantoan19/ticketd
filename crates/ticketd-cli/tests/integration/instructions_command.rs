use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use ticketd_core::{
    Document, DocumentPatch, InstructionMode, InstructionTopic, RecordKind, Workspace,
    WriteRequest, WriteResult,
};

#[allow(clippy::unwrap_used)]
fn invoke(workspace: &Path, args: &[&str]) -> Output {
    invoke_from(workspace, workspace.parent().unwrap(), args)
}

#[allow(clippy::unwrap_used)]
fn invoke_from(workspace: &Path, directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(directory)
        .env("TICKETD_TEST_WORKSPACE", workspace)
        .output()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn run(workspace: &Path, args: &[&str]) -> String {
    run_from(workspace, workspace.parent().unwrap(), args)
}

#[allow(clippy::unwrap_used)]
fn run_from(workspace: &Path, directory: &Path, args: &[&str]) -> String {
    let output = invoke_from(workspace, directory, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_empty_workspace_has_no_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");

    assert_eq!(
        run(&workspace, &["instructions"]),
        "No instructions in this Workspace.\n"
    );
}

#[allow(clippy::panic, clippy::unwrap_used)]
fn write_instructions(
    workspace: &mut Workspace,
    request: WriteRequest,
    patch: DocumentPatch,
) -> Document {
    let WriteResult::Document(document) = workspace.write(None, request).unwrap() else {
        panic!("expected an instructions Document");
    };
    workspace.change_document(&document.id, patch).unwrap()
}

#[test]
fn portable_instructions_export_keeps_project_choices_and_frozen_chat_guides() {
    use ticketd_core::{ChatSubmissionIntent, NewChat, ProjectWorkflowGuideChoice};

    let guide_title = "Workflow guide";
    let original_guide_body = "Follow the Workflow guide.\n\n- Run smoke tests.";
    let updated_guide_body = "Updated Workflow guide.";
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let checkout = directory.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Website", checkout.to_str().unwrap())
        .unwrap();
    let guide = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch {
            title: Some(Some(guide_title.into())),
            body: Some(original_guide_body.into()),
            ..Default::default()
        },
    );
    let topic = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Files,
            "Save release screenshots.",
            InstructionMode::Replace,
        )
        .unwrap();
    let new_chat = || NewChat {
        title: None,
        harness: "codex".into(),
        execution_folder: checkout.to_str().unwrap().into(),
        folder_managed: false,
        links: vec![],
    };
    let make_chat = |workspace: &mut Workspace| {
        let chat = workspace.create_chat(None, new_chat()).unwrap();
        let input = workspace
            .save_chat_input(None, &chat.id, "A private conversation.")
            .unwrap();
        workspace
            .record_chat_submission(&chat.id, &input.id, &chat.id, ChatSubmissionIntent::NewTurn)
            .unwrap();
        chat.id
    };
    workspace
        .choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    let no_guide = make_chat(&mut workspace);
    workspace
        .choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(guide.id.clone()),
        )
        .unwrap();
    let with_guide = make_chat(&mut workspace);
    workspace
        .change_document(
            &guide.id,
            DocumentPatch {
                body: Some(updated_guide_body.into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace.set_document_trashed(&guide.id, true).unwrap();
    workspace.set_document_trashed(&topic.id, true).unwrap();
    workspace.set_project_archived(&project.id, true).unwrap();
    let workspace_absence = make_chat(&mut workspace);
    let pending = workspace.create_chat(None, new_chat()).unwrap();
    let ordinary = workspace
        .create_document(None, "An unrelated Document.")
        .unwrap();
    drop(workspace);

    let output = directory.path().to_str().unwrap();
    let result: Value = serde_json::from_str(&run(
        &path,
        &["export-markdown", "--instructions", "--output", output],
    ))
    .unwrap();
    assert_eq!(result["status"], "complete");
    let bundle = Path::new(result["directory"].as_str().unwrap());
    let manifest = std::fs::read_to_string(bundle.join("manifest.json")).unwrap();
    let saved: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(saved["directory"], ".");
    let records = &saved["instructions"];
    let scope = &records["projects"][0];
    assert_eq!(scope["id"], project.id);
    assert_eq!(scope["archived"], true);
    assert_eq!(scope["workflow_guide_mode"], "none");
    assert_eq!(scope["trashed_workflow_guide_id"], guide.id);
    let documents = records["documents"].as_array().unwrap();
    let guide_document = documents
        .iter()
        .find(|record| record["id"] == guide.id)
        .unwrap();
    assert_eq!(guide_document["title"], guide_title);
    assert_eq!(guide_document["body"], updated_guide_body);
    assert_eq!(guide_document["role"], "workflow_guide");
    let instructions = documents
        .iter()
        .find(|record| record["id"] == topic.id)
        .unwrap();
    assert_eq!(instructions["project_id"], project.id);
    assert_eq!(instructions["instruction_mode"], "replace");
    assert_eq!(instructions["role"], "files");
    assert_eq!(instructions["trashed"], true);
    assert_eq!(instructions["body"], "Save release screenshots.");
    let chats = records["chats"].as_array().unwrap();
    assert_eq!(chats.len(), 3);
    assert!(chats.iter().all(|chat| chat["id"] != pending.id));
    let frozen = &chats.iter().find(|chat| chat["id"] == with_guide).unwrap()["workflow_guide"];
    assert_eq!(frozen["title"], guide_title);
    assert_eq!(frozen["markdown"], original_guide_body);
    assert_eq!(frozen["project_id"], project.id);
    let absence = &chats.iter().find(|chat| chat["id"] == no_guide).unwrap()["workflow_guide"];
    assert_eq!(absence["kind"], "project_none");
    assert_eq!(absence["project_id"], project.id);
    let absence = chats
        .iter()
        .find(|chat| chat["id"] == workspace_absence)
        .unwrap();
    assert_eq!(absence.get("workflow_guide"), Some(&Value::Null));

    let markdown = std::fs::read_to_string(bundle.join("content.md")).unwrap();
    assert_eq!(
        markdown
            .lines()
            .filter_map(|line| line.strip_prefix("## "))
            .collect::<Vec<_>>(),
        [
            "Workspace Agent guide",
            "Project Agent guide choices",
            "Instruction Documents",
            "Frozen Chat Agent guides",
        ]
    );
    for expected in [
        "Website",
        "### Workflow guide (in Trash)",
        "\nWorkflow guide\n",
        updated_guide_body,
        original_guide_body,
        "Save release screenshots.",
    ] {
        assert!(markdown.contains(expected), "{markdown}");
    }
    for private in [
        "A private conversation.",
        "An unrelated Document.",
        &ordinary.id,
        checkout.to_str().unwrap(),
    ] {
        assert!(!manifest.contains(private));
        assert!(!markdown.contains(private));
    }
    assert!(
        !invoke(
            &path,
            &[
                "export-markdown",
                "--instructions",
                "--ticket",
                "T-KQ1",
                "--output",
                output
            ],
        )
        .status
        .success()
    );
}

#[test]
fn the_overview_prints_the_guide_then_the_topics_agents_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let body = "## Ticket types\n\n- **Bug**: something that stopped working.\n";
    write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch {
            title: Some(Some("Everyday workflow".to_owned())),
            body: Some(body.to_owned()),
            ..DocumentPatch::default()
        },
    );
    for topic in [InstructionTopic::Updates, InstructionTopic::Tickets] {
        workspace
            .write(None, WriteRequest::CreateTopicInstructions { topic })
            .unwrap();
    }
    let WriteResult::Document(files) = workspace
        .write(
            None,
            WriteRequest::CreateTopicInstructions {
                topic: InstructionTopic::Files,
            },
        )
        .unwrap()
    else {
        panic!("expected file instructions");
    };
    workspace.set_document_trashed(&files.id, true).unwrap();
    drop(workspace);

    let text = run(&path, &["instructions"]);
    let (header, content) = text.split_once("\n\n").unwrap();
    assert!(
        header.starts_with("Everyday workflow · the agent guide in use · saved "),
        "{header}"
    );
    assert_eq!(
        content,
        format!(
            "{body}\nInstructions for specific work: tickets, updates\nRead one with: ticketd instructions <topic>\n"
        )
    );
}

#[test]
fn an_unwritten_topic_has_no_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");

    assert_eq!(
        run(&workspace, &["instructions", "files"]),
        "No instructions for files.\n"
    );
}

#[test]
fn plain_topic_reads_infer_the_checkout_but_json_reads_require_explicit_project_scope() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let checkout = dir.path().join("checkout");
    let nested = checkout.join("src");
    std::fs::create_dir_all(&nested).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Field work", checkout.to_str().unwrap())
        .unwrap();
    let baseline = write_instructions(
        &mut workspace,
        WriteRequest::CreateTopicInstructions {
            topic: InstructionTopic::Tickets,
        },
        DocumentPatch {
            body: Some("Include a summary.".to_owned()),
            ..DocumentPatch::default()
        },
    );
    let instructions = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Tickets,
            "Add a field report.",
            InstructionMode::Append,
        )
        .unwrap();

    let text = run_from(&path, &nested, &["instructions", "tickets"]);
    assert!(text.contains("Field work"), "{text}");
    let (baseline_body, project_body) = text.split_once("Add a field report.").unwrap();
    assert!(baseline_body.contains("Include a summary."), "{text}");
    assert!(baseline_body.contains("takes precedence"), "{text}");
    assert_eq!(project_body, "\n");
    assert_eq!(
        run_from(&path, &nested, &["instructions", "tickets", "--workspace"]),
        run(&path, &["instructions", "tickets"])
    );

    let implicit = run_from(&path, &nested, &["instructions", "tickets", "--json"]);
    assert_eq!(
        serde_json::from_str::<Value>(&implicit).unwrap()["id"],
        baseline.id
    );
    let explicit = read_json(&path, &["tickets", "--project", &project.id]);
    assert_eq!(explicit["id"], instructions.id);
    assert_eq!(explicit["instruction_mode"], "append");
    assert!(explicit["revision"].is_string());
    let settings = read_json(&path, &["--project", &project.id]);
    let tickets = &settings["topics"][0];
    assert_eq!(tickets["topic"], "tickets");
    assert_eq!(tickets["instruction_mode"], "append");
    assert_eq!(tickets["document"]["id"], instructions.id);
}

#[test]
fn topic_instructions_are_available_without_a_guide_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let body = "- Post an **Update** when you start.\n- Link the ticket you mean.\n";
    write_instructions(
        &mut workspace,
        WriteRequest::CreateTopicInstructions {
            topic: InstructionTopic::Updates,
        },
        DocumentPatch {
            body: Some(body.to_owned()),
            ..DocumentPatch::default()
        },
    );
    drop(workspace);

    assert_eq!(
        run(&path, &["instructions"]),
        "No agent guide in use.\n\nInstructions for specific work: updates\nRead one with: ticketd instructions <topic>\n"
    );
    let text = run(&path, &["instructions", "updates"]);
    let (header, content) = text.split_once('\n').unwrap();
    assert!(header.starts_with("Instructions for updates · saved "));
    assert_eq!(content, body);
}

#[test]
fn an_unknown_topic_names_the_six_choices() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");

    let output = invoke(&workspace, &["instructions", "reporting"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("unknown instructions topic 'reporting'; use tickets, updates, documents, files, evidence, plans, whiteboards or today")
    );
    assert!(!workspace.exists());
}

#[test]
fn asking_for_instructions_about_designs_names_the_guide() {
    let dir = tempfile::tempdir().unwrap();
    let output = invoke(
        &dir.path().join("workspace.sqlite3"),
        &["instructions", "design"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("`ticketd skills get design`"));
}

#[allow(clippy::unwrap_used)]
fn read_json(workspace: &Path, selector: &[&str]) -> Value {
    let mut args = vec!["instructions", "--json"];
    args.extend_from_slice(selector);
    serde_json::from_str(&run(workspace, &args)).unwrap()
}

#[allow(clippy::unwrap_used)]
fn edit_args<'a>(current: &'a Value, file: &'a str) -> Vec<&'a str> {
    vec![
        "instructions",
        "edit",
        current["id"].as_str().unwrap(),
        "--expected-revision",
        current["revision"].as_str().unwrap(),
        "--body-file",
        file,
    ]
}

fn command_refused(workspace: &Path, args: &[&str], message: &str) {
    let output = invoke(workspace, args);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && error.contains(message),
        "{args:?}: {error}"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn editing_the_guide_in_use_preserves_markdown_identity_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let file = dir.path().join("guide.md");
    let mut workspace = Workspace::open(&path).unwrap();
    let original = "  # Starting guide\n\n";
    let guide = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch {
            body: Some(original.to_owned()),
            ..DocumentPatch::default()
        },
    );
    let new_body = "# A revised guide\r\n\r\n- Keep the café open.\r\n\r\n";
    std::fs::write(&file, new_body).unwrap();

    let current = read_json(&path, &[]);
    assert_eq!(current["id"], guide.id);
    assert_eq!(current["body"], original);
    let args = edit_args(&current, file.to_str().unwrap());
    let saved: Value = serde_json::from_str(&run(&path, &args)).unwrap();
    assert_eq!(saved["id"], current["id"]);
    assert_eq!(saved["title"], current["title"]);
    assert_eq!(saved["body"], new_body);
    assert_ne!(saved["revision"], current["revision"]);
    assert_eq!(read_json(&path, &[]), saved);
    assert!(run(&path, &["instructions"]).contains("A revised guide"));
    let version = workspace.versions(RecordKind::Document, &guide.id).unwrap()[0].id;
    assert_eq!(workspace.version(version).unwrap().body, original);

    command_refused(&path, &args, "was changed elsewhere");
}

#[test]
fn an_automation_can_edit_topic_instructions_from_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let topic = write_instructions(
        &mut workspace,
        WriteRequest::CreateTopicInstructions {
            topic: InstructionTopic::Updates,
        },
        DocumentPatch::default(),
    );
    let current = read_json(&path, &["updates"]);
    let mut args = edit_args(&current, "-");
    args.extend(["--topic", "updates"]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .env("TICKETD_TEST_WORKSPACE", &path)
        .env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, "test-run")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let body = "One update per completed step.";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(saved["id"], topic.id);
    assert_eq!(saved["title"], current["title"]);
    assert_eq!(saved["body"], body);
    assert_eq!(read_json(&path, &["updates"]), saved);
    assert!(run(&path, &["instructions", "updates"]).ends_with(&format!("{body}\n")));

    workspace.set_document_trashed(&topic.id, true).unwrap();
    assert!(read_json(&path, &["updates"]).is_null());
    let mut args = edit_args(&saved, "-");
    args.extend(["--topic", "updates"]);
    command_refused(&path, &args, "instruction target is missing or has changed");
}

#[test]
fn a_changed_guide_selection_requires_a_fresh_read_and_an_explicit_id_can_edit_an_inactive_guide() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let file = dir.path().join("guide.md");
    let mut workspace = Workspace::open(&path).unwrap();
    let first = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch::default(),
    );
    let second = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch::default(),
    );
    let prior = read_json(&path, &[]);
    std::fs::write(&file, "Revised inactive guide").unwrap();
    let args = edit_args(&prior, file.to_str().unwrap());
    workspace
        .write(
            None,
            WriteRequest::ChooseWorkflowGuide {
                id: Some(second.id.clone()),
            },
        )
        .unwrap();

    command_refused(&path, &args, "instruction target is missing or has changed");
    assert_eq!(workspace.show_document(&first.id).unwrap().body, first.body);
    assert_eq!(
        workspace.show_document(&second.id).unwrap().body,
        second.body
    );

    let current = read_json(&path, &["--guide", &first.id]);
    let mut args = edit_args(&current, file.to_str().unwrap());
    args.push("--guide");
    run(&path, &args);
    assert_eq!(
        read_json(&path, &["--guide", &first.id])["body"],
        "Revised inactive guide"
    );
    assert_eq!(read_json(&path, &[])["id"], second.id);

    workspace.set_document_trashed(&first.id, true).unwrap();
    command_refused(&path, &args, "is in trash");
}

#[test]
fn an_absent_topic_or_an_ordinary_document_cannot_be_edited_as_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let file = dir.path().join("instructions.md");
    let mut workspace = Workspace::open(&path).unwrap();
    let ordinary = workspace
        .create_document(Some("Notes"), "Keep these")
        .unwrap();
    let current = serde_json::json!({ "id": ordinary.id, "revision": "revision" });
    std::fs::write(&file, "A replacement").unwrap();

    assert!(read_json(&path, &[]).is_null());
    assert!(read_json(&path, &["files"]).is_null());
    let mut args = edit_args(&current, file.to_str().unwrap());
    args.extend(["--topic", "files"]);
    command_refused(&path, &args, "instruction target is missing or has changed");
    let mut args = edit_args(&current, file.to_str().unwrap());
    args.push("--guide");
    command_refused(&path, &args, "is not an agent guide");
    assert_eq!(
        workspace.show_document(&ordinary.id).unwrap().body,
        ordinary.body
    );
}

#[test]
fn the_json_write_command_keeps_instruction_actions_in_settings() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");
    let file = dir.path().join("request.json");
    for request in [
        serde_json::json!({ "operation": "create_workflow_guide" }),
        serde_json::json!({ "operation": "create_topic_instructions", "topic": "tickets" }),
        serde_json::json!({ "operation": "create_project_topic_instructions", "project_id": "project", "topic": "tickets", "body": "New instructions", "mode": "append" }),
        serde_json::json!({ "operation": "set_project_topic_mode", "project_id": "project", "topic": "tickets", "mode": "replace" }),
        serde_json::json!({ "operation": "choose_project_workflow_guide", "project_id": "project", "choice": { "mode": "none" } }),
        serde_json::json!({ "operation": "choose_workflow_guide", "id": null }),
        serde_json::json!({ "operation": "stop_workflow_guide", "id": "guide" }),
        serde_json::json!({ "operation": "duplicate_workflow_guide", "id": "guide" }),
        serde_json::json!({ "operation": "trash_workflow_guide", "id": "guide" }),
        serde_json::json!({ "operation": "undo_trash_workflow_guide", "id": "guide", "was_active": true }),
        serde_json::json!({ "operation": "resolve_sync_conflict", "kind": "workspace_instructions", "id": "setting", "resolutions": [] }),
    ] {
        std::fs::write(&file, request.to_string()).unwrap();
        let output = invoke(&workspace, &["write", file.to_str().unwrap()]);
        assert!(!output.status.success(), "{request}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("manage Workspace instructions in Settings"),
            "{}",
            String::from_utf8_lossy(&output.stderr),
        );
    }
    assert_eq!(
        run(&workspace, &["instructions"]),
        "No instructions in this Workspace.\n"
    );
}

#[test]
fn changing_documents_from_the_cli_keeps_instruction_text_in_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let request = dir.path().join("change.json");
    let file = request.to_str().unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let guide = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch::default(),
    );
    let topic = write_instructions(
        &mut workspace,
        WriteRequest::CreateTopicInstructions {
            topic: InstructionTopic::Files,
        },
        DocumentPatch::default(),
    );
    let document = workspace
        .create_document(Some("Ordinary Document"), "Ordinary body")
        .unwrap();

    let project = workspace
        .create_project("Field work", dir.path().to_str().unwrap())
        .unwrap();
    let project_topic = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Files,
            "Keep the field attachments.",
            InstructionMode::Append,
        )
        .unwrap();

    for instruction in [guide, topic, project_topic] {
        std::fs::write(
            &request,
            serde_json::json!({
                "operation": "change_document",
                "id": instruction.id,
                "patch": { "body": "Agent edit" }
            })
            .to_string(),
        )
        .unwrap();
        for command in [
            vec![
                "document",
                "change",
                &instruction.id,
                "--body",
                "Agent edit",
            ],
            vec![
                "document",
                "change",
                &instruction.id,
                "--body",
                "Agent edit",
                "--request-id",
                "change",
            ],
            vec!["write", file],
        ] {
            let output = invoke(&path, &command);
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{command:?} succeeded");
            assert!(
                error.contains("manage Workspace instructions in Settings"),
                "{error}"
            );
        }
        assert_eq!(
            workspace.show_document(&instruction.id).unwrap().body,
            instruction.body
        );

        workspace
            .change_document(
                &instruction.id,
                DocumentPatch {
                    body: Some("A person's edit".into()),
                    ..DocumentPatch::default()
                },
            )
            .unwrap();
        let version = workspace
            .versions(RecordKind::Document, &instruction.id)
            .unwrap()[0]
            .id;
        std::fs::write(
            &request,
            serde_json::json!({ "operation": "restore_version", "id": version }).to_string(),
        )
        .unwrap();
        let output = invoke(&path, &["write", file]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains("manage Workspace instructions in Settings"),
            "{error}"
        );
        assert_eq!(
            workspace.show_document(&instruction.id).unwrap().body,
            "A person's edit"
        );

        run(&path, &["document", "trash", &instruction.id]);
        assert!(workspace.show_document(&instruction.id).unwrap().trashed);
        run(&path, &["document", "restore", &instruction.id]);
        assert!(!workspace.show_document(&instruction.id).unwrap().trashed);
        assert!(workspace.active_workflow_guide().unwrap().is_none());
    }

    std::fs::write(
        &request,
        serde_json::json!({
            "operation": "change_document",
            "id": document.id,
            "patch": { "body": "JSON edit" }
        })
        .to_string(),
    )
    .unwrap();
    run(&path, &["write", file, "--request-id", "ordinary-write"]);
    assert_eq!(
        workspace.show_document(&document.id).unwrap().body,
        "JSON edit"
    );
    run(
        &path,
        &["document", "change", &document.id, "--body", "Direct edit"],
    );
    assert_eq!(
        workspace.show_document(&document.id).unwrap().body,
        "Direct edit"
    );
}

#[test]
fn a_project_topic_create_replays_and_reports_an_occupied_trashed_slot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Field work", dir.path().to_str().unwrap())
        .unwrap();
    let file = dir.path().join("instructions.md");
    std::fs::write(&file, "  Keep the field notes.\n").unwrap();
    let create = [
        "instructions",
        "create",
        "--topic",
        "files",
        "--project",
        &project.id,
        "--body-file",
        file.to_str().unwrap(),
    ];
    let mut retryable = create.to_vec();
    retryable.extend(["--request-id", "create-files-instructions"]);

    let first = run(&path, &retryable);
    let saved: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(saved["body"], "  Keep the field notes.\n");
    assert_eq!(saved["instruction_mode"], "append");
    assert_eq!(saved["project_id"], project.id);
    assert_eq!(run(&path, &retryable), first);
    let id = saved["id"].as_str().unwrap();
    command_refused(&path, &create, id);

    run(&path, &["document", "trash", id]);
    let slot = read_json(&path, &["files", "--project", &project.id]);
    assert_eq!(slot["id"], id);
    assert_eq!(slot["trashed"], true);
    assert!(slot["revision"].is_string());
    command_refused(&path, &create, "restore it instead");
    assert!(read_json(&path, &["files"]).is_null());
    let plain = run(&path, &["instructions", "files", "--project", &project.id]);
    assert!(plain.contains("No instructions for files."), "{plain}");
}

#[test]
fn a_guarded_project_edit_changes_body_and_mode_and_a_standalone_mode_change_keeps_body() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Field work", dir.path().to_str().unwrap())
        .unwrap();
    let baseline = write_instructions(
        &mut workspace,
        WriteRequest::CreateTopicInstructions {
            topic: InstructionTopic::Tickets,
        },
        DocumentPatch {
            body: Some("Include the Workspace baseline.".to_owned()),
            ..DocumentPatch::default()
        },
    );
    workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Tickets,
            "Write a report.",
            InstructionMode::Append,
        )
        .unwrap();
    let selector = ["tickets", "--project", project.id.as_str()];
    let current = read_json(&path, &selector);
    let draft = dir.path().join("edit.md");
    std::fs::write(&draft, "Write a field report.\n").unwrap();
    let mut edit = edit_args(&current, draft.to_str().unwrap());
    edit.extend(["--topic", "tickets"]);
    command_refused(&path, &edit, "instruction target is missing or has changed");
    edit.extend(["--project", &project.id, "--mode", "replace"]);
    let saved: Value = serde_json::from_str(&run(&path, &edit)).unwrap();
    assert_eq!(saved["id"], current["id"]);
    assert_eq!(saved["body"], "Write a field report.\n");
    assert_eq!(saved["instruction_mode"], "replace");
    assert_ne!(saved["revision"], current["revision"]);
    command_refused(&path, &edit, "was changed elsewhere");
    assert_eq!(read_json(&path, &["tickets"])["body"], baseline.body);

    let replaced = run(&path, &["instructions", "tickets"]);
    assert!(
        replaced.contains("replaces Workspace instructions"),
        "{replaced}"
    );
    assert!(replaced.contains("Write a field report."), "{replaced}");
    assert!(
        !replaced.contains("Include the Workspace baseline."),
        "{replaced}"
    );

    let mode = [
        "instructions",
        "mode",
        "--topic",
        "tickets",
        "--project",
        &project.id,
        "--mode",
        "append",
        "--request-id",
        "append-tickets",
    ];
    let first = run(&path, &mode);
    assert_eq!(run(&path, &mode), first);
    let changed = read_json(&path, &selector);
    assert_eq!(changed["body"], saved["body"]);
    assert_eq!(changed["instruction_mode"], "append");
    assert_ne!(changed["revision"], saved["revision"]);
    let overview = run(&path, &["instructions"]);
    assert!(overview.contains("tickets [append]"), "{overview}");
    assert!(
        overview.contains(&format!("--project {}", project.id)),
        "{overview}"
    );
}

#[test]
fn a_project_can_inherit_choose_or_suppress_the_workflow_guide() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Field work", dir.path().to_str().unwrap())
        .unwrap();
    let default = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch {
            title: Some(Some("Workspace workflow".to_owned())),
            body: Some("Follow the default workflow.".to_owned()),
            ..DocumentPatch::default()
        },
    );
    let override_guide = write_instructions(
        &mut workspace,
        WriteRequest::CreateWorkflowGuide,
        DocumentPatch {
            title: Some(Some("Field workflow".to_owned())),
            body: Some("Follow the field workflow.".to_owned()),
            ..DocumentPatch::default()
        },
    );
    let scope = ["--project", project.id.as_str()];
    let overview = read_json(&path, &scope);
    assert_eq!(overview["mode"], "inherit");
    assert_eq!(overview["effective_guide"]["id"], default.id);
    assert!(overview["trashed_guide"].is_null());

    let mut choose = vec!["instructions", "set-guide"];
    choose.extend(scope);
    let mut select = choose.clone();
    select.extend([
        "--guide",
        &override_guide.id,
        "--request-id",
        "choose-field",
    ]);
    let first = run(&path, &select);
    assert_eq!(run(&path, &select), first);
    let overview = read_json(&path, &scope);
    assert_eq!(overview["mode"], "guide");
    assert_eq!(overview["guide_id"], override_guide.id);
    let plain = run(&path, &["instructions"]);
    assert!(plain.contains("Project override"), "{plain}");
    assert!(plain.contains("Follow the field workflow."), "{plain}");

    run(&path, &["document", "trash", &override_guide.id]);
    let overview = read_json(&path, &scope);
    assert_eq!(overview["mode"], "none");
    assert_eq!(overview["trashed_guide"]["id"], override_guide.id);

    let mut suppress = choose.clone();
    suppress.push("--no-guide");
    run(&path, &suppress);
    let overview = read_json(&path, &scope);
    assert_eq!(overview["mode"], "none");
    assert!(overview["effective_guide"].is_null());
    let plain = run(&path, &["instructions"]);
    assert!(
        plain.contains("This Project is set to No guide."),
        "{plain}"
    );
    assert!(!plain.contains("Follow the default workflow."), "{plain}");
    assert_eq!(read_json(&path, &[])["id"], default.id);

    let mut inherit = choose.clone();
    inherit.push("--inherit");
    run(&path, &inherit);
    assert_eq!(
        read_json(&path, &scope)["effective_guide"]["id"],
        default.id
    );
    let plain = run(&path, &["instructions"]);
    assert!(plain.contains("Workspace default"), "{plain}");
    assert!(plain.contains("Follow the default workflow."), "{plain}");

    assert_eq!(invoke(&path, &choose).status.code(), Some(2));
    inherit.push("--no-guide");
    assert_eq!(invoke(&path, &inherit).status.code(), Some(2));
}

#[test]
fn overlapping_checkouts_only_make_unscoped_plain_reads_ambiguous() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let parent = dir.path().join("subsystem");
    let child = parent.join("field");
    std::fs::create_dir_all(&child).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let outer = workspace
        .create_project("Subsystem", parent.to_str().unwrap())
        .unwrap();
    let inner = workspace
        .create_project("Field", child.to_str().unwrap())
        .unwrap();
    let baseline = write_instructions(
        &mut workspace,
        WriteRequest::CreateTopicInstructions {
            topic: InstructionTopic::Updates,
        },
        DocumentPatch::default(),
    );
    for args in [vec!["instructions"], vec!["instructions", "updates"]] {
        let output = invoke_from(&path, &child, &args);
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8_lossy(&output.stderr);
        for expected in [
            outer.id.as_str(),
            inner.id.as_str(),
            "--project",
            "--workspace",
        ] {
            assert!(error.contains(expected), "{error}");
        }
    }

    let overview = run_from(&path, &child, &["instructions", "--workspace"]);
    assert!(overview.contains("ticketd instructions <topic> --workspace"));
    let overview = run_from(&path, &child, &["instructions", "--project", &inner.id]);
    assert!(
        overview.contains("Project instructions for Field"),
        "{overview}"
    );
    let json = run_from(&path, &child, &["instructions", "updates", "--json"]);
    let current: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(current["id"], baseline.id);

    let draft = dir.path().join("workspace-topic.md");
    std::fs::write(&draft, "Report completed field work.").unwrap();
    let mut edit = edit_args(&current, draft.to_str().unwrap());
    edit.extend(["--topic", "updates"]);
    let mut misplaced_scope = vec!["instructions", "--project", &inner.id];
    misplaced_scope.extend_from_slice(&edit[1..]);
    assert_eq!(
        invoke_from(&path, &child, &misplaced_scope).status.code(),
        Some(2)
    );
    run_from(&path, &child, &edit);
    assert_eq!(
        read_json(&path, &["updates"])["body"],
        "Report completed field work."
    );
    assert!(read_json(&path, &["updates", "--project", &inner.id]).is_null());
}

#[test]
fn an_archived_project_can_be_read_explicitly_and_refuses_instruction_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Field work", dir.path().to_str().unwrap())
        .unwrap();
    let saved = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Updates,
            "Document the last visit.",
            InstructionMode::Replace,
        )
        .unwrap();
    workspace.set_project_archived(&project.id, true).unwrap();
    assert_eq!(
        run(&path, &["instructions"]),
        "No instructions in this Workspace.\n"
    );
    let overview = run(&path, &["instructions", "--project", &project.id]);
    assert!(
        overview.contains("Field work (archived, read-only)"),
        "{overview}"
    );
    let text = run(
        &path,
        &["instructions", "updates", "--project", &project.id],
    );
    assert!(text.contains("archived"), "{text}");
    assert!(text.contains("Document the last visit."), "{text}");
    assert_eq!(
        read_json(&path, &["--project", &project.id])["archived"],
        true
    );

    let current = read_json(&path, &["updates", "--project", &project.id]);
    let draft = dir.path().join("archive-edit.md");
    std::fs::write(&draft, "Replacement").unwrap();
    let draft = draft.to_str().unwrap();
    let mut edit = edit_args(&current, draft);
    edit.extend(["--topic", "updates", "--project", &project.id]);
    for command in [
        edit,
        vec![
            "instructions",
            "create",
            "--topic",
            "files",
            "--project",
            &project.id,
            "--body-file",
            draft,
        ],
        vec![
            "instructions",
            "mode",
            "--topic",
            "updates",
            "--project",
            &project.id,
            "--mode",
            "append",
        ],
        vec![
            "instructions",
            "set-guide",
            "--project",
            &project.id,
            "--no-guide",
        ],
        vec!["document", "trash", &saved.id],
    ] {
        command_refused(&path, &command, "Reactivate it");
    }
    assert_eq!(
        read_json(&path, &["updates", "--project", &project.id]),
        current
    );
}

#[test]
fn a_plain_read_finds_the_project_from_inside_a_managed_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let checkout = dir.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&checkout)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.test",
        "commit",
        "--allow-empty",
        "--no-gpg-sign",
        "-m",
        "initial",
    ]);
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Field work", checkout.to_str().unwrap())
        .unwrap();
    let worktree = workspace
        .create_managed_worktree(
            uuid::Uuid::new_v4(),
            &checkout,
            None,
            &ticketd_core::NewManagedWorktree {
                base_ref: "refs/heads/main".into(),
                branch: "ticketd/field-work".into(),
            },
        )
        .unwrap();
    let subdirectory = worktree.path.join("notes");
    std::fs::create_dir(&subdirectory).unwrap();
    workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Documents,
            "Preserve the field history.",
            InstructionMode::Append,
        )
        .unwrap();

    let text = run_from(&path, &subdirectory, &["instructions", "documents"]);
    assert!(
        text.contains("Project instructions for Field work"),
        "{text}"
    );
    assert!(text.contains("Preserve the field history."), "{text}");
}
