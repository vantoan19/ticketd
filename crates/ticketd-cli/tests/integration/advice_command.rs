#![allow(clippy::unwrap_used)]

use std::process::Command;

use ticketd_core::app_channel::{SESSION_VARIABLE, SessionSecret};

#[test]
fn advice_mutations_require_an_open_desktop_without_opening_the_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    for words in [
        vec!["ask", "@reviewer", "--chat", "copied", "--question", "Why?"],
        vec!["retry", "copied"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .arg("advice")
            .args(&words)
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env_remove(ticketd_core::CHAT_ID_VARIABLE)
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
            .env(SESSION_VARIABLE, SessionSecret::generate().expose())
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{words:?}: {error}");
        assert!(error.contains("Open ticketd"), "{words:?}: {error}");
        assert!(!workspace.exists());
    }
}
