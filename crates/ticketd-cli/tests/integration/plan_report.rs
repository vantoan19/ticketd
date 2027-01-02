// Test helpers spawn the real executable; a failure to spawn should fail the test loudly.
#![allow(clippy::unwrap_used)]

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};
use ticketd_core::{AgentChanges, PlanReviewChange, Workspace};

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
fn a_report_is_given_with_its_points_and_read_back() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut workspace = Workspace::open(dir.join("workspace.sqlite3")).unwrap();
    let writer = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    drop(workspace);
    let plan = run(dir, &["plan", "create", "CSV export"])["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ticket = run(dir, &["create", "Keep line breaks"])["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    run(dir, &["plan", "add", &plan, &ticket]);
    run(dir, &["change", &ticket, "--status", "Done"]);

    let early = invoke(dir, &["plan", "report", &plan, "--brief", "Holds."]);
    let stderr = String::from_utf8_lossy(&early.stderr);
    assert!(!early.status.success(), "{stderr}");
    assert!(stderr.contains("ticket by ticket"), "{stderr}");

    Workspace::open(dir.join("workspace.sqlite3"))
        .unwrap()
        .change_plan_review(
            "once",
            &plan,
            PlanReviewChange::Choose {
                once: true,
                agent: Some(writer.id),
            },
        )
        .unwrap();

    let wrong = invoke(
        dir,
        &[
            "plan",
            "report",
            &plan,
            "--brief",
            "Holds.",
            "--point",
            "maybe|Line breaks",
        ],
    );
    assert_eq!(wrong.status.code(), Some(2));

    let point = format!("met|Keep line breaks|Iris's check|{ticket}");
    run(
        dir,
        &[
            "plan",
            "report",
            &plan,
            "--brief",
            "All 12 rows export.",
            "--point",
            &point,
            "--not-tried",
            "on macOS",
        ],
    );

    let review = run(dir, &["plan", "review", &plan]);
    let report = &review["report"];
    assert_eq!(report["brief"], "All 12 rows export.");
    assert_eq!(report["points"][0]["ticket"], ticket.as_str());
    assert_eq!(report["not_tried"][0], "on macOS");
    assert_eq!(report["current"], true);
}
