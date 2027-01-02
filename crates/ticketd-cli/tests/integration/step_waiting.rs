//! Closing the last blocker in a Terminal, with the app closed, moves the ticket that
//! waits for it.

// Setup that fails fails the test.
#![allow(clippy::unwrap_used)]

use std::process::Command;

use tempfile::TempDir;
use ticketd_core::{CHAT_ID_VARIABLE, Status, TicketPatch, TicketTagColor, Workspace};

const EVERYDAY: &str = "00000000-0000-4000-8000-000000000001";

#[test]
fn closing_the_last_blocker_in_a_terminal_moves_the_waiting_ticket() {
    let temp = TempDir::new().unwrap();
    let database = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let mut status = |name: &str, kind: Status| {
        workspace
            .add_workspace_status(name, kind, TicketTagColor::Teal, None)
            .unwrap()
            .statuses
            .into_iter()
            .find(|status| status.name == name)
            .unwrap()
            .id
            .unwrap()
    };
    let waiting = status("Waiting for fix", Status::InProgress);
    let retest = status("Retesting", Status::InProgress);
    let changes = serde_json::from_value(serde_json::json!({ "changes": [{
        "kind": "save_step", "workflow": EVERYDAY, "id": waiting, "entries": {
            "who": {"kind": "nobody"},
            "outcomes": [{
                "id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38", "name": "Fixed",
                "to": {"kind": "step", "id": retest}
            }]
        }
    }]}))
    .unwrap();
    workspace.change_setup("nobody", &changes).unwrap();
    let test = workspace
        .create_ticket("Check the export")
        .unwrap()
        .reference;
    let bug = workspace.create_ticket("Split rows").unwrap().reference;
    workspace.add_dependency(&bug, &test, None).unwrap();
    workspace
        .change_ticket(
            &test,
            TicketPatch {
                project_status: Some(waiting),
                ..Default::default()
            },
        )
        .unwrap();
    drop(workspace);

    let closed = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["change", &bug, "--status", "Done"])
        .current_dir(temp.path())
        .env("TICKETD_TEST_WORKSPACE", &database)
        .env_remove(CHAT_ID_VARIABLE)
        .env_remove("TICKETD_AUTOMATION_RUN_ID")
        .env_remove("ANTIGRAVITY_SOURCE_METADATA")
        .env_remove("CODEX_TOOL_CALL_ID")
        .output()
        .unwrap();
    assert!(
        closed.status.success(),
        "{}",
        String::from_utf8_lossy(&closed.stderr)
    );

    let workspace = Workspace::open(&database).unwrap();
    let ticket = workspace.show_ticket(&test).unwrap();
    assert_eq!(ticket.place.unwrap().step.id, retest);
}
