use std::{path::Path, process::Command};

use serde_json::{Value, json};
use ticketd_core::{AUTOMATION_RUN_ID_VARIABLE, CHAT_ID_VARIABLE, InstructionTopic, Workspace};

#[allow(clippy::unwrap_used)]
fn run(path: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", path)
        .env_remove(CHAT_ID_VARIABLE)
        .env_remove(AUTOMATION_RUN_ID_VARIABLE)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_templates_evidence_instruction_is_what_agents_read_about_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&path).unwrap();
    let template = directory.path().join("role.ticketd.json");
    std::fs::write(
        &template,
        serde_json::to_vec(&json!({
            "ticketd": "template", "format": 1, "name": "Role", "version": 1, "author": "A",
            "instructions": [
                { "name": "Evidence", "read_for": "every ticket", "body": "Record each check." }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let file = template.to_str().unwrap();
    let basis = run(&path, &["template", "preview", file])["basis"]
        .as_str()
        .unwrap()
        .to_owned();
    let applied = run(&path, &["template", "apply", file, "--basis", &basis]);
    let read = workspace
        .topic_instructions(InstructionTopic::Evidence)
        .unwrap()
        .unwrap();
    assert_eq!(read.body, "Record each check.");

    run(
        &path,
        &["template", "undo", applied["id"].as_str().unwrap()],
    );
    let read = workspace
        .topic_instructions(InstructionTopic::Evidence)
        .unwrap()
        .unwrap();
    assert_eq!(read.body, "");
}
