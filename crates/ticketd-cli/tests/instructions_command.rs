use std::path::Path;
use std::process::{Command, Output};
use ticketd_core::{
    Document, DocumentPatch, InstructionTopic, Workspace, WriteRequest, WriteResult,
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

#[test]
fn the_json_write_command_keeps_instruction_actions_in_settings() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");
    let file = dir.path().join("request.json");
    for request in [
        serde_json::json!({ "operation": "create_workflow_guide" }),
        serde_json::json!({ "operation": "create_topic_instructions", "topic": "tickets" }),
        serde_json::json!({ "operation": "choose_workflow_guide", "id": null }),
        serde_json::json!({ "operation": "duplicate_workflow_guide", "id": "guide" }),
        serde_json::json!({ "operation": "trash_workflow_guide", "id": "guide" }),
        serde_json::json!({ "operation": "undo_trash_workflow_guide", "id": "guide", "was_active": true }),
    ] {
        std::fs::write(&file, request.to_string()).unwrap();
        let output = invoke(&workspace, &["write", "--file", file.to_str().unwrap()]);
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
