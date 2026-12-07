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
