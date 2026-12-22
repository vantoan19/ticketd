// Test helpers spawn the real executable; a failure to spawn should fail the test loudly.
#![allow(clippy::unwrap_used)]

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

fn invoke(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .args(args)
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) -> Value {
    let output = invoke(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn comment_list_show_resolve_and_relocate_a_passage() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let document = run(
        dir,
        &["document", "create", "--body", "Retry automatically."],
    );
    let id = document["id"].as_str().unwrap();
    let comment = [
        "discussion",
        "comment",
        "--document",
        id,
        "--quote",
        "Retry automatically",
        "--body",
        "When would this double charge?",
        "--agent",
        "claude",
        "--request-id",
        "c1",
    ];
    let started = run(dir, &comment);
    assert_eq!(run(dir, &comment), started);
    let discussion = started["id"].as_str().unwrap();
    assert_eq!(started["anchor_state"]["state"], "attached");
    run(
        dir,
        &[
            "discussion",
            "reply",
            discussion,
            "--body",
            "After a timeout.",
        ],
    );
    let shown = run(dir, &["discussion", "show", discussion]);
    assert_eq!(shown["entries"][0]["editing_agent"], "claude");
    assert_eq!(shown["entries"][1]["body"], "After a timeout.");

    run(dir, &["discussion", "resolve", discussion]);
    let list = ["discussion", "list", "--document", id];
    assert_eq!(run(dir, &list)["discussions"].as_array().unwrap().len(), 0);
    let mut all = list.to_vec();
    all.push("--resolved");
    assert_eq!(run(dir, &all)["discussions"][0]["id"], discussion);
    run(dir, &["discussion", "reopen", discussion]);

    run(dir, &["document", "change", id, "--body", "Retry by hand."]);
    assert_eq!(
        run(dir, &["discussion", "show", discussion])["discussion"]["anchor_state"]["state"],
        "missing"
    );
    let moved = run(
        dir,
        &["discussion", "relocate", discussion, "--quote", "by hand"],
    );
    assert_eq!(moved["anchor"]["original_quote"], "Retry automatically");
    let whole = run(dir, &["discussion", "relocate", discussion, "--whole"]);
    assert_eq!(whole["anchor_state"]["state"], "whole");
    assert_eq!(
        invoke(dir, &["discussion", "relocate", discussion])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn discuss_a_plan_apart_from_its_spec() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let plan = run(dir, &["plan", "create", "Payments"]);
    let id = plan["id"].as_str().unwrap();

    let started = run(
        dir,
        &[
            "discussion",
            "comment",
            "--plan",
            id,
            "--body",
            "Right order?",
        ],
    );

    assert_eq!(started["source"]["kind"], "plan");
    let list = run(dir, &["discussion", "list", "--plan", id]);
    assert_eq!(list["discussions"][0]["id"], started["id"]);
    for refused in [
        &["discussion", "list"][..],
        &["discussion", "list", "--plan", id, "--document", id],
    ] {
        assert_eq!(invoke(dir, refused).status.code(), Some(2));
    }
}
