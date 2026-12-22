#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    path::Path,
    process::{Command, Output},
};

fn output(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) -> serde_json::Value {
    let output = output(dir, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_saved_artifact_reads_back_completely_after_a_portable_restore() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("before.png"), b"old pixels").unwrap();
    std::fs::write(root.join("after.png"), b"new pixels").unwrap();
    std::fs::write(root.join("cover.txt"), b"a cover").unwrap();
    let cover = run(root, &["attachment", "add", "cover.txt"]);
    let cover_uri = run(root, &["attachment", "uri", cover["id"].as_str().unwrap()]);
    let cover_member = format!("note:cover.txt={}", cover_uri.as_str().unwrap());
    let save = [
        "artifact",
        "save",
        "--title",
        "Card checkout",
        "--summary",
        "Before and after",
        "--type",
        "design",
        "--member",
        "before=before.png",
        "--member",
        "after:pay.png=after.png",
        "--member",
        &cover_member,
        "--primary",
        "pay.png",
        "--agent",
        "lead",
        "--request-id",
        "save-1",
    ];
    let saved = run(root, &save);
    assert_eq!(run(root, &save), saved);
    let id = saved["id"].as_str().unwrap();
    let version = saved["version"]["id"].as_str().unwrap();
    assert_eq!(saved["type"], "design");
    assert_eq!(saved["origin"]["channel"], "command_line");
    assert_eq!(saved["version"]["primary"], "pay.png");
    assert_eq!(saved["version"]["members"][2]["file_id"], cover["id"]);

    run(root, &["backup", "portable.ticketd-backup"]);
    let restored = tempfile::tempdir().unwrap();
    let database = restored.path().join("workspace.sqlite3");
    let backup = root.join("portable.ticketd-backup");
    let restore = output(
        root,
        &[
            "restore-workspace",
            backup.to_str().unwrap(),
            "--target",
            database.to_str().unwrap(),
        ],
    );
    assert!(
        restore.status.success(),
        "{}",
        String::from_utf8_lossy(&restore.stderr)
    );

    let root = restored.path();
    assert_eq!(run(root, &["artifact", "show", id]), saved);
    assert_eq!(
        run(root, &["artifact", "show", id, "--version", version]),
        saved
    );
    let listed = run(root, &["artifact", "list"]);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["member_count"], 3);
    run(root, &["artifact", "export", id, "out"]);
    for (name, bytes) in [
        ("before.png", "old pixels"),
        ("pay.png", "new pixels"),
        ("cover.txt", "a cover"),
    ] {
        assert_eq!(
            std::fs::read_to_string(root.join("out").join(name)).unwrap(),
            bytes
        );
    }
}

#[test]
fn a_malformed_member_or_unknown_artifact_fails_with_an_actionable_error() {
    let dir = tempfile::tempdir().unwrap();
    for (args, expected) in [
        (
            vec!["artifact", "save", "--title", "T", "--member", "file.png"],
            "ROLE=SOURCE",
        ),
        (vec!["artifact", "show", "nope"], "artifact list"),
    ] {
        let failed = output(dir.path(), &args);
        assert_eq!(failed.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(expected), "{stderr}");
    }
}
