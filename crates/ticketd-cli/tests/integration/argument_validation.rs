// Test helpers spawn the real executable; a failure to spawn should fail the test loudly.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(workspace: &std::path::Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .env("TICKETD_TEST_WORKSPACE", workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn limit_outside_one_to_one_hundred_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    for limit in ["0", "101"] {
        let output = run(&workspace, &["search", "", "--limit", limit], "");
        assert!(!output.status.success());
        assert!(stderr(&output).contains("1..=100"), "{}", stderr(&output));
    }
    assert!(
        run(&workspace, &["list", "--limit", "100"], "")
            .status
            .success()
    );
}

#[test]
fn invalid_status_lists_the_valid_ones_and_accepts_lowercase_and_hyphens() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    assert!(run(&workspace, &["create", "Task"], "").status.success());
    let output = run(&workspace, &["change", "T-KQ1", "--status", "nope"], "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("Todo, In progress, In review, Done, Canceled, Duplicate"),
        "{}",
        stderr(&output)
    );
    let output = run(
        &workspace,
        &["change", "T-KQ1", "--status", "in-progress"],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("In progress"));
}

#[test]
fn batch_shape_errors_name_the_operation_index() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let plan =
        r#"[{"operation":"create","name":"a","title":"A"},{"operation":"create","title":"B"}]"#;
    let output = run(&workspace, &["batch", "-"], plan);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("batch operation 1:"), "{message}");
    assert!(message.contains("`name`"), "{message}");
}

#[test]
fn file_read_errors_name_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let missing = dir.path().join("missing.json");
    let missing = missing.to_str().unwrap();
    for args in [vec!["batch", missing], vec!["write", missing]] {
        let output = run(&workspace, &args, "");
        assert!(stderr(&output).contains(missing), "{}", stderr(&output));
    }
}

#[test]
fn activity_brief_from_a_file_has_no_trailing_newline() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    assert!(run(&workspace, &["create", "Task"], "").status.success());
    let output = run(
        &workspace,
        &["activity", "add", "T-KQ1", "--file", "-"],
        "Started the work\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let activity: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(activity["brief"], "Started the work");
}

#[test]
fn unknown_reference_explains_the_format() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let output = run(&workspace, &["show", "42"], "");
    assert!(stderr(&output).contains("T-KQ12"), "{}", stderr(&output));
    let output = run(&workspace, &["show", "t-kq1"], "");
    assert!(
        stderr(&output).contains("did you mean 'T-KQ1'"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn ambiguous_checkout_names_the_matching_projects() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let repo_arg = repo.to_str().unwrap();
    let src_arg = repo.join("src");
    for (name, path) in [("Alpha", repo_arg), ("Dup", src_arg.to_str().unwrap())] {
        let output = run(&workspace, &["project", "create", name, path], "");
        assert!(output.status.success(), "{}", stderr(&output));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["create", "x"])
        .current_dir(repo.join("src"))
        .env("TICKETD_TEST_WORKSPACE", &workspace)
        .output()
        .unwrap();
    let message = stderr(&output);
    assert!(
        message.contains("Alpha") && message.contains("Dup"),
        "{message}"
    );
}

#[test]
fn markdown_list_bodies_starting_with_a_hyphen_are_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    assert!(run(&workspace, &["create", "Task"], "").status.success());
    let output = run(
        &workspace,
        &["change", "T-KQ1", "--body", "- [ ] first"],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let output = run(
        &workspace,
        &["document", "create", "--body", "- one\n- two"],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let ticket: serde_json::Value =
        serde_json::from_slice(&run(&workspace, &["show", "T-KQ1"], "").stdout).unwrap();
    assert_eq!(ticket["body"], "- [ ] first");
}

#[test]
fn chat_link_and_unlink_require_exactly_one_non_blank_target_with_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    for args in [
        &["chat", "link"][..],
        &["chat", "unlink"][..],
        &["chat", "link", "T-KQ1", "--plan", "p1"][..],
        &["chat", "unlink", "--plan", "p1", "--project", "pr1"][..],
        &["chat", "link", "   "][..],
        &["chat", "unlink", "--document", ""][..],
    ] {
        let output = run(&workspace, args, "");
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
    }

    for help_args in [
        &["chat", "link", "--help"][..],
        &["chat", "unlink", "--help"][..],
        &["chat", "links", "--help"][..],
    ] {
        let output = run(&workspace, help_args, "");
        assert!(
            output.status.success(),
            "{help_args:?}: {}",
            stderr(&output)
        );
    }
    assert!(!workspace.exists());
}

#[test]
fn a_project_status_is_managed_and_taken_by_name_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let folder = dir.path().to_str().unwrap();
    let project = json(&["project", "create", "Press kit", folder])["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p = project.as_str();
    json(&[
        "project",
        "status",
        "add",
        p,
        "Drafting",
        "--kind",
        "in-progress",
    ]);
    json(&[
        "project",
        "status",
        "edit",
        p,
        "Drafting",
        "--color",
        "teal",
        "--default",
    ]);
    let listed = json(&[
        "project", "status", "move", p, "Drafting", "--before", "Todo",
    ]);
    assert_eq!(listed["statuses"][0]["name"], "Drafting");
    assert_eq!(listed["statuses"][0]["default"], true);
    assert_eq!(json(&["project", "statuses", p]), listed);
    json(&[
        "project",
        "status",
        "add",
        p,
        "Waiting",
        "--kind",
        "in-progress",
    ]);
    let moved = json(&[
        "project",
        "status",
        "edit",
        p,
        "Waiting",
        "--kind",
        "in-review",
    ]);
    assert!(
        moved["statuses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|status| status["name"] == "Waiting" && status["kind"] == "In review")
    );

    let reference = json(&["create", "Film the reel", "--project", p])["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let changed = json(&["change", &reference, "--status", "drafting"]);
    assert_eq!(changed["status"], "In progress");
    assert_eq!(changed["project_status"]["name"], "Drafting");

    let output = run(&workspace, &["change", &reference, "--status", "nope"], "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("choose one of: Drafting, Todo, In progress"),
        "{}",
        stderr(&output)
    );

    // Lists and search take the name too, and a kind covers it.
    for args in [
        ["list", "--status", "drafting"].as_slice(),
        &["list", "--status", "in-progress", "--project", p],
        &["search", "reel", "--status", "Drafting", "--project", p],
    ] {
        assert_eq!(json(args)[0]["reference"], reference.as_str(), "{args:?}");
    }
    let output = run(&workspace, &["list", "--status", "nope"], "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("choose one of: Drafting, Todo"),
        "{}",
        stderr(&output)
    );

    let delete = ["project", "status", "delete", p, "Drafting"];
    let output = run(&workspace, &delete, "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("Drafting has 1 ticket;"),
        "{}",
        stderr(&output)
    );
    let removed = json(&[&delete[..], &["--to", "In progress"]].concat());
    assert_eq!(removed["tickets"][0]["reference"], reference.as_str());
    assert_eq!(
        json(&["show", &reference])["project_status"]["name"],
        "In progress"
    );
    let output = run(&workspace, &["project", "status", "delete", p, "Done"], "");
    assert!(
        stderr(&output).contains("Press kit needs one Done status."),
        "{}",
        stderr(&output)
    );

    // The list shows Canceled, which is built in.
    for args in [
        &["edit", p, "canceled", "--color", "teal"][..],
        &["move", p, "Canceled", "--before", "Todo"][..],
        &["delete", p, "Canceled"][..],
    ] {
        let output = run(&workspace, &[&["project", "status"], args].concat(), "");
        assert!(
            stderr(&output)
                .contains("'Canceled' is built in, so it isn't one of this Project's own statuses"),
            "{}",
            stderr(&output)
        );
    }
    let output = run(&workspace, &["project", "field", "delete", "--help"], "");
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("The field's name or ID"), "{help}");
}

#[test]
fn workspace_status_commands_preview_and_update_unlinked_tickets() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    assert_eq!(json(&["workspace", "statuses"])["owner"], "workspace");
    json(&[
        "workspace",
        "status",
        "add",
        "Drafting",
        "--kind",
        "in-progress",
    ]);
    let listed = json(&[
        "workspace",
        "status",
        "move",
        "Drafting",
        "--before",
        "Todo",
    ]);
    assert_eq!(listed["statuses"][0]["name"], "Drafting");
    let created = json(&["create", "Film the reel"]);
    let reference = created["reference"].as_str().unwrap();
    assert_eq!(created["project_status"]["name"], "Todo");
    let changed = json(&["change", reference, "--status", "DRAFTING"]);
    assert_eq!(changed["project_status"]["name"], "Drafting");
    assert_eq!(
        json(&["list", "--unlinked", "--status", "Drafting"])[0]["reference"],
        reference
    );

    let edit = [
        "workspace",
        "status",
        "edit",
        "Drafting",
        "--kind",
        "in-review",
    ];
    let preview = json(&[edit.as_slice(), &["--preview"]].concat());
    assert_eq!(preview["tickets"], 1);
    assert_eq!(json(&["show", reference])["status"], "In progress");
    json(&edit);
    assert_eq!(json(&["show", reference])["status"], "In review");

    let delete = ["workspace", "status", "delete", "Drafting", "--to", "Done"];
    let preview = json(&[delete.as_slice(), &["--preview"]].concat());
    assert_eq!(preview["tickets"], 1);
    assert_eq!(preview["target"]["name"], "Done");
    assert_eq!(
        json(&["show", reference])["project_status"]["name"],
        "Drafting"
    );
    assert_eq!(json(&delete)["tickets"][0]["reference"], reference);
    assert_eq!(json(&["show", reference])["project_status"]["name"], "Done");
}

#[test]
fn workspace_field_promote_keeps_the_id_and_a_project_ticket_value() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let project = json(&[
        "project",
        "create",
        "Campaign",
        dir.path().to_str().unwrap(),
    ]);
    let project = project["id"].as_str().unwrap();
    let original = json(&[
        "project",
        "field",
        "add",
        project,
        "Budget",
        "--type",
        "number",
        "--on-cards",
    ]);
    let ticket = json(&[
        "create",
        "Budget the campaign",
        "--project",
        project,
        "--field",
        "Budget=200",
    ]);
    let reference = ticket["reference"].as_str().unwrap();
    let promoted = json(&["workspace", "field", "promote", project, "Budget"]);
    assert_eq!(promoted["id"], original[0]["id"]);
    assert_eq!(promoted["workspace"], true);
    assert_eq!(promoted["on_cards"], true);
    assert_eq!(json(&["show", reference])["fields"], ticket["fields"]);
    assert_eq!(
        json(&["create", "Budget the next project", "--field", "Budget=300"])["fields"][0]["value"],
        300
    );
}

#[test]
fn project_field_commands_exclude_and_restore_an_inherited_field_without_losing_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let project = json(&[
        "project",
        "create",
        "Campaign",
        dir.path().to_str().unwrap(),
    ]);
    let project = project["id"].as_str().unwrap();
    json(&[
        "workspace",
        "field",
        "add",
        "Budget",
        "--type",
        "number",
        "--on-cards",
    ]);
    let ticket = json(&[
        "create",
        "Design the campaign",
        "--project",
        project,
        "--field",
        "Budget=200",
    ]);
    let ticket = ticket["reference"].as_str().unwrap();
    let fields = json(&[
        "project",
        "field",
        "edit",
        project,
        "Budget",
        "--on-cards",
        "false",
    ]);
    assert_eq!(fields[0]["on_cards"], false);
    assert_eq!(json(&["workspace", "fields"])[0]["on_cards"], true);
    json(&["project", "field", "delete", project, "Budget"]);
    assert_eq!(json(&["project", "fields", project]), serde_json::json!([]));
    assert_eq!(
        json(&["project", "fields", project, "--excluded"])[0]["name"],
        "Budget"
    );
    assert_eq!(json(&["show", ticket])["fields"][0]["value"], 200);
    assert_eq!(
        json(&["list", "--field", "Budget=200", "--sort", "Budget"])[0]["reference"],
        ticket
    );
    let fields = json(&["project", "field", "restore", project, "Budget"]);
    assert_eq!(fields[0]["on_cards"], false);
    assert_eq!(json(&["show", ticket])["fields"][0]["value"], 200);
}

#[test]
fn a_project_can_copy_shared_statuses_and_undo_choosing_built_in_statuses() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let project = json(&[
        "project",
        "create",
        "Press kit",
        dir.path().to_str().unwrap(),
    ]);
    let project = project["id"].as_str().unwrap();
    let statuses = json(&[
        "workspace",
        "status",
        "add",
        "Drafting",
        "--kind",
        "in-progress",
    ]);
    let shared = statuses["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|status| status["name"] == "Drafting")
        .unwrap();
    assert_eq!(
        json(&["workspace", "statuses"])["inheriting_projects"][0]["id"],
        project
    );
    let listed = json(&["project", "statuses", project]);
    assert_eq!(listed["source"], "workspace");
    assert_eq!(listed["statuses"], statuses["statuses"]);
    let ticket = json(&["create", "Film the reel", "--project", project]);
    let reference = ticket["reference"].as_str().unwrap();
    assert_eq!(
        json(&["change", reference, "--status", "Drafting"])["project_status"]["id"],
        shared["id"]
    );
    assert_eq!(
        json(&["list", "--project", project, "--status", "Drafting"])[0]["reference"],
        reference
    );
    let edited = json(&[
        "project",
        "status",
        "edit",
        project,
        shared["id"].as_str().unwrap(),
        "--name",
        "Working",
    ]);
    assert_eq!(edited["source"], "private");
    assert_eq!(
        json(&["workspace", "statuses"])["statuses"],
        statuses["statuses"]
    );
    assert_eq!(
        json(&["show", reference])["project_status"]["name"],
        "Working"
    );

    let preview = json(&["project", "status", "use", project, "built-in", "--preview"]);
    assert_eq!(preview["to"], "built_in");
    assert_eq!(preview["affected_tickets"], 1);
    assert_eq!(json(&["project", "statuses", project])["source"], "private");

    let change = json(&["project", "status", "use", project, "built-in"]);
    assert_eq!(change["result"], "applied");
    assert_eq!(
        json(&["project", "statuses", project])["source"],
        "built_in"
    );
    assert!(json(&["show", reference])["project_status"].is_null());

    let receipt = dir.path().join("receipt.json");
    std::fs::write(&receipt, change.to_string()).unwrap();
    let restored = json(&["project", "status", "undo-use", receipt.to_str().unwrap()]);
    assert_eq!(restored["source"], "private");
    assert_eq!(
        json(&["show", reference])["project_status"]["name"],
        "Working"
    );
}

#[test]
fn workspace_fields_are_managed_and_named_from_the_command_line_without_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    json(&["workspace", "field", "add", "Area", "--type", "single"]);
    json(&["workspace", "field", "option", "add", "Area", "Studio"]);
    assert_eq!(
        json(&["workspace", "fields"])[0]["options"][0]["name"],
        "Studio"
    );
    let ticket = json(&["create", "Book a space", "--field", "Area=Studio"]);
    let reference = ticket["reference"].as_str().unwrap();
    assert_eq!(ticket["fields"][0]["value"]["name"], "Studio");
    assert_eq!(
        json(&[
            "list",
            "--unlinked",
            "--field",
            "Area=Studio",
            "--sort",
            "Area"
        ])[0]["reference"],
        reference
    );
    assert_eq!(
        json(&["workspace", "field", "delete", "Area", "--preview"])["tickets"],
        1
    );
    assert_eq!(
        json(&["show", reference])["fields"][0]["value"]["name"],
        "Studio"
    );
    json(&["workspace", "field", "delete", "Area"]);
    assert!(json(&["show", reference]).get("fields").is_none());
    json(&["workspace", "field", "restore", "Area"]);
    assert_eq!(
        json(&["show", reference])["fields"][0]["value"]["name"],
        "Studio"
    );
}

#[test]
fn an_agent_is_assigned_and_cleared_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    // Only the person makes Agents, so the desktop's write makes this one.
    ticketd_core::Workspace::open(&workspace)
        .unwrap()
        .create_agent(ticketd_core::AgentChanges {
            name: Some("Folio".into()),
            ..Default::default()
        })
        .unwrap();
    let reference = json(&["create", "Film the reel"])["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let assigned = json(&["change", &reference, "--assigned-agent", "folio"]);
    assert_eq!(assigned["assigned_agent"]["name"], "Folio");
    assert_eq!(assigned["assigned_agent"]["available"], true);
    let unknown = run(
        &workspace,
        &["change", &reference, "--assigned-agent", "Nobody"],
        "",
    );
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("Folio"), "{}", stderr(&unknown));
    let cleared = json(&["change", &reference, "--clear-assigned-agent"]);
    assert_eq!(cleared.get("assigned_agent"), None);
    let history = json(&["history", &reference]);
    assert_eq!(history[0]["from_agent"], serde_json::Value::Null);
    assert_eq!(history[0]["to_agent"], "Folio");
}

#[test]
fn a_project_field_is_managed_and_filled_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let json = |args: &[&str]| -> serde_json::Value {
        let output = run(&workspace, args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let refused = |args: &[&str], words: &str| {
        let output = run(&workspace, args, "");
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(words),
            "{args:?}: {}",
            stderr(&output)
        );
    };
    let folder = dir.path().to_str().unwrap();
    let project = json(&["project", "create", "Press kit", folder])["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p = project.as_str();
    json(&[
        "project",
        "field",
        "add",
        p,
        "Publish date",
        "--type",
        "date",
    ]);
    json(&[
        "project",
        "field",
        "add",
        p,
        "Budget",
        "--type",
        "number",
        "--on-cards",
    ]);
    let listed = json(&[
        "project",
        "field",
        "move",
        p,
        "Budget",
        "--before",
        "Publish date",
    ]);
    assert_eq!(listed[0]["name"], "Budget");
    assert_eq!(listed[0]["on_cards"], true);
    json(&[
        "project",
        "field",
        "edit",
        p,
        "budget",
        "--name",
        "Ad budget",
        "--on-cards",
        "false",
    ]);
    assert_eq!(json(&["project", "fields", p])[0]["name"], "Ad budget");

    let created = json(&[
        "create",
        "Film the reel",
        "--project",
        p,
        "--field",
        "Publish date=2026-12-04",
    ]);
    let reference = created["reference"].as_str().unwrap().to_owned();
    assert_eq!(created["fields"][0]["value"], "2026-12-04");
    // Lists take the same names to filter and sort.
    json(&["create", "Plan the sale", "--project", p]);
    let titles = |args: &[&str]| -> Vec<String> {
        let mut all = vec!["list", "--project", p];
        all.extend(args);
        json(&all)
            .as_array()
            .unwrap()
            .iter()
            .map(|ticket| ticket["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        titles(&["--field", "publish date=before 2027-01-01"]),
        ["Film the reel"]
    );
    assert_eq!(
        titles(&["--no-field-value", "Publish date"]),
        ["Plan the sale"]
    );
    assert_eq!(
        titles(&["--sort", "Publish date", "--reverse"]),
        ["Film the reel", "Plan the sale"]
    );
    refused(&["list", "--field", "Reach=1"], "Publish date");

    let changed = json(&[
        "change",
        &reference,
        "--field",
        "Ad budget=-12.50",
        "--clear-field",
        "Publish date",
    ]);
    assert_eq!(changed["fields"][0]["value"], -12.5);
    assert_eq!(changed["fields"].as_array().unwrap().len(), 1);
    refused(
        &["change", &reference, "--field", "Ad budget=soon"],
        "a number",
    );
    refused(
        &["change", &reference, "--field", "Reach=1"],
        "Publish date",
    );

    assert_eq!(
        json(&["project", "field", "delete", p, "Ad budget"])["tickets"],
        1
    );
    assert!(json(&["show", &reference]).get("fields").is_none());
    json(&["project", "field", "restore", p, "Ad budget"]);
    assert_eq!(json(&["show", &reference])["fields"][0]["value"], -12.5);

    // A multiple choice repeats the flag, so a name may hold a comma.
    json(&["project", "field", "add", p, "Topics", "--type", "multiple"]);
    for name in ["paper", "Yes, later"] {
        json(&["project", "field", "option", "add", p, "Topics", name]);
    }
    let chosen = json(&[
        "change",
        &reference,
        "--field",
        "Topics=Yes, later",
        "--field",
        "Topics=paper",
    ]);
    assert_eq!(chosen["fields"][1]["value"][1]["name"], "Yes, later");
    let removal = json(&["project", "field", "option", "delete", p, "Topics", "paper"]);
    assert_eq!(removal["tickets"], 1);
    json(&["project", "field", "add", p, "Agent", "--type", "agent"]);
    refused(
        &["change", &reference, "--field", "Agent=folio"],
        "--assigned-agent",
    );
}

#[test]
fn create_with_an_unknown_ticket_type_refuses_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");

    let output = run(&workspace, &["create", "Task", "--type", "Bug"], "");
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let message = stderr(&output);
    assert!(
        message.contains("ticket type") && message.contains("Bug"),
        "{message}"
    );
    let list = run(&workspace, &["list"], "");
    assert!(list.status.success(), "{}", stderr(&list));
    assert_eq!(list.stdout, b"[]\n");
}

#[test]
fn setting_and_clearing_a_type_are_mutually_exclusive() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let output = run(
        &workspace,
        &["change", "T-KQ1", "--type", "Bug", "--clear-type"],
        "",
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("cannot be used with"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn ticket_type_settings_are_read_only_from_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("w.sqlite3");
    let output = run(
        &workspace,
        &["write", "-", "--request-id", "setup"],
        r#"{"operation":"change_setup","request":{"changes":[{"kind":"save_type","entries":{"name":"Bug"}}]}}"#,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("in the app"),
        "{}",
        stderr(&output)
    );
    let types = run(&workspace, &["types"], "");
    assert!(types.status.success(), "{}", stderr(&types));
    assert_eq!(types.stdout, b"[]\n");
}
