use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use ticketd_core::{NewChat, SCRATCHPAD_BOARD_ID, Workspace};

#[allow(clippy::unwrap_used)]
fn command(workspace: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    command
        .args(args)
        .env("TICKETD_TEST_WORKSPACE", workspace)
        .env_remove(ticketd_core::CHAT_ID_VARIABLE)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE);
    command
}

#[allow(clippy::unwrap_used)]
fn run(workspace: &Path, args: &[&str]) -> Value {
    let output = command(workspace, args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[allow(clippy::unwrap_used)]
fn pipe(workspace: &Path, args: &[&str], input: &str) -> std::process::Output {
    let mut child = command(workspace, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn an_agent_writes_reads_and_pages_a_board() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let board = run(&path, &["board", "create", "Ideas"])["board"]
        .as_str()
        .unwrap()
        .to_owned();
    let batch = json!([
        {"operation": "add", "name": "a", "board": board, "body": "Kraft paper"},
        {"operation": "add", "name": "b", "board": board, "body": "x".repeat(5000)},
        {"operation": "connect", "from": "$a", "to": "$b"},
        {"operation": "add", "board": board, "body": "Third", "tags": ["paper"]},
    ])
    .to_string();
    let args = [
        "board",
        "batch",
        "-",
        "--agent",
        "claude-code",
        "--request-id",
        "r1",
    ];
    let first = pipe(&path, &args, &batch);
    assert!(first.status.success(), "{:?}", first.stderr);
    assert_eq!(pipe(&path, &args, &batch).stdout, first.stdout);
    // The text is not echoed back.
    assert!(!String::from_utf8_lossy(&first.stdout).contains("Kraft"));

    let page = run(&path, &["board", "read", &board, "--limit", "2"]);
    assert_eq!(page["total"], 3);
    assert_eq!(page["next_offset"], 2);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["notes"][0]["author"], "claude-code");
    assert_eq!(page["notes"][0]["connects"][0], page["notes"][1]["id"]);
    assert_eq!(page["notes"][1]["body_truncated"], true);
    assert_eq!(page["notes"][1]["body"].as_str().unwrap().len(), 4000);
    let long = page["notes"][1]["id"].as_str().unwrap();
    assert_eq!(page["fetch"][0], format!("ticketd board note {long}"));
    assert_eq!(
        page["fetch"][1],
        format!("ticketd board read {board} --offset 2 --limit 2")
    );
    assert_eq!(
        run(&path, &["board", "note", long])["body"]
            .as_str()
            .unwrap()
            .len(),
        5000
    );
    assert_eq!(
        run(&path, &["board", "read", &board, "--tag", "paper"])["total"],
        1
    );
    let listed = run(&path, &["board", "list"]);
    assert_eq!(listed["boards"][0]["id"], SCRATCHPAD_BOARD_ID);
    assert_eq!(listed["boards"][1]["notes"], 3);
    assert_eq!(listed["truncated"], false);
    // A page says what it left out, and how to fetch it.
    let first = run(&path, &["board", "list", "--limit", "1"]);
    assert_eq!(
        (&first["total"], &first["next_offset"]),
        (&2.into(), &1.into())
    );
    assert_eq!(first["fetch"][0], "ticketd board list --offset 1 --limit 1");

    // Ordinary commands: a stale edit is refused and says what to do.
    let note = page["notes"][0]["id"].as_str().unwrap();
    let stale = command(
        &path,
        &["board", "change", note, "--body", "Mine", "--was", "Old"],
    )
    .output()
    .unwrap();
    assert_eq!(stale.status.code(), Some(1));
    let said = String::from_utf8_lossy(&stale.stderr).into_owned();
    assert!(
        said.contains(&format!("ticketd board note {note}")),
        "{said}"
    );
    assert!(!said.contains("batch operation"), "{said}");
    // The text as a file gives it, newline and all.
    let written = pipe(
        &path,
        &["board", "change", note, "--body", "Mine", "--was-file", "-"],
        "Kraft paper\n",
    );
    assert!(written.status.success(), "{:?}", written.stderr);
    run(&path, &["board", "group", note, "--title", "Stock"]);
    let grouped = run(&path, &["board", "read", &board]);
    assert_eq!(grouped["groups"][0]["name"], "Stock");
    run(&path, &["board", "ungroup", note]);
    run(&path, &["board", "trash", note]);
    let trash = run(&path, &["board", "trash-list"]);
    assert_eq!(trash["items"][0]["note_id"], note);
    assert_eq!(
        (&trash["total"], &trash["truncated"]),
        (&1.into(), &false.into())
    );
    run(&path, &["board", "restore", note]);
    assert_eq!(run(&path, &["board", "read", &board])["total"], 3);
}

#[test]
fn search_is_paged_and_a_note_moves_to_another_board() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let board = run(&path, &["board", "create", "Paper"])["board"]
        .as_str()
        .unwrap()
        .to_owned();
    for body in ["Kraft paper", "Cotton paper"] {
        run(
            &path,
            &[
                "board",
                "add",
                SCRATCHPAD_BOARD_ID,
                "--body",
                body,
                "--tag",
                "stock",
            ],
        );
    }
    let first = run(&path, &["board", "search", "paper", "--limit", "1"]);
    assert_eq!(first["total_notes"], 2);
    assert_eq!(first["total_boards"], 1);
    assert_eq!(first["truncated"], true);
    assert_eq!(
        first["fetch"][0],
        "ticketd board search \"paper\" --offset 1 --limit 1"
    );
    let tagged = run(&path, &["board", "search", "--tag", "stock"]);
    assert_eq!(tagged["total_notes"], 2);
    let id = tagged["notes"][0]["id"].as_str().unwrap();
    let moved = run(&path, &["board", "move", id, "--to", &board]);
    assert_eq!(moved["notes"][0]["board_id"], board);
    assert_eq!(run(&path, &["board", "read", &board])["total"], 1);
}

#[test]
fn a_note_written_from_a_chat_is_its_agents() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: directory.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    for args in [
        vec![
            "board",
            "add",
            SCRATCHPAD_BOARD_ID,
            "--body",
            "From the Chat",
        ],
        vec!["write", "-"],
    ] {
        let mut command = command(&path, &args);
        command
            .env(ticketd_core::CHAT_ID_VARIABLE, &chat.id)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(br#"{"operation":"create_note","body":"Written as JSON"}"#)
            .unwrap();
        assert!(child.wait().unwrap().success());
    }
    let notes = workspace.board_notes(SCRATCHPAD_BOARD_ID).unwrap();
    assert_eq!(notes.len(), 2);
    for note in notes {
        assert_eq!(note.author.as_deref(), Some("codex"));
        assert_eq!(note.chat_id.as_ref(), Some(&chat.id));
    }
}

#[test]
fn an_agents_stale_rewrite_goes_beside_the_note_and_says_so() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let added = run(
        &path,
        &["board", "add", SCRATCHPAD_BOARD_ID, "--body", "Mine now"],
    );
    let note = added["notes"][0]["id"].as_str().unwrap();
    let change = [
        "board", "change", note, "--body", "Theirs", "--agent", "codex",
    ];
    let blind = command(&path, &change).output().unwrap();
    assert_eq!(blind.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&blind.stderr).contains("--was-file"));

    let mut stale = change.to_vec();
    stale.extend(["--was", "Mine then"]);
    let said = run(&path, &stale);
    assert_ne!(said["notes"][0]["id"], note);
    assert!(
        said["notice"].as_str().unwrap().contains("beside"),
        "{said}"
    );
    assert_eq!(run(&path, &["board", "note", note])["body"], "Mine now");
}
