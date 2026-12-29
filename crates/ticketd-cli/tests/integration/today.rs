#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;

fn run(directory: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(directory)
        .env(
            "TICKETD_TEST_WORKSPACE",
            directory.join("workspace.sqlite3"),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn lists_a_previous_day_and_replays_a_write() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let add = [
        "today",
        "add",
        "Order spare cables",
        "--day",
        "2025-11-03",
        "--note",
        "For the test bench",
        "--request-id",
        "cables-1",
    ];
    let original = run(path, &add);
    assert_eq!(run(path, &add), original);
    let later = run(path, &["today", "--day", "2025-11-04"]);
    assert_eq!(later, serde_json::json!([]));
    let earlier = run(path, &["today", "--day", "2025-11-03"]);
    let rows = earlier.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["source"]["title"], "Order spare cables");
    assert_eq!(rows[0]["todo"]["note"], "For the test bench");
    assert_eq!(rows[0]["todo"]["origin"]["channel"], "command_line");
}

#[test]
fn suggestion_turn_cannot_use_other_cli_commands_or_an_old_claim() {
    use ticketd_core::{NewChat, Workspace, today::PlanningHelper};

    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let day = "2026-12-29".parse().unwrap();
    let mut workspace = Workspace::open(&database).unwrap();
    let chat = workspace
        .planning_chat(
            day,
            &PlanningHelper::App { id: "codex".into() },
            NewChat {
                title: Some("Plan for Tuesday".into()),
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let claim = workspace.begin_planning_turn(&chat.id).unwrap();
    let run = |args: &[&str], claim: &str| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(args)
            .current_dir(dir.path())
            .env("TICKETD_TEST_WORKSPACE", &database)
            .env(ticketd_core::CHAT_ID_VARIABLE, &chat.id)
            .env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, claim)
            .output()
            .unwrap()
    };
    for args in [
        ["today", "add", "Unauthorized"].as_slice(),
        ["today", "ready"].as_slice(),
        ["backup", "forbidden.sqlite3"].as_slice(),
        ["chat", "reply", "--help"].as_slice(),
    ] {
        let result = run(args, &claim);
        // Help may exit before dispatch. A command cannot escape the allowlist.
        assert!(!result.status.success() || args.contains(&"--help"));
    }
    // A claim without its Chat must not fall through to ordinary command dispatch.
    let unbound = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["today", "add", "Unauthorized"])
        .current_dir(dir.path())
        .env("TICKETD_TEST_WORKSPACE", &database)
        .env_remove(ticketd_core::CHAT_ID_VARIABLE)
        .env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, &claim)
        .output()
        .unwrap();
    assert!(!unbound.status.success());
    let suggest = ["today", "suggest", "Order cable", "--why", "One broke"];
    assert!(!run(&suggest, "today-suggest:forged").status.success());
    assert!(run(&suggest, &claim).status.success());
    assert!(
        run(&["today", "ask", "How many cables?"], &claim)
            .status
            .success()
    );
    assert!(workspace.day_suggestions(day).unwrap().is_empty());
    workspace.finish_planning_turn(&claim, "finished").unwrap();
    assert_eq!(workspace.day_suggestions(day).unwrap().len(), 1);
    assert!(!run(&suggest, &claim).status.success());
}
