// Test helpers spawn the real executable; a failure to spawn should fail the test loudly.
#![allow(clippy::unwrap_used)]

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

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

fn usage_error(dir: &Path, args: &[&str], message: &str) {
    let output = invoke(dir, args);
    assert_eq!(output.status.code(), Some(2), "{args:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(message), "{args:?}: {stderr}");
}

fn plan(dir: &Path) -> String {
    run(dir, &["plan", "create", "Launch"])["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn evidence_add_new_and_edit_by_id_survive_retries_and_process_restart() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let plan = plan(dir);
    let add = |value: &str, flags: &[&str]| {
        let mut args = vec![
            "evidence", "add", "--plan", &plan, "--kind", "commit", "--name", "Revision",
            "--value", value,
        ];
        args.extend_from_slice(flags);
        run(dir, &args)
    };
    let first = add("abc", &[]);
    let separate = add("def", &["--new", "--request-id", "new"]);
    assert_ne!(first["id"], separate["id"]);
    assert_eq!(separate, add("def", &["--new", "--request-id", "new"]));
    let updated = add("ghi", &["--request-id", "upsert"]);
    assert_eq!(first["id"], updated["id"]);
    assert_eq!(updated, add("ghi", &["--request-id", "upsert"]));
    let edit_args = [
        "evidence",
        "edit",
        "--plan",
        &plan,
        separate["id"].as_str().unwrap(),
        "--kind",
        "commit",
        "--name",
        "Revision",
        "--value",
        "jkl",
        "--request-id",
        "edit",
    ];
    let edited = run(dir, &edit_args);
    assert_eq!(edited, run(dir, &edit_args));
    let list = run(dir, &["evidence", "list", "--plan", &plan]);
    assert_eq!(list[0]["versions"].as_array().unwrap().len(), 1);
    assert_eq!(list[0]["versions"][0]["value"], "abc");
    assert_eq!(list[1]["versions"][0]["value"], "def");
    assert_eq!(list[1]["value"], "jkl");
    assert_eq!(list.as_array().unwrap().len(), 2);
}

#[test]
fn plan_updates_round_trip_through_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    let added = run(
        dir,
        &[
            "activity",
            "add",
            "--plan",
            &plan,
            "--brief",
            "Core is done",
            "--agent",
            "codex",
        ],
    );
    assert_eq!(added["brief"], "Core is done");
    assert_eq!(added["plan_id"], plan.as_str());
    let id = added["id"].as_str().unwrap();

    let shown = run(dir, &["activity", "show", "--plan", &plan, id]);
    assert_eq!(shown["id"], id);
    let edited = run(
        dir,
        &[
            "activity",
            "edit",
            "--plan",
            &plan,
            id,
            "--brief",
            "Core and CLI are done",
        ],
    );
    assert_eq!(edited["brief"], "Core and CLI are done");

    let feed = run(dir, &["activity", "list", "--plan", &plan]);
    assert_eq!(feed[0]["type"], "authored");
    assert_eq!(feed[0]["update"]["id"], id);
    let updates = run(dir, &["activity", "list", "--plan", &plan, "--updates"]);
    assert_eq!(updates.as_array().unwrap().len(), 1);

    run(dir, &["plan", "rename", &plan, "Launch 2"]);
    let all = run(dir, &["activity", "list", "--plan", &plan, "--all"]);
    assert!(
        all.as_array().unwrap().iter().any(|entry| {
            entry["type"] == "automatic" && entry["event"]["kind"] == "plan_renamed"
        })
    );
    let updates = run(dir, &["activity", "list", "--plan", &plan, "--updates"]);
    assert!(
        updates
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["type"] == "authored")
    );

    let deleted = run(dir, &["activity", "delete", "--plan", &plan, id]);
    assert_eq!(deleted["ok"], true);
}

#[test]
fn plan_updates_accept_a_request_id_and_details() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    let details = dir.join("details.md");
    std::fs::write(&details, "# Findings\n\nAll good").unwrap();
    let args = [
        "activity",
        "add",
        "--plan",
        &plan,
        "--brief",
        "Report",
        "--details-file",
        details.to_str().unwrap(),
        "--request-id",
        "r1",
    ];
    let first = run(dir, &args);
    let second = run(dir, &args);
    assert_eq!(first, second);
    assert!(first["supporting_document_id"].is_string());
    assert_eq!(
        run(dir, &["activity", "list", "--plan", &plan])
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn plan_evidence_round_trips_and_stays_off_member_tickets() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    let ticket = run(dir, &["create", "Member"]);
    let reference = ticket["reference"].as_str().unwrap();
    run(dir, &["plan", "add", &plan, reference]);
    run(
        dir,
        &[
            "evidence", "add", reference, "--kind", "commit", "--name", "ticket", "--value", "aaa",
        ],
    );

    let added = run(
        dir,
        &[
            "evidence", "add", "--plan", &plan, "--kind", "branch", "--name", "branch", "--value",
            "impl/x",
        ],
    );
    assert_eq!(added["kind"], "branch");
    let id = added["id"].as_str().unwrap();
    let listed = run(dir, &["evidence", "list", "--plan", &plan]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(
        run(dir, &["evidence", "list", reference])
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let edited = run(
        dir,
        &[
            "evidence", "edit", "--plan", &plan, id, "--kind", "branch", "--name", "branch",
            "--value", "impl/y",
        ],
    );
    assert_eq!(edited["value"], "impl/y");
    assert_eq!(
        run(dir, &["evidence", "delete", "--plan", &plan, id])["ok"],
        true
    );
    assert!(
        run(dir, &["evidence", "list", "--plan", &plan])
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn plan_files_attach_list_link_and_detach() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    let source = dir.join("notes.txt");
    std::fs::write(&source, b"notes").unwrap();
    let file = run(
        dir,
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--plan",
            &plan,
        ],
    );
    let id = file["id"].as_str().unwrap();
    let listed = run(dir, &["attachment", "list", "--plan", &plan]);
    assert_eq!(listed[0]["id"], id);

    let detached = run(dir, &["attachment", "detach", id, "--plan", &plan]);
    assert_eq!(detached["id"], plan.as_str());
    assert!(
        run(dir, &["attachment", "list", "--plan", &plan])
            .as_array()
            .unwrap()
            .is_empty()
    );
    run(dir, &["attachment", "link", id, "--plan", &plan]);
    assert_eq!(
        run(dir, &["attachment", "list", "--plan", &plan])
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn archived_plans_accept_record_writes() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    run(dir, &["plan", "archive", &plan]);
    run(
        dir,
        &["activity", "add", "--plan", &plan, "--brief", "Wrapped up"],
    );
    run(
        dir,
        &[
            "evidence",
            "add",
            "--plan",
            &plan,
            "--kind",
            "verification",
            "--name",
            "check",
            "--value",
            "ok",
        ],
    );
    let source = dir.join("a.txt");
    std::fs::write(&source, b"a").unwrap();
    run(
        dir,
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--plan",
            &plan,
        ],
    );
}

#[test]
fn plan_context_summarises_the_plan_story() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    let empty = run(dir, &["plan", "context", &plan]);
    assert!(empty["latest_update"].is_null());
    assert_eq!(empty["update_count"], 0);

    let update = run(
        dir,
        &[
            "activity",
            "add",
            "--plan",
            &plan,
            "--brief",
            "Halfway there",
        ],
    );
    run(
        dir,
        &[
            "evidence", "add", "--plan", &plan, "--kind", "commit", "--name", "core", "--value",
            "abc",
        ],
    );
    let source = dir.join("a.txt");
    std::fs::write(&source, b"a").unwrap();
    run(
        dir,
        &[
            "attachment",
            "add",
            source.to_str().unwrap(),
            "--plan",
            &plan,
        ],
    );
    let context = run(dir, &["plan", "context", &plan]);
    assert_eq!(context["update_count"], 1);
    assert_eq!(context["latest_update"]["id"], update["id"]);
    assert_eq!(
        context["latest_update"]["fetch"],
        format!(
            "ticketd activity show --plan {plan} {}",
            update["id"].as_str().unwrap()
        )
    );
    assert_eq!(context["evidence"][0]["name"], "core");
    assert_eq!(context["evidence_omitted"], false);
    assert_eq!(context["files"].as_array().unwrap().len(), 1);
    assert_eq!(context["files_omitted"], false);
}

#[test]
fn a_ticket_and_a_plan_together_or_neither_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let plan = plan(dir);
    let both = "cannot be used with";
    for args in [
        vec!["activity", "add", "T-1", "--plan", &plan, "--brief", "x"],
        vec!["activity", "list", "T-1", "--plan", &plan],
        vec![
            "evidence", "add", "T-1", "--plan", &plan, "--kind", "commit", "--name", "n",
            "--value", "v",
        ],
        vec!["evidence", "list", "T-1", "--plan", &plan],
        vec![
            "attachment",
            "add",
            "f.txt",
            "--ticket",
            "T-1",
            "--plan",
            &plan,
        ],
        vec!["attachment", "list", "--ticket", "T-1", "--plan", &plan],
        vec!["attachment", "link", "F", "T-1", "--plan", &plan],
        vec!["attachment", "detach", "F", "T-1", "--plan", &plan],
    ] {
        usage_error(dir, &args, both);
    }
    usage_error(
        dir,
        &[
            "activity", "edit", "T-1", "U-1", "--plan", &plan, "--brief", "x",
        ],
        "give either <TICKET> or --plan <ID>, not both",
    );
    usage_error(
        dir,
        &["activity", "show", "T-1", "U-1", "--plan", &plan],
        "give either <TICKET> or --plan <ID>, not both",
    );
    usage_error(
        dir,
        &["evidence", "delete", "T-1", "E-1", "--plan", &plan],
        "give either <TICKET> or --plan <ID>, not both",
    );

    let missing = "give <TICKET> or --plan <ID>";
    for args in [
        vec!["activity", "add", "--brief", "x"],
        vec!["activity", "list"],
        vec!["evidence", "list"],
        vec!["activity", "show"],
        vec!["activity", "delete", "U-1"],
        vec![
            "evidence", "edit", "--kind", "commit", "--name", "n", "--value", "v",
        ],
        vec!["attachment", "link", "F"],
        vec!["attachment", "detach", "F"],
    ] {
        let output = invoke(dir, &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(missing) || stderr.contains("required arguments"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn ticket_activity_can_be_limited_to_updates() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let ticket = run(dir, &["create", "Work"]);
    let reference = ticket["reference"].as_str().unwrap();
    run(dir, &["change", reference, "--status", "In progress"]);
    run(dir, &["activity", "add", reference, "--brief", "Update"]);
    let all = run(dir, &["activity", "list", reference, "--all"]);
    let updates = run(dir, &["activity", "list", reference, "--updates"]);
    assert!(all.as_array().unwrap().len() > updates.as_array().unwrap().len());
    assert_eq!(updates.as_array().unwrap().len(), 1);
    usage_error(
        dir,
        &["activity", "list", reference, "--all", "--updates"],
        "cannot be used with",
    );
}

#[test]
fn plan_help_points_to_the_plan_flag() {
    let dir = tempfile::tempdir().unwrap();
    let output = invoke(dir.path(), &["plan", "--help"]);
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("never on a master ticket"), "{help}");
    assert!(help.contains("ticketd activity add --plan <ID>"), "{help}");
    assert!(help.contains("ticketd evidence add --plan <ID>"), "{help}");
    assert!(
        help.contains("ticketd attachment link <FILE_ID> --plan <ID>"),
        "{help}"
    );
}
