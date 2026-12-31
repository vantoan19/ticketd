#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use ticketd_core::CHAT_ID_VARIABLE;
use ticketd_core::app_channel::{Acknowledgement, AppReply, AppRequest, SESSION_VARIABLE};
use ticketd_core::terminal_ipc::{
    PROTOCOL_VERSION, TerminalEndpointMetadata, TerminalIpcAction, TerminalIpcStatus,
    TerminalOwner, TerminalReadPage, TerminalSummary, endpoint_path_for_workspace, generate_token,
    tokens_equal, write_endpoint_metadata,
};

const FIXTURE_PROOF: &str = "46e669b9-243a-4955-a656-a72209be99fa";

fn invoke(directory: &Path, args: &[&str], chat_id: Option<&str>) -> Output {
    invoke_with_proof(directory, args, chat_id, Some(FIXTURE_PROOF))
}

fn invoke_with_proof(
    directory: &Path,
    args: &[&str],
    chat_id: Option<&str>,
    proof: Option<&str>,
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    cmd.args(args)
        .current_dir(directory)
        .env(
            "TICKETD_TEST_WORKSPACE",
            directory.join("workspace.sqlite3"),
        )
        .env_remove(CHAT_ID_VARIABLE)
        .env_remove(SESSION_VARIABLE)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE);
    if let Some(proof) = proof {
        cmd.env(SESSION_VARIABLE, proof);
    }
    if let Some(chat_id) = chat_id {
        cmd.env(CHAT_ID_VARIABLE, chat_id);
    }
    cmd.output().unwrap()
}

#[test]
fn terminal_help_exposes_only_list_and_read() {
    let dir = tempfile::tempdir().unwrap();
    let output = invoke(dir.path(), &["terminal", "--help"], None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("list"), "{help}");
    assert!(help.contains("read"), "{help}");
    for forbidden in ["write", "send", "input", "type", "exec", "run"] {
        assert!(
            !help.lines().any(|line| {
                line.split_whitespace()
                    .next()
                    .is_some_and(|word| word == forbidden)
            }),
            "unexpected subcommand {forbidden:?} in help:\n{help}"
        );
    }
    // Help never opens or creates a workspace file.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn terminal_commands_refuse_absent_chat_id_and_work_independently_of_desktop() {
    let dir = tempfile::tempdir().unwrap();

    // Missing TICKETD_CHAT_ID is refused for both list and read.
    for args in [vec!["terminal", "list"], vec!["terminal", "read", "term-1"]] {
        let missing = invoke(dir.path(), &args, None);
        assert_eq!(missing.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8_lossy(&missing.stderr);
        assert!(stderr.contains(CHAT_ID_VARIABLE), "{stderr}");

        let blank = invoke(dir.path(), &args, Some("   "));
        assert_eq!(blank.status.code(), Some(1), "{args:?}");
    }

    // With TICKETD_CHAT_ID but no desktop running -> clean error, no workspace created.
    let no_desktop = invoke(dir.path(), &["terminal", "list"], Some("chat-1"));
    assert_eq!(no_desktop.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&no_desktop.stderr);
    assert!(
        stderr.contains("not running") && stderr.contains("no live desktop terminals"),
        "{stderr}"
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

    // Stale metadata pointing to an unused port -> same clean error.
    let closed_port = {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.local_addr().unwrap().port()
    };
    let workspace = dir.path().join("workspace.sqlite3");
    write_endpoint_metadata(
        &endpoint_path_for_workspace(&workspace),
        &TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: closed_port,
            token: generate_token(),
            pid: 999_999,
        },
    )
    .unwrap();
    let stale = invoke(dir.path(), &["terminal", "read", "term-1"], Some("chat-1"));
    assert_eq!(stale.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("not running"),
        "{}",
        String::from_utf8_lossy(&stale.stderr)
    );
}

#[test]
fn terminal_read_validates_limit_bounds() {
    let dir = tempfile::tempdir().unwrap();
    for bad_limit in ["0", "501"] {
        let output = invoke(
            dir.path(),
            &["terminal", "read", "term-1", "--limit", bad_limit],
            Some("chat-1"),
        );
        assert!(!output.status.success(), "limit={bad_limit} should fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("1..=500"), "{stderr}");
    }
}

#[test]
fn terminal_list_and_read_round_trip_key_ordered_json_over_local_ipc() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace.sqlite3");
    let token = generate_token();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    write_endpoint_metadata(
        &endpoint_path_for_workspace(&workspace),
        &TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port,
            token: token.clone(),
            pid: std::process::id(),
        },
    )
    .unwrap();

    let seen_requests = Arc::new(Mutex::new(Vec::<(String, TerminalIpcAction)>::new()));
    let seen_clone = Arc::clone(&seen_requests);
    let server = thread::spawn(move || {
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            reader.read_line(&mut line).unwrap();
            let req: AppRequest = serde_json::from_str(line.trim_end()).unwrap();
            assert!(tokens_equal(&req.token, &token));
            assert_eq!(req.version, PROTOCOL_VERSION);
            assert!(req.proof.as_deref() == Some(FIXTURE_PROOF));
            assert_eq!(req.command.part, "terminal");
            let action = TerminalIpcAction::from_words(&req.command.words).unwrap();
            let chat_id = req.claims.chat_id.unwrap();
            seen_clone
                .lock()
                .unwrap()
                .push((chat_id.clone(), action.clone()));

            let resp = match action {
                TerminalIpcAction::List => AppReply::Success {
                    output: json!([TerminalSummary {
                        id: "term-1".into(),
                        title: "npm run dev".into(),
                        shell_name: "zsh".into(),
                        folder: "/repo".into(),
                        status: TerminalIpcStatus::Running,
                        owner: TerminalOwner::Chat {
                            id: chat_id.clone(),
                        },
                    }]),
                },
                TerminalIpcAction::Read {
                    terminal_id,
                    offset,
                    limit,
                } if terminal_id == "term-1" => AppReply::Success {
                    output: json!(TerminalReadPage {
                        terminal_id,
                        title: "npm run dev".into(),
                        owner: TerminalOwner::Chat {
                            id: chat_id.clone(),
                        },
                        status: TerminalIpcStatus::Running,
                        lines: vec!["ready on :5173".into()],
                        offset: offset.unwrap_or(0),
                        next_offset: offset.unwrap_or(0) + 1,
                        total_lines: 10,
                        truncated: false,
                        has_more: limit.unwrap_or(200) < 10,
                    }),
                },
                TerminalIpcAction::Read { .. } => {
                    AppReply::error("not_found", "That terminal could not be found.")
                }
            };
            let mut encoded = serde_json::to_vec(&resp).unwrap();
            encoded.push(b'\n');
            stream.write_all(&encoded).unwrap();
            stream.flush().unwrap();
            if matches!(resp, AppReply::Success { .. }) {
                line.clear();
                reader.read_line(&mut line).unwrap();
                let receipt: Acknowledgement = serde_json::from_str(&line).unwrap();
                assert_eq!(receipt.got, req.command.id);
            }
        }
    });

    // 1. List preserves key order.
    let list_out = invoke(dir.path(), &["terminal", "list"], Some("chat-42"));
    assert!(
        list_out.status.success(),
        "{}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    let list_raw = String::from_utf8(list_out.stdout).unwrap();
    let list_json: Value = serde_json::from_str(&list_raw).unwrap();
    assert_eq!(
        list_json,
        json!([{
            "id": "term-1",
            "title": "npm run dev",
            "shell_name": "zsh",
            "folder": "/repo",
            "status": {"kind": "running"},
            "owner": {"kind": "chat", "id": "chat-42"}
        }])
    );
    // Verify key order in raw JSON string.
    assert!(
        list_raw.starts_with(
            r#"[{"id":"term-1","title":"npm run dev","shell_name":"zsh","folder":"/repo","status":"#
        ),
        "unexpected key order: {list_raw}"
    );

    // 2. Paged read preserves key order and passes --offset / --limit.
    let read_out = invoke(
        dir.path(),
        &[
            "terminal", "read", "term-1", "--offset", "3", "--limit", "5",
        ],
        Some("chat-42"),
    );
    assert!(
        read_out.status.success(),
        "{}",
        String::from_utf8_lossy(&read_out.stderr)
    );
    let read_raw = String::from_utf8(read_out.stdout).unwrap();
    assert!(
        read_raw.starts_with(
            r#"{"terminal_id":"term-1","title":"npm run dev","owner":{"kind":"chat","id":"chat-42"},"status":{"kind":"running"},"lines":["ready on :5173"],"offset":3,"next_offset":4,"total_lines":10,"truncated":false,"has_more":true}"#
        ),
        "unexpected read JSON / key order: {read_raw}"
    );

    // 3. Remote refusal exits 1 with clean error message.
    let denied_out = invoke(
        dir.path(),
        &["terminal", "read", "hidden-1"],
        Some("chat-42"),
    );
    assert_eq!(denied_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&denied_out.stderr).contains("That terminal could not be found."),
        "{}",
        String::from_utf8_lossy(&denied_out.stderr)
    );

    server.join().unwrap();
    let recorded = seen_requests.lock().unwrap();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].0, "chat-42");
    assert_eq!(
        recorded[1].1,
        TerminalIpcAction::Read {
            terminal_id: "term-1".into(),
            offset: Some(3),
            limit: Some(5),
        }
    );
}

#[test]
fn a_copied_chat_id_without_live_proof_is_refused_before_connecting() {
    let directory = tempfile::tempdir().unwrap();
    let output = invoke_with_proof(
        directory.path(),
        &["terminal", "list"],
        Some("chat-42"),
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("TICKETD_SESSION"));
}
