use std::path::Path;
use std::process::{Command, Output};

#[allow(clippy::unwrap_used)] // A CLI that cannot start fails the test.
fn ticketd(dir: &Path, args: &[&str], automation: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    command
        .args(args)
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir)
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .env_remove("TICKETD_CHAT_ID")
        .env_remove("TICKETD_AUTOMATION_RUN_ID");
    if automation {
        command.env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, "run");
    }
    command.output().unwrap()
}

#[allow(clippy::unwrap_used)]
fn json(dir: &Path, args: &[&str]) -> serde_json::Value {
    let output = ticketd(dir, args, false);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_profile_is_created_edited_and_found_by_its_handle() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("instructions.md");
    std::fs::write(&file, "Look for **gaps**.\n").unwrap();

    let made = json(
        dir.path(),
        &[
            "agent",
            "create",
            "Reviewer",
            "--description",
            "Finds gaps",
            "--instructions-file",
            file.to_str().unwrap(),
            "--runs-with",
            "codex",
            "--model",
            "gpt-5",
        ],
    );
    assert_eq!(made["agent"]["handle"], "reviewer");
    assert_eq!(made["agent"]["runs_with"]["harness"], "codex");

    let edited = json(
        dir.path(),
        &[
            "agent",
            "edit",
            "@reviewer",
            "--name",
            "Critic",
            "--handle",
            "critic",
        ],
    );
    assert_eq!(edited["agent"]["name"], "Critic");
    assert_eq!(edited["agent"]["instructions"], "Look for **gaps**.\n");
    assert_eq!(edited["agent"]["runs_with"]["model"], "gpt-5");

    let shown = json(dir.path(), &["agent", "show", "critic"]);
    assert_eq!(shown["id"], made["agent"]["id"]);
    assert_eq!(json(dir.path(), &["agent", "list"])[0]["handle"], "critic");
}

#[test]
fn an_automation_run_cannot_change_a_profile() {
    let dir = tempfile::tempdir().unwrap();
    json(dir.path(), &["agent", "create", "Reviewer"]);

    for args in [
        &["agent", "create", "Other"][..],
        &["agent", "edit", "reviewer", "--instructions", "Do more."],
    ] {
        let output = ticketd(dir.path(), args, true);
        assert!(!output.status.success(), "{args:?}");
    }
    assert!(
        ticketd(dir.path(), &["agent", "list"], true)
            .status
            .success()
    );
    assert_eq!(
        json(dir.path(), &["agent", "show", "reviewer"])["instructions"],
        ""
    );
}
