use std::path::Path;
use std::process::{Command, Output};

#[allow(clippy::unwrap_used)] // A CLI that cannot start fails the test.
fn ticketd(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir)
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .env_remove("TICKETD_CHAT_ID")
        .env_remove("TICKETD_AUTOMATION_RUN_ID")
        .output()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn json(dir: &Path, args: &[&str]) -> serde_json::Value {
    let output = ticketd(dir, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_suggestion_waits_for_the_person_and_a_retry_does_not_repeat_it() {
    let dir = tempfile::tempdir().unwrap();
    let agent = json(dir.path(), &["agent", "create", "Reviewer"]);
    let id = agent["agent"]["id"].as_str().unwrap();
    let change = format!(
        r#"{{"kind":"agent","agent_id":"{id}","changes":{{"instructions":"Be strict."}}}}"#
    );
    let add = [
        "proposal",
        "add",
        "--change",
        &change,
        "--note",
        "You asked.",
        "--request-id",
        "one",
    ];

    let first = json(dir.path(), &add);
    assert_eq!(json(dir.path(), &add), first);

    let listed = json(dir.path(), &["proposal", "list"]);
    assert_eq!(listed, serde_json::json!([first]));
    let id_of_proposal = first["id"].as_str().unwrap();
    let shown = json(dir.path(), &["proposal", "show", id_of_proposal]);
    assert_eq!(shown["current"]["changes"]["instructions"], "");
    let unchanged = json(dir.path(), &["agent", "show", id]);
    assert_eq!(unchanged["instructions"], "");
}
