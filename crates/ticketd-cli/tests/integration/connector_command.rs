#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use ticketd_core::app_channel::{Acknowledgement, AppReply, AppRequest, SESSION_VARIABLE};
use ticketd_core::connector_calls::{ConnectorAction, PART};
use ticketd_core::terminal_ipc::{
    PROTOCOL_VERSION, TerminalEndpointMetadata, endpoint_path_for_workspace, generate_token,
    tokens_equal, write_endpoint_metadata,
};
use uuid::Uuid;

const FIXTURE_PROOF: &str = "46e669b9-243a-4955-a656-a72209be99fa";

fn invoke(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(directory)
        .env(
            "TICKETD_TEST_WORKSPACE",
            directory.join("workspace.sqlite3"),
        )
        .env(ticketd_core::CHAT_ID_VARIABLE, "chat-42")
        .env(SESSION_VARIABLE, FIXTURE_PROOF)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
        .output()
        .unwrap()
}

#[test]
fn connector_reports_how_to_open_the_app_when_it_is_closed() {
    let directory = tempfile::tempdir().unwrap();
    let output = invoke(directory.path(), &["connector", "tools"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Open ticketd desktop for this Workspace"));
    assert!(stderr.contains("outside its sandbox"));
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn connector_waiting_prints_the_original_id_and_result_flushes_before_acknowledging() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let token = generate_token();
    write_endpoint_metadata(
        &endpoint_path_for_workspace(&directory.path().join("workspace.sqlite3")),
        &TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: listener.local_addr().unwrap().port(),
            token: token.clone(),
            pid: std::process::id(),
        },
    )
    .unwrap();
    let path = directory.path().join("note.json");
    let mut input = vec![0xff, 0xfe];
    let long_text = "x".repeat(150 * 1024);
    input.extend(
        json!({"query": "café", "text": long_text})
            .to_string()
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    std::fs::write(path, input).unwrap();
    let worker = thread::spawn(move || {
        let mut original_id = None;
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let request: AppRequest = serde_json::from_str(&line).unwrap();
            assert_eq!(request.version, PROTOCOL_VERSION);
            assert!(tokens_equal(&request.token, &token));
            assert_eq!(request.proof.as_deref(), Some(FIXTURE_PROOF));
            assert_eq!(request.claims.chat_id.as_deref(), Some("chat-42"));
            assert_eq!(request.command.part, PART);
            let action = ConnectorAction::from_command(&request.command).unwrap();
            let reply = if let Some(id) = original_id {
                assert_eq!(action, ConnectorAction::Result { id, from: 25_000 });
                AppReply::Success {
                    output: json!({"id": id, "state": "made", "answer": "A synthetic note"}),
                }
            } else {
                assert_eq!(
                    action,
                    ConnectorAction::Call {
                        connector: "fixture".into(),
                        tool: "read_note".into(),
                        input: [
                            ("query".into(), json!("café")),
                            ("text".into(), json!(long_text)),
                        ]
                        .into_iter()
                        .collect(),
                        set: vec!["id=/notes/42".into()],
                        again: false,
                    },
                );
                original_id = Some(request.command.id);
                AppReply::Waiting {
                    id: request.command.id,
                }
            };
            serde_json::to_writer(&mut stream, &reply).unwrap();
            stream.write_all(b"\n").unwrap();
            stream.flush().unwrap();
            line.clear();
            reader.read_line(&mut line).unwrap();
            let acknowledgement: Acknowledgement = serde_json::from_str(&line).unwrap();
            assert_eq!(acknowledgement.got, request.command.id);
        }
    });

    let waiting = invoke(
        directory.path(),
        &[
            "connector",
            "call",
            "fixture",
            "read_note",
            "--set=id=/notes/42",
            "--input",
            "note.json",
        ],
    );
    assert_eq!(waiting.status.code(), Some(1));
    let stderr = String::from_utf8(waiting.stderr).unwrap();
    let id = Uuid::parse_str(stderr.trim().strip_prefix("call ").unwrap()).unwrap();
    let waiting: Value = serde_json::from_slice(&waiting.stdout).unwrap();
    assert_eq!(
        waiting,
        json!({"id": id, "state": "waiting", "next": format!("ticketd connector result {id}")}),
    );

    let completed = invoke(
        directory.path(),
        &["connector", "result", &id.to_string(), "--from", "25000"],
    );
    assert!(completed.status.success());
    let text = String::from_utf8(completed.stdout).unwrap();
    assert_eq!(
        text,
        format!("{{\"id\":\"{id}\",\"state\":\"made\",\"answer\":\"A synthetic note\"}}\n")
    );
    worker.join().unwrap();

    let escaped = json!({"text": "\"".repeat(90 * 1024)});
    std::fs::write(directory.path().join("escaped.json"), escaped.to_string()).unwrap();
    let rejected = invoke(
        directory.path(),
        &[
            "connector",
            "call",
            "fixture",
            "read_note",
            "--input",
            "escaped.json",
        ],
    );
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("encoded command exceeds 256 KiB"));
}

#[test]
fn connector_input_distinguishes_io_from_invalid_json() {
    let directory = tempfile::tempdir().unwrap();
    let mut args = [
        "connector",
        "call",
        "fixture",
        "read_note",
        "--input",
        "missing.json",
    ];
    let unreadable = invoke(directory.path(), &args);
    assert_eq!(unreadable.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unreadable.stderr).contains("Could not open --input"));

    std::fs::write(directory.path().join("invalid.json"), b"{").unwrap();
    args[5] = "invalid.json";
    let invalid = invoke(directory.path(), &args);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("Give --input a valid JSON object"));
}
