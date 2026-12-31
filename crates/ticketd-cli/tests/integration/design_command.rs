//! `design` without a desktop to ask: it says so and names the way that stays.
#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, process::Command};

use serde_json::Value;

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

#[test]
fn a_look_without_a_desktop_succeeds_and_says_that_pictures_are_not_available() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let list = r#"{"screens":[{"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"pay.html"}]}"#;
    fs::write(directory.path().join("ticketd-design.json"), list).unwrap();
    fs::write(directory.path().join("pay.html"), "<p>pay</p>").unwrap();
    let ticketd = |words: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(words)
            .current_dir(directory.path())
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env(SESSION_VARIABLE, SessionSecret::generate().expose())
            .env(ticketd_core::CHAT_ID_VARIABLE, "copied")
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
            .env_remove("TICKETD_SCRATCHPAD")
            .output()
            .unwrap()
    };
    let saved = ticketd(&[
        "artifact",
        "save",
        "--title",
        "Checkout",
        "--type",
        "design",
        "--member",
        "list=ticketd-design.json",
        "--member",
        "page=pay.html",
        "--primary",
        "pay.html",
    ]);
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let saved: Value = serde_json::from_slice(&saved.stdout).unwrap();

    let output = ticketd(&["design", "look", saved["id"].as_str().unwrap()]);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["command"], "look");
    assert_eq!(answer["screens"], serde_json::json!([]));
    assert_eq!(answer["list"], serde_json::json!([]));
    let note = answer["note"].as_str().unwrap();
    assert!(
        note.starts_with("Pictures are not available here"),
        "{note}"
    );
}
