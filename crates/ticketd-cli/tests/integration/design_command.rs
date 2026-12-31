//! `design` without a desktop to ask: it says so and names the way that stays.
#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::process::Command;

use ticketd_core::app_channel::{SESSION_VARIABLE, SessionSecret};

#[test]
fn design_commands_need_the_open_desktop_and_say_what_works_without_it() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let reply = vec![
        "reply",
        "a-design",
        "--comment",
        "a-comment",
        "--text",
        "Done",
    ];
    for words in [vec!["open", "a-design"], vec!["save", "a-design"], reply] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .arg("design")
            .args(&words)
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env(ticketd_core::CHAT_ID_VARIABLE, "copied")
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
            .env_remove(SESSION_VARIABLE);
        for (proof, expected) in [
            (None, "inside a ticketd Chat"),
            (Some(SessionSecret::generate()), "Open ticketd"),
        ] {
            if let Some(proof) = proof {
                command.env(SESSION_VARIABLE, proof.expose());
            }
            let output = command.output().unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{words:?}: {error}");
            assert!(error.contains(expected), "{words:?}: {error}");
            assert!(error.contains("ticketd artifact"), "{words:?}: {error}");
        }
        assert!(!workspace.exists());
    }
}
