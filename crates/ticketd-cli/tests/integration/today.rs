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
