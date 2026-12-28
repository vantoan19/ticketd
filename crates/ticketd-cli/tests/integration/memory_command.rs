// Test helpers spawn the real executable; a failure to spawn should fail the test loudly.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use ticketd_core::{AgentChanges, Workspace};

fn invoke(workspace: &Path, args: &[&str], environment: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(workspace.parent().unwrap())
        .env("TICKETD_TEST_WORKSPACE", workspace)
        .env_remove("TICKETD_CHAT_ID")
        .env_remove("TICKETD_AUTOMATION_RUN_ID")
        .envs(environment.iter().copied())
        .output()
        .unwrap()
}

fn run(workspace: &Path, args: &[&str]) -> Value {
    let output = invoke(workspace, args, &[]);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn the_owner_adds_lists_changes_and_forgets_a_memory() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    Workspace::open(&path)
        .unwrap()
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            ..Default::default()
        })
        .unwrap();

    let added = run(
        &path,
        &[
            "memory",
            "add",
            "@reviewer",
            "--text",
            "Use EUR.",
            "--all-projects",
        ],
    );
    let id = added["id"].as_str().unwrap();
    assert_eq!(added["scope"]["kind"], "all_projects");
    let edited = run(&path, &["memory", "edit", id, "--text", "Use USD."]);
    assert_eq!(edited["scope"]["kind"], "all_projects");
    assert_eq!(run(&path, &["memory", "show", id])["text"], "Use USD.");
    assert_eq!(run(&path, &["memory", "list", "@reviewer"])[0]["id"], id);

    for variable in ["TICKETD_CHAT_ID", "TICKETD_AUTOMATION_RUN_ID"] {
        for args in [
            &["memory", "show", id][..],
            &["memory", "list", "@reviewer"],
        ] {
            let refused = invoke(&path, args, &[(variable, "1")]);
            assert!(!refused.status.success(), "{variable} {args:?}");
            assert!(!String::from_utf8_lossy(&refused.stdout).contains("USD"));
        }
    }

    let suggest = ["memory", "suggest", "--all-projects", "--text", "Be brief."];
    for environment in [&[][..], &[("TICKETD_CHAT_ID", "not-a-home-chat")]] {
        assert!(!invoke(&path, &suggest, environment).status.success());
    }
    assert_eq!(run(&path, &["memory", "forget", id])["forgotten"], id);
    assert_eq!(
        run(&path, &["memory", "list", "@reviewer"]),
        serde_json::json!([])
    );
}
