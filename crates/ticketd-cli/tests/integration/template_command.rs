use std::{
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};
use ticketd_core::{AUTOMATION_RUN_ID_VARIABLE, CHAT_ID_VARIABLE, Workspace};

fn cli(path: &Path) -> Command {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    cli.env("TICKETD_TEST_WORKSPACE", path);
    cli.env_remove(CHAT_ID_VARIABLE);
    cli.env_remove(AUTOMATION_RUN_ID_VARIABLE);
    cli
}

#[allow(clippy::unwrap_used)]
fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn template_person_adds_exact_preview_and_agents_can_only_preview() {
    let directory = tempfile::tempdir().unwrap();
    let workspace_path = directory.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&workspace_path).unwrap();
    let template = directory.path().join("starter.ticketd.json");
    std::fs::write(
        &template,
        serde_json::to_vec(&json!({
            "ticketd": "template",
            "format": 1,
            "name": "Starter",
            "version": 1,
            "author": "A person",
            "types": [{ "name": "Bug", "workflow": "Missing" }],
            "tags": [{ "name": "starter", "one_of": "Group" }]
        }))
        .unwrap(),
    )
    .unwrap();
    let file = template.to_str().unwrap();
    let before = workspace.change_token().unwrap();

    let preview = success(
        cli(&workspace_path)
            .env(CHAT_ID_VARIABLE, "synthetic-chat")
            .env(AUTOMATION_RUN_ID_VARIABLE, "synthetic-run")
            .args(["template", "preview", file, "--agent", "Agent"])
            .output()
            .unwrap(),
    );
    assert_eq!(preview["name"], "Starter");
    let basis = preview["basis"].as_str().unwrap();
    for origin in [
        None,
        Some(CHAT_ID_VARIABLE),
        Some(AUTOMATION_RUN_ID_VARIABLE),
    ] {
        let mut command = cli(&workspace_path);
        command.args(["template", "apply", file, "--basis", basis]);
        if let Some(variable) = origin {
            command.env(variable, "synthetic");
        } else {
            command.args(["--agent", "Agent"]);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("A person adds or undoes"));
    }
    assert_eq!(workspace.change_token().unwrap(), before);

    let args = [
        "template",
        "apply",
        file,
        "--basis",
        basis,
        "--request-id",
        "apply",
    ];
    let applied = success(cli(&workspace_path).args(args).output().unwrap());
    assert_eq!(applied["kind"], "applied");
    assert_eq!(applied["preview"], preview);
    assert_eq!(
        success(cli(&workspace_path).args(args).output().unwrap()),
        applied
    );

    let stale = cli(&workspace_path)
        .args(["template", "apply", file, "--basis", basis])
        .output()
        .unwrap();
    assert_eq!(stale.status.code(), Some(1));
    let review: Value = serde_json::from_slice(&stale.stdout).unwrap();
    assert_eq!(review["kind"], "review");
    assert_eq!(review["added"], json!([]));
    assert_eq!(review["existing"].as_array().unwrap().len(), 2);

    let same = success(
        cli(&workspace_path)
            .args([
                "template",
                "apply",
                file,
                "--basis",
                review["basis"].as_str().unwrap(),
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(same["message"], "All available parts are already there.");
    assert!(same["id"].is_null());

    let id = applied["id"].as_str().unwrap();
    let denied = cli(&workspace_path)
        .env(CHAT_ID_VARIABLE, "synthetic-chat")
        .args(["template", "undo", id])
        .output()
        .unwrap();
    assert_eq!(denied.status.code(), Some(1));
    assert!(workspace.ticket_type("Bug").is_ok());
    let undone = success(
        cli(&workspace_path)
            .args(["template", "undo", id])
            .output()
            .unwrap(),
    );
    assert_eq!(undone["undone"], id);
    assert_eq!(undone["notices"], preview["notices"]);
    assert!(workspace.ticket_type("Bug").is_err());
}

#[test]
fn template_preview_refuses_bad_input_before_creating_a_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let file = directory.path().join("bad.json");
    std::fs::write(&file, "{").unwrap();
    let result = cli(&workspace)
        .args(["template", "preview", file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("damaged"));
    assert!(!workspace.exists());
}
