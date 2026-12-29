#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::process::Command;
use std::thread;
use std::time::Duration;

use ticketd_core::app_channel::{AppReply, AppRequest, SESSION_VARIABLE, SessionSecret};
use ticketd_core::terminal_ipc::{
    PROTOCOL_VERSION, TerminalEndpointMetadata, endpoint_path_for_workspace, generate_token,
    write_endpoint_metadata,
};

#[test]
fn advice_mutations_require_an_open_desktop_without_opening_the_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    for words in [
        vec!["ask", "@reviewer", "--chat", "copied", "--question", "Why?"],
        vec!["retry", "copied"],
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .arg("advice")
            .args(&words)
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env(ticketd_core::CHAT_ID_VARIABLE, "copied")
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
            .env_remove(SESSION_VARIABLE);
        let denied = command.output().unwrap();
        let error = String::from_utf8_lossy(&denied.stderr);
        assert_eq!(denied.status.code(), Some(1), "{words:?}: {error}");
        assert!(error.contains("session proof"), "{words:?}: {error}");

        let output = command
            .env(SESSION_VARIABLE, SessionSecret::generate().expose())
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{words:?}: {error}");
        assert!(error.contains("Open ticketd"), "{words:?}: {error}");
        assert!(!workspace.exists());
    }
}

#[test]
fn advice_ask_does_not_forward_the_legacy_chat_argument() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    write_endpoint_metadata(
        &endpoint_path_for_workspace(&workspace),
        &TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: listener.local_addr().unwrap().port(),
            token: generate_token(),
            pid: std::process::id(),
        },
    )
    .unwrap();
    let responder = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let request: AppRequest = serde_json::from_str(&line).unwrap();
        let reply = AppReply::error("fixture", "The Advice part received the request.");
        writeln!(&mut stream, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
        request
    });
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args([
            "advice",
            "ask",
            "@reviewer",
            "--chat",
            "copied",
            "--question",
            "Why?",
            "--request-id",
            "a1",
        ])
        .env("TICKETD_TEST_WORKSPACE", &workspace)
        .env(ticketd_core::CHAT_ID_VARIABLE, "calling-chat")
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
        .env(SESSION_VARIABLE, SessionSecret::generate().expose())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(
        error.contains("The Advice part received the request."),
        "{error}"
    );
    let request = responder.join().unwrap();
    assert_eq!(request.claims.chat_id.as_deref(), Some("calling-chat"));
    assert_eq!(request.command.part, "advice");
    assert_eq!(request.command.words, ["ask", "@reviewer", "Why?", "a1"]);
}
