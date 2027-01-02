//! The JSON every command prints follows four rules, because agents parse it:
//! counts are snake_case, a write with nothing to return prints `{"ok":true}`, keys
//! keep the declaration order of the record they describe, and `latest_update` has
//! one shape.

use std::path::Path;
use std::process::{Command, Output};

// Clippy only exempts #[test] functions from the unwrap lint, not their helpers.
#[allow(clippy::unwrap_used)]
fn invoke(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir)
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .current_dir(dir)
        .output()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn text(dir: &Path, args: &[&str]) -> String {
    let output = invoke(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

#[allow(clippy::unwrap_used)]
fn json(dir: &Path, args: &[&str]) -> serde_json::Value {
    serde_json::from_str(&text(dir, args)).unwrap()
}

#[allow(clippy::unwrap_used)]
pub(super) fn save_type(
    workspace: &mut ticketd_core::Workspace,
    request_id: &str,
    id: Option<String>,
    entries: ticketd_core::TypeEntries,
) {
    use ticketd_core::{SetupAnswer, SetupChange, SetupRequest};
    let mut request = SetupRequest {
        changes: vec![SetupChange::SaveType { id, entries }],
        basis: None,
        moves: Default::default(),
    };
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    assert!(matches!(
        workspace.change_setup(request_id, &request).unwrap(),
        SetupAnswer::Applied(_)
    ));
}

#[test]
fn ticket_type_is_readable_and_current_in_json_and_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    assert_eq!(json(root, &["types"]), serde_json::json!([]));

    let agent = json(root, &["agent", "create", "Reviewer"]);
    save_type(
        &mut workspace,
        "add-bug",
        None,
        ticketd_core::TypeEntries {
            name: Some("Bug".into()),
            description: Some("## Reproduction".into()),
            agent_id: Some(Some(agent["agent"]["id"].as_str().unwrap().to_owned())),
            instructions: Some("Reproduce before editing.".into()),
            ..Default::default()
        },
    );
    let types = json(root, &["types"]);
    assert_eq!(types.as_array().unwrap().len(), 1);
    let bug = json(root, &["types", "show", "bug"]);
    assert_eq!(bug, types[0]);
    json(
        root,
        &[
            "workspace",
            "field",
            "add",
            "Observed",
            "--type",
            "text",
            "--types",
            "Bug",
        ],
    );

    // `--` asks the full parser to handle an unambiguously positional title.
    for args in [
        &[
            "create",
            "Fast",
            "--type",
            "BUG",
            "--field",
            "Observed=Crash",
        ][..],
        &[
            "create",
            "--type=BUG",
            "--field",
            "Observed=Crash",
            "--",
            "Full",
        ][..],
    ] {
        let made = json(root, args);
        assert_eq!(made["ticket_type"]["id"], bug["id"]);
        assert_eq!(made["body"], "## Reproduction");
        assert_eq!(made["assigned_agent"]["name"], "Reviewer");
        assert_eq!(made["fields"][0]["value"], "Crash");
    }

    let shown = json(root, &["show", "T-KQ1"]);
    assert_eq!(shown["type_instructions"], "Reproduce before editing.");
    let human = text(root, &["show", "T-KQ1", "--text"]);
    assert!(human.contains("Ticket type: Bug"), "{human}");
    assert!(human.contains("Reproduce before editing."), "{human}");

    save_type(
        &mut workspace,
        "edit-bug",
        Some(bug["id"].as_str().unwrap().to_owned()),
        ticketd_core::TypeEntries {
            instructions: Some("Save the exact error first.".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        json(root, &["show", "T-KQ1"])["type_instructions"],
        "Save the exact error first."
    );
}

#[test]
fn changing_and_clearing_a_type_preserves_written_description_and_reports_unknown_choices() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    for name in ["Bug", "Feature request"] {
        save_type(
            &mut workspace,
            name,
            None,
            ticketd_core::TypeEntries {
                name: Some(name.into()),
                description: Some("Starting description".into()),
                ..Default::default()
            },
        );
    }

    let untyped = json(root, &["create", "Investigate checkout"]);
    assert!(untyped.get("ticket_type").is_none());
    assert!(untyped.get("type_instructions").is_none());
    let changed = json(
        root,
        &[
            "change",
            "T-KQ1",
            "--body",
            "Already investigated",
            "--type=bug",
        ],
    );
    assert_eq!(changed["ticket_type"]["name"], "Bug");
    assert_eq!(changed["body"], "Already investigated");

    let changed = json(
        root,
        &["change", "--type", "Feature request", "--", "T-KQ1"],
    );
    assert_eq!(changed["ticket_type"]["name"], "Feature request");
    assert_eq!(changed["body"], "Already investigated");

    let unknown = invoke(root, &["change", "T-KQ1", "--type", "Maintenance"]);
    assert_eq!(unknown.status.code(), Some(1));
    let message = String::from_utf8_lossy(&unknown.stderr);
    for name in ["Maintenance", "Bug", "Feature request"] {
        assert!(message.contains(name), "{message}");
    }
    assert_eq!(json(root, &["show", "T-KQ1"]), changed);

    for (assign, clear) in [
        (
            &["change", "T-KQ1", "--type", "Bug"][..],
            &["change", "T-KQ1", "--clear-type"][..],
        ),
        (
            &["change", "--type", "Bug", "--", "T-KQ1"][..],
            &["change", "--clear-type", "--", "T-KQ1"][..],
        ),
    ] {
        assert_eq!(json(root, assign)["ticket_type"]["name"], "Bug");
        let cleared = json(root, clear);
        assert!(cleared.get("ticket_type").is_none());
        assert_eq!(cleared["body"], "Already investigated");
    }
}

#[test]
fn one_cli_write_changes_thirty_ticket_types_and_one_undo_takes_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    for name in ["Bug", "Feature request"] {
        save_type(
            &mut workspace,
            name,
            None,
            ticketd_core::TypeEntries {
                name: Some(name.into()),
                ..Default::default()
            },
        );
    }
    let tickets: Vec<_> = (1..=30)
        .map(|index| {
            workspace
                .create_ticket(&format!("Ticket {index}"))
                .unwrap()
                .reference
        })
        .collect();
    let change_path = root.join("change.json");
    std::fs::write(
        &change_path,
        serde_json::to_vec(&serde_json::json!({
            "operation": "change_tickets",
            "tickets": tickets,
            "ticket_type": "Bug"
        }))
        .unwrap(),
    )
    .unwrap();
    let change_path = change_path.to_str().unwrap();
    let args = &["write", change_path, "--request-id", "set-bug"];
    let changed = json(root, args);
    assert_eq!(json(root, args), changed);
    let changed_tickets = changed["value"]["tickets"].as_array().unwrap();
    assert_eq!(changed_tickets.len(), 30);
    assert!(
        changed_tickets
            .iter()
            .all(|ticket| ticket["ticket_type"]["name"] == "Bug")
    );

    json(root, &["change", &tickets[0], "--type", "Feature request"]);
    let undo_path = root.join("undo.json");
    std::fs::write(
        &undo_path,
        serde_json::to_vec(&serde_json::json!({
            "operation": "undo_change_tickets",
            "change": changed["value"]["change"]
        }))
        .unwrap(),
    )
    .unwrap();
    let undone = json(
        root,
        &[
            "write",
            undo_path.to_str().unwrap(),
            "--request-id",
            "undo-bug",
        ],
    );
    assert_eq!(undone["value"]["tickets"].as_array().unwrap().len(), 29);
    assert_eq!(
        undone["value"]["skipped_tickets"],
        serde_json::json!([tickets[0]])
    );
    let current = json(root, &["list", "--limit", "30"]);
    let types: Vec<_> = current
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|ticket| ticket.get("ticket_type"))
        .collect();
    assert_eq!(types.len(), 1);
    assert_eq!(types[0]["name"], "Feature request");
}

#[test]
fn atomic_batches_accept_type_patches_and_refuse_unknown_names_without_partial_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    save_type(
        &mut workspace,
        "bug",
        None,
        ticketd_core::TypeEntries {
            name: Some("Bug".into()),
            ..Default::default()
        },
    );
    let first = workspace.create_ticket("First").unwrap().reference;
    let second = workspace.create_ticket("Second").unwrap().reference;
    let batch = root.join("batch.json");
    let mut operations = serde_json::json!([
        {"operation": "change", "ticket": first, "change": {"ticket_type": "Bug"}},
        {"operation": "change", "ticket": second, "change": {"ticket_type": "Unknown"}}
    ]);
    std::fs::write(&batch, serde_json::to_vec(&operations).unwrap()).unwrap();
    let args = &["batch", batch.to_str().unwrap()];
    let refused = invoke(root, args);
    assert_eq!(refused.status.code(), Some(1));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(
        error.contains("Unknown") && error.contains("Bug"),
        "{error}"
    );
    assert!(json(root, &["show", &first]).get("ticket_type").is_none());

    operations[1]["change"]["ticket_type"] = serde_json::json!("Bug");
    std::fs::write(&batch, serde_json::to_vec(&operations).unwrap()).unwrap();
    let changed = json(root, args);
    assert_eq!(changed[0]["ticket_type"]["name"], "Bug");
    assert_eq!(changed[1]["ticket_type"]["name"], "Bug");

    operations[0]["change"]["ticket_type"] = serde_json::Value::Null;
    std::fs::write(&batch, serde_json::to_vec(&operations).unwrap()).unwrap();
    let changed = json(root, args);
    assert!(changed[0].get("ticket_type").is_none());
    assert_eq!(changed[1]["ticket_type"]["name"], "Bug");
}

#[test]
fn cli_inspects_tag_groups_and_replaces_a_group_value_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let group = ticketd_core::Workspace::open(root.join("workspace.sqlite3"))
        .unwrap()
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    let vocabulary = json(root, &["tag-groups"]);
    assert_eq!(vocabulary["groups"][0]["name"], "Type");
    assert_eq!(vocabulary["tags"][0]["name"], "bug");
    assert_eq!(vocabulary["tags"][0]["group_id"], group.id);

    json(root, &["create", "Classify a ticket"]);
    json(root, &["add-tag", "T-KQ1", "bug"]);
    let changed = json(root, &["add-tag", "T-KQ1", " DESIGN "]);
    assert_eq!(changed["tags"], serde_json::json!(["design"]));
    assert_eq!(json(root, &["show", "T-KQ1"])["tags"], changed["tags"]);
}

#[test]
fn plan_context_counts_use_the_same_snake_case_keys_as_plan_show() {
    let dir = tempfile::tempdir().unwrap();
    let plan = json(dir.path(), &["plan", "create", "Launch"]);
    let plan_id = plan["id"].as_str().unwrap();
    json(dir.path(), &["create", "One", "--plan", plan_id]);
    json(dir.path(), &["create", "Two", "--plan", plan_id]);
    json(dir.path(), &["change", "T-KQ2", "--status", "In progress"]);
    let context = text(dir.path(), &["plan", "context", plan_id]);
    let shown = text(dir.path(), &["plan", "show", plan_id]);
    let counts = |printed: &str| {
        serde_json::from_str::<serde_json::Value>(printed).unwrap()["counts"].clone()
    };
    assert_eq!(counts(&context), counts(&shown));
    assert_eq!(counts(&context)["todo"], 1);
    assert_eq!(counts(&context)["in_progress"], 1);
    assert!(counts(&context).get("Todo").is_none());
    // Counts print in declaration order, as `plan show` does, and ticket status
    // values keep their display spelling.
    assert!(context.contains(
        r#""counts":{"todo":1,"in_progress":1,"in_review":0,"done":0,"canceled":0,"duplicate":0}"#
    ));
    let printed: serde_json::Value = serde_json::from_str(&context).unwrap();
    assert_eq!(printed["tickets"][1]["status"], "In progress");
}

#[test]
fn writes_with_nothing_to_return_print_ok() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    json(path, &["create", "Ship"]);
    let evidence = json(
        path,
        &[
            "evidence", "add", "T-KQ1", "--kind", "branch", "--name", "B", "--value", "main",
        ],
    );
    let activity = json(path, &["activity", "add", "T-KQ1", "--brief", "Started"]);
    let document = json(path, &["document", "create", "--body", "Hello"]);
    let document = document["id"].as_str().unwrap();
    let ok = r#"{"ok":true}"#;
    assert_eq!(
        text(
            path,
            &[
                "evidence",
                "delete",
                "T-KQ1",
                evidence["id"].as_str().unwrap()
            ]
        ),
        ok
    );
    assert_eq!(
        text(
            path,
            &[
                "activity",
                "delete",
                "T-KQ1",
                activity["id"].as_str().unwrap()
            ]
        ),
        ok
    );
    assert_eq!(text(path, &["document", "tag", document, "design"]), ok);
    assert_eq!(text(path, &["document", "pin", document]), ok);
    let backup = path.join("export.json");
    assert_eq!(
        text(path, &["export", "--file", backup.to_str().unwrap()]),
        ok
    );
}

#[test]
fn document_writes_print_keys_in_the_order_document_show_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let document = json(path, &["document", "create", "--body", "Hello"]);
    let id = document["id"].as_str().unwrap();
    for command in ["keep", "trash", "restore"] {
        let printed = text(path, &["document", command, id]);
        assert_eq!(printed, text(path, &["document", "show", id]), "{command}");
        assert!(printed.starts_with(r#"{"id":"#), "{command}");
    }
    // Commands that build a page by hand also follow the record's own order.
    let page = text(path, &["document", "read", id]);
    assert!(
        page.starts_with(&format!(r#"{{"id":"{id}","title":"#)),
        "{page}"
    );
}

#[test]
fn latest_update_rows_carry_one_latest_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    json(path, &["create", "First"]);
    let activity = json(path, &["activity", "add", "T-KQ1", "--brief", "Hi"]);
    let plain = json(path, &["list"]);
    for rows in [
        json(path, &["list", "--latest-update"]),
        json(path, &["search", "First", "--latest-update"]),
    ] {
        let row = &rows[0];
        assert_eq!(row["latest_update"]["brief"]["text"], "Hi");
        assert_eq!(row["latest_update"].as_object().unwrap().len(), 7);
        assert_eq!(row["latest_update"]["origin"], activity["origin"]);
        let ticket = row["ticket"].as_object().unwrap();
        assert!(!ticket.contains_key("latest_update"));
        // Everything else about the ticket is what a plain list prints.
        let mut expected = plain[0].as_object().unwrap().clone();
        expected.remove("latest_update");
        assert_eq!(*ticket, expected);
    }
    // The raw text keeps the ticket's own order and puts the update after it.
    let raw = text(path, &["list", "--latest-update"]);
    assert!(raw.starts_with(r#"[{"ticket":{"id":"#), "{raw}");
    assert!(
        raw.contains(r#"},"latest_update":{"activity_id":"#),
        "{raw}"
    );
}

#[test]
fn reminders_backups_and_restores_print_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    json(path, &["create", "Remember"]);
    assert_eq!(
        text(path, &["reminder", "show", "T-KQ1"]),
        r#"{"reference":"T-KQ1","due_at":null}"#
    );
    let set = json(path, &["reminder", "set", "T-KQ1", "2030-01-01T00:00:00Z"]);
    assert_eq!(set["reference"], "T-KQ1");
    assert!(set["due_at"].as_str().unwrap().starts_with("2030-01-01"));
    assert_eq!(
        text(path, &["reminder", "dismiss", "T-KQ1"]),
        r#"{"dismissed":true}"#
    );
    assert_eq!(
        text(path, &["reminder", "dismiss", "T-KQ1"]),
        r#"{"dismissed":false}"#
    );
    let backup = path.join("backup.sqlite3");
    let backup = backup.to_str().unwrap();
    assert_eq!(json(path, &["backup", backup])["path"], backup);
    let restored = json(path, &["restore-workspace", backup]);
    assert_eq!(restored.as_object().unwrap().len(), 2);
    assert!(restored["restored"].is_string());
    assert!(restored["safety_backup"].is_string());
}

#[test]
fn a_documents_one_line_summary_is_set_changed_and_cleared_and_shown_in_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let plain = json(path, &["document", "create", "--body", "Hello"]);
    assert!(plain["summary"].is_null());

    let created = json(
        path,
        &[
            "document",
            "create",
            "--title",
            "Report",
            "--summary",
            "Shipped in a1b2c3d.\nOne open question.",
            "--body",
            "# Report\n\nA long body.",
        ],
    );
    let id = created["id"].as_str().unwrap();
    // A line break is collapsed to a space.
    assert_eq!(created["summary"], "Shipped in a1b2c3d. One open question.");

    let summary_of = |rows: serde_json::Value| rows[0]["summary"].clone();
    assert_eq!(
        json(path, &["document", "show", id])["summary"],
        "Shipped in a1b2c3d. One open question."
    );
    assert_eq!(
        summary_of(json(path, &["document", "search", "Report"])),
        "Shipped in a1b2c3d. One open question."
    );
    let recent = json(path, &["document", "recent"]);
    let row = recent
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap();
    assert_eq!(row["summary"], "Shipped in a1b2c3d. One open question.");
    assert_eq!(
        json(path, &["document", "read", id])["summary"],
        "Shipped in a1b2c3d. One open question."
    );

    // A change of summary alone is a change; the body stays.
    let changed = json(path, &["document", "change", id, "--summary", "Done."]);
    assert_eq!(changed["summary"], "Done.");
    assert_eq!(changed["body"], "# Report\n\nA long body.");
    // A change of body alone keeps the summary.
    let edited = json(path, &["document", "change", id, "--body", "New."]);
    assert_eq!(edited["summary"], "Done.");

    // An empty value clears it.
    let cleared = json(path, &["document", "change", id, "--summary", ""]);
    assert!(cleared["summary"].is_null());
    assert!(json(path, &["document", "show", id])["summary"].is_null());
}

#[test]
fn cli_filters_named_group_choices_and_empty_values() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    workspace
        .create_ticket_tag_group("Type", &["bug".into(), "design".into()])
        .unwrap();
    workspace
        .create_ticket_tag_group("Product Area", &["desktop".into(), "cli".into()])
        .unwrap();

    for (title, tags) in [
        ("Review bug", &["bug", "desktop", "ui", "qa"][..]),
        ("Review design", &["design", "desktop", "ui", "qa"][..]),
        ("Review later", &["desktop", "ui", "qa"][..]),
        ("Review CLI", &["bug", "cli", "ui", "qa"][..]),
        ("Review UI only", &["bug", "desktop", "ui"][..]),
    ] {
        let ticket = workspace.create_ticket(title).unwrap();
        for tag in tags {
            workspace.add_tag(&ticket.reference, tag).unwrap();
        }
    }
    let list_titles = |args: &[&str]| {
        json(root, args)
            .as_array()
            .unwrap()
            .iter()
            .map(|result| result["title"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        list_titles(&[
            "search",
            "review",
            "--tag-group",
            "type",
            " BUG ",
            "--tag-group",
            "Type",
            "design",
            "--tag-group",
            "Product Area",
            "desktop",
            "--tag",
            "ui",
            "--tag",
            "qa",
        ]),
        ["Review design", "Review bug"]
    );
    assert_eq!(
        list_titles(&[
            "list",
            "--no-tag-in-group",
            "Type",
            "--tag-group",
            "Type",
            "design",
            "--tag-group",
            "Product Area",
            "desktop",
        ]),
        ["Review later", "Review design"]
    );
    assert_eq!(
        list_titles(&["list", "--no-tag-in-group", "Type", "--tag", "desktop"]),
        ["Review later"]
    );
    assert_eq!(
        list_titles(&["list", "--tag", "bug", "--tag", "desktop"]),
        ["Review UI only", "Review bug"]
    );
}

#[allow(clippy::unwrap_used)]
fn scope_review_group(root: &Path) {
    use ticketd_core::{
        TagCollection, TicketTagMove, TicketTagMoveDestination, Workspace, WriteRequest,
    };

    let mut workspace = Workspace::open(root.join("workspace.sqlite3")).unwrap();
    let group = workspace
        .create_ticket_tag_group("Review stage", &["draft".into(), "reviewed".into()])
        .unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id,
            scope: [TagCollection::Documents, TagCollection::Files].into(),
        },
        tags: vec![],
    };
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    workspace
        .write(
            Some("scope review group"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![],
            },
        )
        .unwrap();
}

#[test]
fn cli_document_tags_replace_and_clear_scoped_group_choices_and_filter_results() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    scope_review_group(root);
    let guide = json(root, &["document", "create", "--title", "Review runbook"]);
    let id = guide["id"].as_str().unwrap();
    let other = json(root, &["document", "create", "--title", "Other runbook"]);
    let untagged = other["id"].as_str().unwrap();

    for name in ["draft", " RESEARCH ", "reviewed"] {
        json(root, &["document", "tag", id, name]);
    }
    assert_eq!(
        json(root, &["document", "tags", id]),
        serde_json::json!(["research", "reviewed"])
    );

    let legacy = json(root, &["document", "search", "", "--tag", " Research "]);
    assert_eq!(legacy.as_array().unwrap().len(), 1);
    assert_eq!(legacy[0]["id"], id);
    assert_eq!(
        json(root, &["document", "search", "runbook", "--tag", " "]),
        serde_json::json!([])
    );
    let filtered = json(
        root,
        &[
            "document",
            "search",
            "runbook",
            "--tag",
            "research",
            "--tag-group",
            " REVIEW STAGE ",
            " REVIEWED ",
            "--no-tag-in-group",
            "Review stage",
        ],
    );
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert_eq!(filtered[0]["id"], id);

    json(root, &["document", "tag", id, "reviewed", "--remove"]);
    assert_eq!(
        json(root, &["document", "tags", id]),
        serde_json::json!(["research"])
    );
    assert_eq!(
        json(
            root,
            &[
                "document",
                "search",
                "",
                "--tag-group",
                "Review stage",
                "reviewed"
            ]
        ),
        serde_json::json!([])
    );
    let recent = json(
        root,
        &[
            "document",
            "recent",
            "--tag",
            "research",
            "--no-tag-in-group",
            "Review stage",
        ],
    );
    assert_eq!(recent.as_array().unwrap().len(), 1);
    assert_eq!(recent[0]["id"], id);
    let filtered = json(root, &["document", "recent", "--untagged"]);
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert_eq!(filtered[0]["id"], untagged);
}

#[test]
fn cli_filters_attachment_search_before_paging_and_keeps_ticket_groups_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    scope_review_group(root);
    let upload = |name: &str| {
        let path = root.join(name);
        std::fs::write(&path, b"fixture").unwrap();
        let upload = json(root, &["attachment", "add", path.to_str().unwrap()]);
        upload["id"].as_str().unwrap().to_owned()
    };
    let capture = upload("capture.txt");
    let extra = upload("capture extra.txt");
    let notes = upload("notes.txt");

    for (id, tags) in [
        (&capture, &["draft", "reviewed", "release", "guides"][..]),
        (&extra, &["reviewed", "guides"][..]),
        (&notes, &["reviewed", "release", "guides"][..]),
    ] {
        for tag in tags {
            json(root, &["attachment", "tag", id, tag]);
        }
    }
    assert_eq!(
        json(root, &["attachment", "tags", &capture]),
        serde_json::json!(["guides", "release", "reviewed"])
    );
    let found = json(
        root,
        &[
            "attachment",
            "search",
            "capture",
            "--tag",
            " RELEASE ",
            "--tag",
            "guides",
            "--tag-group",
            "Review stage",
            "reviewed",
            "--limit",
            "1",
        ],
    );
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["attachment"]["id"], capture);

    json(
        root,
        &["attachment", "tag", &capture, "reviewed", "--remove"],
    );
    let empty_choice = json(
        root,
        &[
            "attachment",
            "search",
            "capture",
            "--state",
            "unused",
            "--no-tag-in-group",
            "Review stage",
        ],
    );
    assert_eq!(empty_choice.as_array().unwrap().len(), 1);
    assert_eq!(empty_choice[0]["attachment"]["id"], capture);
    assert_eq!(
        json(root, &["attachment", "search", "--untagged"]),
        serde_json::json!([])
    );

    let error = invoke(root, &["list", "--no-tag-in-group", "Review stage"]);
    assert_eq!(error.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&error.stderr).contains("Review stage' does not apply to Tickets")
    );
}

#[test]
fn list_and_search_filter_by_any_named_type_and_no_type() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    for name in ["Bug", "Feature"] {
        save_type(
            &mut workspace,
            name,
            None,
            ticketd_core::TypeEntries {
                name: Some(name.into()),
                ..Default::default()
            },
        );
    }
    let bug = json(root, &["create", "Print defect", "--type", "Bug"]);
    let feature = json(root, &["create", "Print preview", "--type", "Feature"]);
    let untyped = json(root, &["create", "Print invoice"]);
    json(root, &["create", "File receipt"]);

    let list = json(root, &["list", "--type=buG", "--type", "Feature"]);
    assert_eq!(list[0]["reference"], feature["reference"]);
    assert_eq!(list[1]["reference"], bug["reference"]);
    assert_eq!(list.as_array().unwrap().len(), 2);
    for args in [
        &["search", "Print", "--type", "Bug", "--no-type"][..],
        &["search", "--type", "Bug", "--no-type", "--", "Print"][..],
    ] {
        let found = json(root, args);
        assert_eq!(found[0]["reference"], untyped["reference"]);
        assert_eq!(found[1]["reference"], bug["reference"]);
        assert_eq!(found.as_array().unwrap().len(), 2);
    }

    let empty = json(root, &["list", "--no-type"]);
    assert_eq!(empty.as_array().unwrap().len(), 2);
    let unknown = invoke(root, &["list", "--type", "Missing type"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("Missing type"));
}

#[test]
fn workflows_list_and_cli_moves_report_the_effective_status() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    let workflow = "ead9c70e-567e-42aa-a9bd-cc50e93bd017";
    let fixed = "ef3aa566-6ae6-4e39-935f-2f0848fe5995";
    let request: ticketd_core::SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [
            { "kind": "save_type", "entries": { "name": "Bug" } },
            { "kind": "save_workflow", "id": workflow, "name": "Bug Fixing" },
            { "kind": "save_step", "workflow": workflow, "entries": { "name": "Triage", "kind": "Todo", "start": true } },
            { "kind": "save_step", "workflow": workflow, "entries": {
                "name": "Fixing", "kind": "In progress", "outcomes": [
                    { "id": "98226092-0181-4bd5-8836-29b8ed0e33ab", "name": "Ship the fix",
                      "to": { "kind": "step", "id": fixed } }
                ]
            } },
            { "kind": "save_step", "workflow": workflow, "id": fixed, "entries": { "name": "Fixed", "kind": "Done" } },
            { "kind": "follow", "ticket_type": "Bug", "workflow": workflow }
        ]
    })).unwrap();
    assert!(matches!(
        workspace
            .change_setup("cli-fixture-workflows", &request)
            .unwrap(),
        ticketd_core::SetupAnswer::Applied(_)
    ));

    let all = json(root, &["workflows"]);
    assert_eq!(all[0]["name"], "Everyday");
    assert_eq!(all[1]["id"], workflow);
    let named = json(root, &["workflows", "show", "bug fixing"]);
    assert_eq!(named["steps"][0]["name"], "Triage");
    assert_eq!(named["steps"][0]["start"], true);

    let ticket = json(root, &["create", "Missing file"]);
    let reference = ticket["reference"].as_str().unwrap();
    let changed = json(root, &["change", reference, "--type", "Bug"]);
    assert_eq!(changed["place"]["step"]["name"], "Triage");
    let fixing = json(root, &["change", reference, "--status", "Fixing"]);
    assert_eq!(fixing["status"], "In progress");
    let incompatible = invoke(
        root,
        &[
            "change",
            reference,
            "--outcome",
            "Ship the fix",
            "--status",
            "Done",
        ],
    );
    assert!(!incompatible.status.success());
    let completed = json(root, &["change", reference, "--outcome", "Ship the fix"]);
    assert_eq!(completed["status"], "Done");
    assert_eq!(completed["place"]["step"]["id"], fixed);
    let review = json(root, &["change", reference, "--status", "In review"]);
    assert_eq!(review["status"], "In review");
    assert_eq!(review["place"]["step"]["name"], "In review");
    let studio_checkout = root.join("Studio");
    std::fs::create_dir(&studio_checkout).unwrap();
    let studio = workspace
        .create_project("Studio", studio_checkout.to_str().unwrap())
        .unwrap();
    let copy: ticketd_core::SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{ "kind": "copy_project_workflow", "project": studio.id, "workflow": workflow }]
    }))
    .unwrap();
    assert!(matches!(
        workspace.change_setup("cli-project-copy", &copy).unwrap(),
        ticketd_core::SetupAnswer::Applied(_)
    ));
    let scoped = json(
        root,
        &["workflows", "--project", &studio.id, "show", "Bug Fixing"],
    );
    assert_eq!(scoped["copy_of"], workflow);
    assert_ne!(scoped["id"], workflow);
    let scoped_type = json(root, &["types", "show", "Bug", "--project", &studio.id]);
    assert_eq!(scoped_type["workflow_id"], workflow);
    assert_eq!(scoped_type["follows"]["workflow_id"], scoped["id"]);
    let studio_ticket = json(
        root,
        &[
            "create",
            "Studio bug",
            "--type",
            "Bug",
            "--project",
            &studio.id,
        ],
    );
    assert_eq!(studio_ticket["place"]["workflow"]["id"], scoped["id"]);
    assert_eq!(studio_ticket["place"]["step"]["name"], "Triage");
}

#[test]
fn legacy_tag_commands_use_the_converted_ticket_type() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut workspace = ticketd_core::Workspace::open(root.join("workspace.sqlite3")).unwrap();
    workspace
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let original = json(root, &["create", "Original printer bug"]);
    let original_ref = original["reference"].as_str().unwrap();
    json(root, &["add-tag", original_ref, "bug"]);
    let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
    let mut request: ticketd_core::SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{"kind": "take_tags", "choices": [{
            "tag_id": tag.id,
            "decision": {"kind": "new_type", "name": "Bug"}
        }]}]
    }))
    .unwrap();
    request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
    assert!(matches!(
        workspace
            .change_setup("cli-tag-conversion", &request)
            .unwrap(),
        ticketd_core::SetupAnswer::Applied(_)
    ));

    let old_filter = json(root, &["list", "--tag", "bug"]);
    let new_filter = json(root, &["list", "--type", "Bug"]);
    assert_eq!(old_filter, new_filter);
    assert_eq!(old_filter[0]["reference"], original_ref);
    assert_eq!(old_filter[0]["tags"], serde_json::json!([]));

    let another = json(root, &["create", "Another printer bug"]);
    let another_ref = another["reference"].as_str().unwrap();
    let added = json(root, &["add-tag", another_ref, "BUG"]);
    assert_eq!(added["ticket_type"]["name"], "Bug");
    assert_eq!(added["tags"], serde_json::json!([]));
    let cleared = json(root, &["remove-tag", original_ref, "bug"]);
    assert!(cleared["ticket_type"].is_null());
    let found = json(root, &["search", "printer", "--tag", "bug"]);
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["reference"], another_ref);
}
