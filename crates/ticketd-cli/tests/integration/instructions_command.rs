use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use ticketd_core::{
    Document, DocumentPatch, InstructionTopic, RecordKind, Workspace, WriteRequest, WriteResult,
};

#[allow(clippy::unwrap_used)]
fn invoke(workspace: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .env("TICKETD_TEST_WORKSPACE", workspace)
        .output()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn run(workspace: &Path, args: &[&str]) -> String {
    let output = invoke(workspace, args);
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
        header.starts_with("Everyday workflow · the workflow guide in use · saved "),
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
        "No workflow guide in use.\n\nInstructions for specific work: updates\nRead one with: ticketd instructions <topic>\n"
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
            .contains("unknown instructions topic 'reporting'; use tickets, updates, documents, files, evidence or plans")
    );
    assert!(!workspace.exists());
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

fn edit_refused(workspace: &Path, args: &[&str], message: &str) {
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

    edit_refused(&path, &args, "was changed elsewhere");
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
    edit_refused(&path, &args, "instruction target is missing or has changed");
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

    edit_refused(&path, &args, "instruction target is missing or has changed");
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
    edit_refused(&path, &args, "is in trash");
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
    edit_refused(&path, &args, "instruction target is missing or has changed");
    let mut args = edit_args(&current, file.to_str().unwrap());
    args.push("--guide");
    edit_refused(&path, &args, "is not a workflow guide");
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

    for instruction in [guide, topic] {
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
