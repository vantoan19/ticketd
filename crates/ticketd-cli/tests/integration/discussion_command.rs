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
fn comment_on_a_ticket_and_on_one_of_its_updates_by_reference() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let ticket = run(dir, &["create", "Payments"]);
    let reference = ticket["reference"].as_str().unwrap();
    run(
        dir,
        &["change", reference, "--body", "Retry automatically."],
    );
    let update = run(
        dir,
        &[
            "activity",
            "add",
            reference,
            "--brief",
            "Shipped the queue.",
        ],
    );
    let update = update["id"].as_str().unwrap();

    let on_passage = run(
        dir,
        &[
            "discussion",
            "comment",
            "--ticket",
            reference,
            "--quote",
            "Retry",
            "--body",
            "Why?",
        ],
    );
    assert_eq!(on_passage["source"]["kind"], "ticket");
    let on_update = run(
        dir,
        &[
            "discussion",
            "comment",
            "--ticket",
            reference,
            "--update",
            update,
            "--body",
            "Which?",
        ],
    );
    assert_eq!(on_update["source"]["kind"], "ticket_update");
    let all = run(dir, &["discussion", "list", "--ticket", reference]);
    assert_eq!(all["discussions"].as_array().unwrap().len(), 2);
    let one = run(
        dir,
        &[
            "discussion",
            "list",
            "--ticket",
            reference,
            "--update",
            update,
        ],
    );
    assert_eq!(one["discussions"][0]["id"], on_update["id"]);
    for args in [
        &["discussion", "list"][..],
        &["discussion", "list", "--update", update],
        &[
            "discussion",
            "list",
            "--ticket",
            reference,
            "--document",
            "x",
        ],
    ] {
        assert_eq!(invoke(dir, args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn comment_on_an_image_region_and_relocate_it_to_the_whole_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let image = dir.join("screen.png");
    std::fs::write(&image, b"picture").unwrap();
    let ticket = run(dir, &["create", "A ticket"]);
    let file = run(
        dir,
        &[
            "attachment",
            "add",
            image.to_str().unwrap(),
            "--ticket",
            ticket["reference"].as_str().unwrap(),
            "--request-id",
            "a1",
        ],
    );
    let id = file["id"].as_str().unwrap();

    let started = run(
        dir,
        &[
            "discussion",
            "comment",
            "--attachment",
            id,
            "--region",
            "1000,2000,500,250",
            "--body",
            "This button",
        ],
    );
    assert_eq!(started["file"]["pinned"]["locator"]["x"], 1000);
    let discussion = started["id"].as_str().unwrap();
    let listed = run(dir, &["discussion", "list", "--attachment", id]);
    assert_eq!(listed["discussions"][0]["id"], discussion);

    let moved = run(dir, &["discussion", "relocate", discussion, "--whole"]);
    assert_eq!(moved["file"]["pinned"]["locator"]["kind"], "whole");
    assert_eq!(moved["file"]["original"]["locator"]["kind"], "image_region");
    assert!(
        !invoke(
            dir,
            &[
                "discussion",
                "comment",
                "--attachment",
                id,
                "--quote",
                "x",
                "--body",
                "y"
            ],
        )
        .status
        .success()
    );
}

#[test]
fn comment_on_a_moment_and_move_it_to_a_range_of_a_recording() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let recording = dir.join("call.mp3");
    std::fs::write(&recording, b"sound").unwrap();
    let ticket = run(dir, &["create", "A ticket"]);
    let file = run(
        dir,
        &[
            "attachment",
            "add",
            recording.to_str().unwrap(),
            "--ticket",
            ticket["reference"].as_str().unwrap(),
            "--request-id",
            "a1",
        ],
    );
    let id = file["id"].as_str().unwrap();
    let comment = [
        "discussion",
        "comment",
        "--attachment",
        id,
        "--body",
        "Why?",
    ];

    let mut moment = comment.to_vec();
    moment.extend(["--time", "1:23"]);
    let started = run(dir, &moment);
    assert_eq!(started["file"]["pinned"]["locator"]["start_ms"], 83_000);
    assert!(started["file"]["pinned"]["locator"]["end_ms"].is_null());

    let discussion = started["id"].as_str().unwrap();
    let moved = run(
        dir,
        &[
            "discussion",
            "relocate",
            discussion,
            "--time",
            "1:00:05.5-1:00:09",
        ],
    );
    assert_eq!(moved["file"]["pinned"]["locator"]["start_ms"], 3_605_500);
    assert_eq!(moved["file"]["pinned"]["locator"]["end_ms"], 3_609_000);
    assert_eq!(moved["file"]["original"]["locator"]["start_ms"], 83_000);

    let mut unreadable = comment.to_vec();
    unreadable.extend(["--time", "soon"]);
    assert_eq!(invoke(dir, &unreadable).status.code(), Some(2));
}

#[test]
fn a_ticket_from_a_discussion_is_made_once_and_links_both_ways() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let document = run(
        dir,
        &["document", "create", "--body", "Retry automatically."],
    );
    let id = document["id"].as_str().unwrap();
    let started = run(
        dir,
        &["discussion", "comment", "--document", id, "--body", "Safe?"],
    );
    let discussion = started["id"].as_str().unwrap();
    assert_eq!(run(dir, &["discussion", "outcome", "a1"]), Value::Null);
    let create = [
        "discussion",
        "ticket",
        discussion,
        "--title",
        "Guard retries",
        "--body",
        "Check first.",
        "--request-id",
        "a1",
    ];
    let ticket = run(dir, &create);
    assert_eq!(run(dir, &create), ticket);
    assert_eq!(ticket["body"], "Check first.");

    let outcome = run(dir, &["discussion", "outcome", "a1"]);
    assert_eq!(outcome["target"]["reference"], ticket["reference"]);
    let reference = ticket["reference"].as_str().unwrap();
    let origins = run(dir, &["discussion", "origins", reference]);
    assert_eq!(origins[0]["discussion"]["id"], discussion);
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
